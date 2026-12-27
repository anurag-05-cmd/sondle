//! One process runtime, two pooled clients (loopback never uses a proxy).
//! A ByteSource can own one read-ahead and one urgent request at most.
use super::*;
use std::sync::atomic::AtomicUsize;
use tokio::{runtime::Runtime, sync::Semaphore, task::JoinHandle};
static QUEUED: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
pub(super) fn counts() -> (usize, usize) {
    (
        QUEUED.load(Ordering::Relaxed),
        ACTIVE.load(Ordering::Relaxed),
    )
}
struct Count(&'static AtomicUsize);
impl Count {
    fn enter(gauge: &'static AtomicUsize) -> Self {
        gauge.fetch_add(1, Ordering::Relaxed);
        Self(gauge)
    }
}
impl Drop for Count {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}
pub fn runtime() -> io::Result<&'static Runtime> {
    static RT: OnceLock<io::Result<Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(4)
            .thread_stack_size(1024 * 1024)
            .thread_name("sondle-media")
            .enable_all()
            .build()
    })
    .as_ref()
    .map_err(|e| io::Error::other(e.to_string()))
}
pub fn client(local: bool) -> io::Result<reqwest::Client> {
    static POOL: [OnceLock<Result<reqwest::Client, reqwest::Error>>; 2] =
        [const { OnceLock::new() }; 2];
    POOL[local as usize]
        .get_or_init(|| {
            let mut b = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(3))
                .read_timeout(Duration::from_secs(4))
                .timeout(REQUEST_TIMEOUT)
                .pool_max_idle_per_host(2)
                .pool_idle_timeout(Duration::from_secs(90))
                .user_agent("Sondle (https://github.com/anurag-05-cmd/sondle)");
            if local {
                b = b.no_proxy()
            }
            b.build()
        })
        .as_ref()
        .cloned()
        .map_err(|_| protocol("HTTP initialization"))
}
type Identity = (u64, reqwest::header::HeaderValue);
pub struct Reply {
    pub data: Vec<u8>,
    pub identity: Option<Identity>,
    pub metrics: Metrics,
    pub elapsed: Duration,
    pub result: io::Result<Policy>,
}
pub struct Flight {
    pub start: u64,
    pub end: u64,
    task: JoinHandle<Reply>,
}
impl Drop for Flight {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Flight {
    pub fn ready(&self) -> bool {
        self.task.is_finished()
    }
    pub fn wait(&mut self, cancel: &Cancellation) -> io::Result<Reply> {
        runtime()?.block_on(cancel.poll_transfer(
            async {
                (&mut self.task)
                    .await
                    .map_err(|_| io::Error::other("media task stopped"))
            },
            true,
        ))
    }
}
impl ResumableReader {
    pub(super) fn schedule(&self, start: u64, ahead: bool, predictive: bool) -> io::Result<Flight> {
        static ALL: Semaphore = Semaphore::const_new(3);
        static BACKGROUND: Semaphore = Semaphore::const_new(2);
        let cancel = self.cancel.clone();
        // The next range for current playback is foreground too.
        let background = cancel.background() || predictive;
        let client = self.client.clone();
        let url = self.url.clone();
        let headers = self.headers.clone();
        let mut identity = self.identity.clone();
        let version = self.expected.clone();
        let mut next = self.cache.next(start);
        if cancel.0.seeking.load(Ordering::Acquire) {
            next = Some(
                next.unwrap_or(u64::MAX)
                    .min(start.saturating_add(self.seek_span)),
            );
        }
        let block = if predictive {
            BLOCK
        } else if commons(&url) {
            COMMONS_BLOCK
        } else if identity.is_none() && version.is_some() {
            // Only the selected stream pays for a larger prefix. Allow
            // 8 KiB for init/index and about two seconds for audio.
            if self.playback_ticket && !background {
                (8192 + 2 * self.bytes_per_second)
                    .next_multiple_of(8192)
                    .clamp(16384, 49152)
            } else {
                16384
            }
        } else if self.playback_ticket && self.seek_span > BLOCK {
            self.seek_span
        } else if self.playback_ticket && ahead && self.metrics.retries == 0 {
            // A response cannot be played until its entire range validates.
            // Use independent short ranges until the reader has enough lead.
            let lead_ms =
                start.saturating_sub(self.offset).saturating_mul(1000) / self.bytes_per_second;
            // A 16 KiB decoder read from a fresh 64 KiB response
            // leaves just under 3s at 132 kbps. Avoid a permanent small
            // request loop when even a full range has ample time to land.
            let full_ms = (4 * BLOCK * 1000).div_ceil(self.throughput.max(1));
            if self.metrics.verified_blocks > 1 && lead_ms >= 2000 && 2 * full_ms < lead_ms {
                4 * BLOCK
            } else {
                match lead_ms {
                    0..=1199 if self.metrics.verified_blocks > 1 && self.latency_limited_small => {
                        crate::startup::mark("ahead_latency_recovery");
                        BLOCK
                    }
                    0..=1199 => BLOCK / 2,
                    1200..=2999 => BLOCK,
                    3000..=5999 => 2 * BLOCK,
                    _ => 4 * BLOCK,
                }
            }
        } else if (ahead || version.is_some()) && start != 0 && self.metrics.retries == 0 {
            256 * 1024
        } else {
            BLOCK
        };
        if !predictive
            && let Some(job) = &self.warm
            && job.start > start
        {
            next = Some(next.unwrap_or(u64::MAX).min(job.start));
        }
        let end = start
            .saturating_add(block)
            .min(next.unwrap_or(u64::MAX))
            .min(identity.as_ref().map_or(u64::MAX, |v| v.0));
        if end <= start {
            return Err(protocol("empty transfer"));
        }
        let denial = self.denial.clone();
        let trace = crate::startup::Trace::current();
        trace.value(
            if background {
                "schedule_background"
            } else if ahead {
                "schedule_ahead"
            } else {
                "schedule_foreground"
            },
            start,
        );
        let queued = std::time::Instant::now();
        let waiting = Count::enter(&QUEUED);
        let task = runtime()?.spawn(async move {
            let mut metrics = Metrics::default();
            let mut data = Vec::new();
            let result = cancel
                .run(async {
                    let _bg = if background {
                        Some(BACKGROUND.acquire().await.unwrap())
                    } else {
                        None
                    };
                    let _slot = ALL.acquire().await.unwrap();
                    drop(waiting);
                    let _active = Count::enter(&ACTIVE);
                    let (pending, active) = counts();
                    trace.value("pending_transfers", pending as u64);
                    trace.value("active_transfers", active as u64);
                    trace.value("scheduler_wait_us", queued.elapsed().as_micros() as u64);
                    if let Some(error) = denial.get() {
                        return Err(io::Error::new(io::ErrorKind::PermissionDenied, *error));
                    }
                    let request = fetch_block(
                        &client,
                        (&url, &headers, &denial),
                        (start, end - 1),
                        version.as_ref(),
                        &mut identity,
                        &mut data,
                        &mut metrics,
                    );
                    let mut future = std::pin::pin!(request);
                    // Restore trace context per poll. Never carry thread-local state across an await.
                    let result = poll_fn(|cx| {
                        let _scope = trace.enter();
                        future.as_mut().poll(cx)
                    })
                    .await;
                    // Publish refusal before returning the slot to a queued
                    // transfer for this ticket, including speculative work.
                    if let Err(e) = &result
                        && let Some(reason) =
                            e.get_ref().and_then(|e| e.downcast_ref::<ProviderError>())
                    {
                        let _ = denial.set(*reason);
                    }
                    result
                })
                .await;
            Reply {
                data,
                elapsed: queued.elapsed(),
                identity,
                metrics,
                result,
            }
        });
        Ok(Flight { start, end, task })
    }
}
