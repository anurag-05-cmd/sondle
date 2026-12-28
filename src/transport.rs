//! Strict resumable HTTP transport for explicitly authorized range sources.
//! A complete block is validated before any bytes enter the decoder. No URL
//! rewriting, authorization refresh, disk staging, or retry of denied requests.
#[path = "audio_engine/access.rs"]
mod access;
#[path = "audio_engine/cache.rs"]
mod cache;
#[path = "audio_engine/cues.rs"]
mod cues;
pub use cues::padding::Padding;
#[path = "audio_engine/freshness.rs"]
mod freshness;
use freshness::Policy;
#[path = "audio_engine/backend.rs"]
mod backend;
#[path = "audio_engine/scheduler.rs"]
mod scheduler;
use crate::providers::ProviderError;
pub use backend::direct_backend;
use reqwest::header::{
    ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, ETAG, IF_RANGE,
    LAST_MODIFIED, RANGE,
};
pub use scheduler::runtime;

/// Process-wide counts. Gauges include queued and active reads from every ticket.
pub fn resource_counts() -> (usize, usize, usize) {
    let (queued, active) = scheduler::counts();
    (queued, active, cache::reserved())
}

pub fn warm_client() {
    let _ = scheduler::client(false);
}
use std::future::{Future, poll_fn};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::task::Poll;
use std::time::Duration;

const BLOCK: u64 = 64 * 1024;
const RETRIES_PER_BLOCK: u64 = 2;
const TOTAL_RETRIES: u64 = 16;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

// The open catalogue contains large PCM recordings. Keep a full-speed
// decoder from bursting through dozens of ranges on the shared media host.
// See https://wikitech.wikimedia.org/wiki/Robot_policy#Robot_policy
const COMMONS_BLOCK: u64 = 512 * 1024;
const COMMONS_INTERVAL: Duration = Duration::from_secs(1);

fn commons(url: &reqwest::Url) -> bool {
    url.host_str() == Some("upload.wikimedia.org")
}

/// Serialize Commons range requests across desktop playback, prefetch and
/// catalogue diagnostics. Only transport workers wait here. Other hosts bypass
/// the gate. Never turn a denial into a retry.
pub fn with_media_slot<T>(
    url: &reqwest::Url,
    cancel: Option<&Cancellation>,
    send: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    if !commons(url) {
        return send();
    }
    static LAST_START: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    loop {
        if let Some(token) = cancel {
            token.check()?;
        }
        let mut last = match LAST_START.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(err)) => err.into_inner(),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
        };
        let delay = last.map_or(Duration::ZERO, |time| {
            COMMONS_INTERVAL.saturating_sub(time.elapsed())
        });
        if delay.is_zero() {
            *last = Some(std::time::Instant::now());
            return send();
        }
        drop(last);
        std::thread::sleep(if cancel.is_some() {
            delay.min(Duration::from_millis(20))
        } else {
            delay
        });
    }
}

#[derive(Clone, Default)]
pub struct Cancellation(Arc<TransferState>);

#[derive(Default)]
struct TransferState {
    stopped: AtomicBool,
    recovering: AtomicBool,
    constrained: AtomicBool,
    superseded: AtomicBool,
    seeking: AtomicBool,
    background: AtomicBool,
}

impl Cancellation {
    pub fn interrupt_range(&self) {
        self.0.superseded.store(true, Ordering::Release);
    }
    pub fn set_background(&self, value: bool) {
        self.0.background.store(value, Ordering::Release);
    }
    pub fn background(&self) -> bool {
        self.0.background.load(Ordering::Acquire)
    }
    pub fn end_seek(&self) {
        self.0.seeking.store(false, Ordering::Release);
    }
    pub fn begin_seek(&self) {
        self.0.seeking.store(true, Ordering::Release);
        self.0.superseded.store(false, Ordering::Release);
        self.0.recovering.store(false, Ordering::Release);
    }
    pub fn superseded(&self) -> bool {
        self.0.superseded.load(Ordering::Acquire)
    }
    pub fn recovering(&self) -> bool {
        self.0.recovering.load(Ordering::Acquire)
    }
    pub fn constrained(&self) -> bool {
        self.0.constrained.load(Ordering::Acquire)
    }
    pub fn cancel(&self) {
        self.0.stopped.store(true, Ordering::Release);
    }

    pub fn check(&self) -> io::Result<()> {
        if self.0.stopped.load(Ordering::Acquire) {
            Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "transport cancelled",
            ))
        } else {
            Ok(())
        }
    }

    pub(crate) async fn run<T>(
        &self,
        future: impl Future<Output = io::Result<T>>,
    ) -> io::Result<T> {
        self.poll_transfer(future, false).await
    }

    async fn poll_transfer<T>(
        &self,
        future: impl Future<Output = io::Result<T>>,
        range: bool,
    ) -> io::Result<T> {
        let mut future = std::pin::pin!(future);
        let mut tick = std::pin::pin!(tokio::time::sleep(Duration::from_millis(10)));
        poll_fn(|cx| {
            if let Err(error) = self.check() {
                crate::startup::mark("cancel_track");
                return Poll::Ready(Err(error));
            }
            if range && self.superseded() {
                crate::startup::mark("cancel_superseded");
                return Poll::Ready(Err(io::Error::other("superseded media read")));
            }
            if tick.as_mut().poll(cx).is_ready() {
                tick.as_mut()
                    .reset(tokio::time::Instant::now() + Duration::from_millis(10));
                let _ = tick.as_mut().poll(cx);
            }
            future.as_mut().poll(cx)
        })
        .await
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Metrics {
    pub requests: u64,
    pub retries: u64,
    pub cache_hits: u64,
    pub verified_blocks: u64,
    pub received_bytes: u64,
    pub discarded_bytes: u64,
    pub peak_block_bytes: usize,
    pub last_body_us: u64,
}

// Clones of one signed ticket share a revocation signal. Never invalidate a newer ticket by ID.
pub type TicketDenial = Arc<OnceLock<ProviderError>>;
type Renewal =
    Box<dyn Fn(&Cancellation) -> io::Result<(reqwest::Url, u64, TicketDenial)> + Send + Sync>;
pub struct ResumableReader {
    renewal: Option<(u64, Renewal)>,
    denial: TicketDenial,
    headers: reqwest::header::HeaderMap,
    client: backend::Delivery,
    url: reqwest::Url,
    cancel: Cancellation,
    pub failure: Arc<OnceLock<io::ErrorKind>>,
    expected: Option<(u64, String)>,
    identity: Option<(u64, reqwest::header::HeaderValue)>,
    offset: u64,
    block_start: u64,
    pending: io::Cursor<Vec<u8>>,
    cache: cache::Cache,
    ahead: Option<scheduler::Flight>,
    warm: Option<scheduler::Flight>,
    cues: Option<cues::Cues>,
    latest_preview: Option<(u64, Option<u64>)>,
    metadata_tried: bool,
    last_fill: Option<std::time::Instant>,
    streaming: bool,
    prefix_only: bool,
    seek_requests: u8,
    seek_started: Option<std::time::Instant>,
    playback_ticket: bool,
    seek_span: u64,
    pub index_range: Option<(u64, u64)>,
    retain: bool,
    history_disabled: bool,
    prediction_failed: bool,
    deadline: Option<std::time::Instant>,
    bytes_per_second: u64,
    response_ms: u64,
    throughput: u64,
    latency_limited_small: bool,
    last_decision: &'static str,
    metrics: Metrics,
}

fn fragmented_aac(mut bytes: &[u8]) -> bool {
    fn atom<'a>(bytes: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let len = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let body = bytes.get(8..len)?;
        let kind = &bytes[4..8];
        *bytes = &bytes[len..];
        Some((kind, body))
    }
    if !matches!(atom(&mut bytes), Some((b"ftyp", _))) {
        return false;
    }
    while let Some((kind, mut body)) = atom(&mut bytes) {
        match kind {
            b"free" | b"skip" => continue,
            b"moov" => {
                let mut fragmented = false;
                let mut aac = false;
                while let Some((child, data)) = atom(&mut body) {
                    fragmented |= child == b"mvex";
                    aac |= child == b"trak" && data.windows(4).any(|w| w == b"mp4a");
                }
                return fragmented && aac && body.is_empty();
            }
            _ => return false,
        }
    }
    false
}

fn protocol(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

// A corrupt response is never admitted. Positive evidence of a different
// representation also invalidates the entire reader, even for optional work.
#[derive(Debug)]
struct RevisionChanged(&'static str);
impl std::fmt::Display for RevisionChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for RevisionChanged {}

fn changed(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, RevisionChanged(message))
}

fn optional_miss(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::TimedOut
    ) && !e
        .get_ref()
        .is_some_and(|v| v.is::<RevisionChanged>() || v.is::<ProviderError>())
}

fn transient(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, message)
}

fn parse_range(value: &str) -> Option<(u64, u64, u64)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?, total.parse().ok()?))
}

fn strong_etag(value: &reqwest::header::HeaderValue) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 2
        && bytes.len() <= 256
        && bytes[0] == b'"'
        && bytes[bytes.len() - 1] == b'"'
        && bytes[1..bytes.len() - 1]
            .iter()
            .all(|&b| b == 0x21 || (0x23..=0x7e).contains(&b) || b >= 0x80)
}

impl ResumableReader {
    pub fn open(url: &str, cancel: Cancellation) -> io::Result<Self> {
        Self::open_source(
            url,
            cancel,
            Default::default(),
            None,
            Default::default(),
            None,
            true,
        )
    }

    #[cfg(test)]
    pub(crate) fn open_with_headers(
        url: &str,
        cancel: Cancellation,
        headers: reqwest::header::HeaderMap,
        expected: Option<(u64, String)>,
        denial: TicketDenial,
    ) -> io::Result<Self> {
        Self::open_ticket(url, cancel, headers, expected, denial, None)
    }

    pub(crate) fn open_ticket(
        url: &str,
        cancel: Cancellation,
        headers: reqwest::header::HeaderMap,
        expected: Option<(u64, String)>,
        denial: TicketDenial,
        playback_rate: Option<u64>,
    ) -> io::Result<Self> {
        Self::open_source(url, cancel, headers, expected, denial, playback_rate, false)
    }

    fn open_source(
        url: &str,
        cancel: Cancellation,
        headers: reqwest::header::HeaderMap,
        expected: Option<(u64, String)>,
        denial: TicketDenial,
        playback_rate: Option<u64>,
        direct: bool,
    ) -> io::Result<Self> {
        cancel.check()?;
        let raw = url;
        let url = reqwest::Url::parse(raw).map_err(|_| protocol("invalid media URL"))?;
        if expected.is_some() {
            crate::startup::measure("ticket_url_roundtrip", u64::from(url.as_str() == raw));
        }
        let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || (url.scheme() == "http" && local))
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(protocol(
                "authorized HTTPS media or loopback fixture required",
            ));
        }
        crate::startup::mark("client_start");

        let client = backend::Delivery::open(&url, local, direct)?;
        let mut reader = Self {
            renewal: None,
            denial,
            headers,
            client,
            url,
            cancel,
            failure: Arc::default(),
            identity: None,
            offset: 0,
            block_start: 0,
            pending: io::Cursor::new(Vec::new()),
            cache: Default::default(),
            ahead: None,
            warm: None,
            cues: None,
            latest_preview: None,
            metadata_tried: false,
            last_fill: None,
            streaming: false,
            prefix_only: false,
            seek_requests: 0,
            seek_started: None,
            playback_ticket: playback_rate.is_some() && expected.is_some(),
            seek_span: BLOCK,
            expected,
            index_range: None,
            retain: true,
            history_disabled: false,
            prediction_failed: false,
            deadline: None,
            bytes_per_second: 16 * 1024,
            response_ms: 0,
            throughput: 0,
            latency_limited_small: false,
            last_decision: "",
            metrics: Metrics::default(),
        };
        crate::startup::mark("client_ready");
        reader.set_bitrate(playback_rate.unwrap_or_default());
        reader.fetch()?;
        if reader.webm() && reader.retain {
            reader.cues = cues::Cues::probe(reader.pending.get_ref(), reader.byte_len());
        }
        Ok(reader)
    }

    pub fn at_end(&self) -> bool {
        self.offset == self.byte_len()
    }

    pub fn byte_len(&self) -> u64 {
        self.identity.as_ref().expect("validated identity").0
    }

    /// Only select incremental probing for a complete front-loaded fragmented
    /// AAC initialization segment. Let the regular decoder handle tail moov,
    /// large/extended boxes, and unknown layouts.
    pub fn webm(&self) -> bool {
        self.block_start == 0
            && self
                .pending
                .get_ref()
                .starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
    }
    pub fn fragmented_aac(&self) -> bool {
        self.block_start == 0 && fragmented_aac(self.pending.get_ref())
    }

    pub fn prefix_only(&mut self, enabled: bool) {
        self.prefix_only = enabled;
    }
    pub fn promotable(&self) -> bool {
        self.retain
            && self.failure.get().is_none()
            && self.denial().is_none()
            && self.deadline.is_some_and(|t| t > std::time::Instant::now())
            && (self.renewal.is_none() || self.signed_range_fresh())
    }
    pub fn signed_range_fresh(&self) -> bool {
        self.retain
            && self
                .deadline
                .is_none_or(|until| std::time::Instant::now() < until)
            && self.denial.get().is_none()
            && self.renewal.as_ref().is_some_and(|(expiry, _)| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .is_ok_and(|now| *expiry > now.as_secs().saturating_add(30))
            })
    }

    /// A sequential file copy never needs previous blocks for seeking.
    pub fn disable_history(&mut self) {
        self.history_disabled = true;
        self.drop_history();
    }
    fn drop_history(&mut self) {
        self.deadline = None;
        self.retain = false;
        self.cache = Default::default();
        self.warm = None;
        self.ahead = None;
    }
    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Only a proactively expired URL may be replaced. Preserve the original
    /// validator, length and offset, including across seeks.
    pub fn renew_before_expiry(
        &mut self,
        expiry: u64,
        renew: impl Fn(&Cancellation) -> io::Result<(reqwest::Url, u64)> + Send + Sync + 'static,
    ) {
        self.renew_ticket(expiry, move |cancel| {
            let (url, until) = renew(cancel)?;
            Ok((url, until, Default::default()))
        });
    }

    pub fn denial(&self) -> Option<ProviderError> {
        self.denial.get().copied()
    }

    pub fn renew_ticket(
        &mut self,
        expiry: u64,
        renew: impl Fn(&Cancellation) -> io::Result<(reqwest::Url, u64, TicketDenial)>
        + Send
        + Sync
        + 'static,
    ) {
        self.renewal = Some((expiry, Box::new(renew)));
    }
    // Only a seek rollback may restart a timed-out transfer. Preserve all
    // denial and representation errors and the session-wide retry budget.
    pub fn restore_after_timeout(&mut self) {
        if self.denial().is_none()
            && self.failure.get() == Some(&io::ErrorKind::TimedOut)
            && let Some(failure) = Arc::get_mut(&mut self.failure)
        {
            failure.take();
            self.cancel.0.recovering.store(false, Ordering::Release);
        }
    }

    pub fn set_bitrate(&mut self, rate: u64) {
        if rate > 0 {
            self.bytes_per_second = rate.div_ceil(8).clamp(1024, 2 * 1024 * 1024);
        }
    }
    pub fn stream(&mut self) {
        self.streaming = true;
        self.replenish();
    }
    fn expire_history(&mut self) {
        if self.retain
            && (self
                .deadline
                .is_some_and(|until| std::time::Instant::now() >= until)
                || self.renewal.as_ref().is_some_and(|(exp, _)| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(true, |n| n.as_secs() >= *exp)
                }))
        {
            crate::startup::mark("history_expired");
            self.drop_history();
        }
    }
    /// Stage the first indexed fragment before touching the active demuxer.
    /// On failure the original cursor, PCM and in-flight sequential work stay
    /// live. A ticket refusal still forbids all further network transfers.
    pub fn stage_fragment(&mut self, at: u64, span: u64) -> io::Result<()> {
        self.expire_history();
        self.cancel.check()?;
        if let Some(reason) = self.denial() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
        }
        if self.failure.get().is_some() || at >= self.byte_len() {
            return Err(protocol("cannot stage fragment"));
        }
        if self.retain && self.playback_ticket {
            self.cache.pin(at);
        }
        if self.retain
            && (self.cache.next(at) == Some(at)
                || (self.block_start..self.block_start + self.pending.get_ref().len() as u64)
                    .contains(&at)
                || [&self.ahead, &self.warm]
                    .into_iter()
                    .flatten()
                    .any(|job| (job.start..job.end).contains(&at)))
        {
            self.start_seek();
            return Ok(());
        }
        let started = std::time::Instant::now();
        let previous = std::mem::replace(&mut self.offset, at);
        let block = self.block_start;
        let old = std::mem::take(&mut self.pending);
        let reusable = self.retain;
        crate::startup::measure("stage_fragment", at);
        // fetch validates the complete range before changing identity or
        // pending. Unlike Read, a failed probe is not a decoder failure.
        if self.playback_ticket {
            self.seek_span = span.clamp(BLOCK, 256 * 1024);
        }
        let result = self.fetch();
        self.seek_span = BLOCK;
        self.offset = previous;
        if let Err(error) = result {
            self.pending = old;
            self.block_start = block;
            if error.get_ref().is_some_and(|e| e.is::<RevisionChanged>()) {
                let _ = self.failure.set(error.kind());
            }
            self.cancel.0.recovering.store(false, Ordering::Release);
            return Err(error);
        }
        if reusable && self.retain {
            self.cache.put(block, old.get_ref(), previous);
        } else {
            self.ahead = None;
        }
        // Index::window explicitly seeks to 'at'. Park the validated block
        // without replaying or caching a no-store response.
        self.pending
            .set_position(self.pending.get_ref().len() as u64);
        self.latest_preview = None;
        self.seek_requests = 1;
        self.seek_started = Some(started);
        Ok(())
    }
    pub fn start_seek(&mut self) {
        self.latest_preview = None;
        self.expire_history();
        if !self.retain {
            // A committed navigation cannot replay bytes held for the prior read.
            self.ahead = None;
            self.pending = io::Cursor::default();
        }
        self.seek_requests = 0;
        self.seek_started = Some(std::time::Instant::now());
    }
    fn archive(&mut self) {
        let bytes = std::mem::take(self.pending.get_mut());
        self.pending.set_position(0);
        if self.retain && !bytes.is_empty() {
            self.cache.put(self.block_start, &bytes, self.offset)
        }
    }
    fn accept(&mut self, reply: scheduler::Reply, start: u64) -> io::Result<()> {
        let m = reply.metrics;
        self.metrics.requests += m.requests;
        self.metrics.received_bytes += m.received_bytes;
        self.metrics.verified_blocks += m.verified_blocks;
        self.metrics.discarded_bytes += m.discarded_bytes;
        self.metrics.peak_block_bytes = self.metrics.peak_block_bytes.max(m.peak_block_bytes);
        let cacheable = reply.result.inspect_err(|e| {
            crate::startup::mark(match e.kind() {
                io::ErrorKind::TimedOut => "transfer_transient",
                io::ErrorKind::PermissionDenied => "transfer_denied",
                io::ErrorKind::WouldBlock => "transfer_rate_limit",
                io::ErrorKind::InvalidData => "transfer_invalid",
                io::ErrorKind::ConnectionAborted => "transfer_cancelled",
                _ => "transfer_failed",
            })
        })?;
        self.response_ms = reply.elapsed.as_millis().max(1) as u64;
        self.throughput = reply.data.len() as u64 * 1000 / self.response_ms;
        self.metrics.last_body_us = m.last_body_us;
        // A whole 32 KiB step took at least its playback duration, but the
        // body arrived at >= 4x the media rate. Another such step cannot
        // build headroom under the same fixed latency. Never infer this
        // from slow body delivery alone.
        self.latency_limited_small = reply.data.len() as u64 == BLOCK / 2
            && self.throughput <= self.bytes_per_second
            && m.last_body_us.saturating_mul(self.bytes_per_second) <= BLOCK / 2 * 250_000;
        crate::startup::measure("transfer_ms", self.response_ms);
        crate::startup::measure("transfer_bytes_per_s", self.throughput);
        if self.identity.is_some() && reply.identity != self.identity {
            return Err(changed("representation changed"));
        }
        self.identity = reply.identity;
        // Expiry evicts the old generation. Only newly verified, fresh
        // responses may start a new one. No-store and explicit opt-out stick.
        if !self.history_disabled {
            match cacheable {
                Policy::Fresh(until) => {
                    self.retain = true;
                    self.deadline = Some(self.deadline.map_or(until, |old| old.min(until)));
                    self.expire_history();
                }
                Policy::Stale => self.drop_history(),
                _ => self.disable_history(),
            }
        }
        crate::startup::measure("retain_history", u64::from(self.retain));
        let len = self.byte_len();
        if let Some(cues) = &mut self.cues {
            cues.observe(start, &reply.data, len);
        }
        self.block_start = start;
        self.pending = io::Cursor::new(reply.data);
        Ok(())
    }
    // This is an engine tick, never a device callback. A ready prediction
    // goes through normal identity, policy and response checks, without
    // disturbing the decoder cursor. At most one speculative range exists.
    fn collect_warm(&mut self, required: bool) -> io::Result<()> {
        let Some(mut job) = self.warm.take() else {
            return Ok(());
        };
        if !required && !job.ready() {
            self.warm = Some(job);
            return Ok(());
        }
        if required {
            crate::startup::mark("prediction_join");
        }
        let reply = job.wait(&self.cancel)?;
        let saved = std::mem::take(&mut self.pending);
        let old = self.block_start;
        let result = self.accept(reply, job.start);
        if result.is_ok() {
            crate::startup::measure("prediction_verified", self.pending.get_ref().len() as u64);
            self.archive();
        }
        self.pending = saved;
        self.block_start = old;
        if let Err(e) = &result {
            crate::startup::mark("prediction_failed");
            self.prediction_failed = true;
            if optional_miss(e) {
                // No bytes were admitted. The active cursor remains valid.
                // On demand get_bytes will make its normal foreground read.
                return Ok(());
            }
        }
        result
    }
    pub fn resume_after_seek(&mut self) {
        if self.seek_started.take().is_some() {
            // A seek served entirely from cache can leave the old forward
            // transfer in the sole playback slot even after it completes.
            let next = self.forward_boundary();
            if self
                .ahead
                .as_ref()
                .is_some_and(|job| !(job.start..job.end).contains(&next))
            {
                crate::startup::mark("ahead_replaced");
                self.ahead = None;
            }
            self.replenish();
        }
    }
    pub fn prepare_bytes(&mut self, intent: Option<(u64, Option<u64>)>, stable: bool) {
        self.expire_history();
        // Keep native ticket traffic at E6's demand + forward-read level.
        // A speculative refusal applies to the entire ticket. Do not risk
        // generating one for drag hints, metadata or autonomous fill.
        if self.expected.is_some()
            || !self.headers.is_empty()
            || self.renewal.is_some()
            || self.prediction_failed
            || !self.streaming
            || !self.promotable()
            || commons(&self.url)
            || self.cancel.superseded()
            || self.cancel.background()
            || self.cancel.0.seeking.load(Ordering::Acquire)
        {
            return;
        }
        // A running transfer may finish, but only the latest intent for
        // this cursor can enqueue work. Seeking revokes pending intent.
        if intent.is_some() {
            self.latest_preview = intent;
        }
        if let Err(e) = self.collect_warm(false) {
            if e.get_ref()
                .is_some_and(|error| error.is::<RevisionChanged>())
            {
                self.disable_history();
                let _ = self.failure.set(e.kind());
            }
            return;
        }
        if self.prediction_failed
            || self.warm.is_some()
            || !self.promotable()
            || self.cancel.constrained()
        {
            return;
        }
        let end = self.block_start + self.pending.get_ref().len() as u64;
        let ahead = self
            .ahead
            .as_ref()
            .filter(|j| j.start == end)
            .map_or(end, |j| j.end);
        let metadata = self
            .cues
            .as_ref()
            .and_then(cues::Cues::missing)
            .or_else(|| {
                self.index_range
                    .filter(|&(_, b)| b <= 256 * 1024 && b > end)
                    .map(|(a, _)| a.max(end))
            });
        let target = if let Some((ms, anchor)) = self.latest_preview.take() {
            let Some(at) = anchor.or_else(|| self.cues.as_ref()?.anchor(ms)) else {
                return;
            };
            crate::startup::measure("scrub_anchor", at);
            at
        } else if let Some(at) = metadata
            && !self.metadata_tried
        {
            self.metadata_tried = true;
            self.cache.pin(at);
            crate::startup::measure("warm_index", at);
            at
        } else {
            // Fill small recordings gradually after startup. Protect the
            // active range and avoid preloading multi-hour sparse sources.
            if !stable
                || !self.cache.ordinary()
                || self.throughput < self.bytes_per_second * 4
                || self
                    .last_fill
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(750))
                || self.ahead.as_ref().is_some_and(|f| !f.ready())
            {
                return;
            }
            let at = self.cache.through(ahead.max(self.offset));
            if at >= self.byte_len() || at.saturating_sub(self.offset) > self.bytes_per_second * 90
            {
                return;
            }
            self.last_fill = Some(std::time::Instant::now());
            crate::startup::measure("fill_range", at);
            at
        };
        if (self.block_start..end).contains(&target)
            || self
                .ahead
                .as_ref()
                .is_some_and(|j| (j.start..j.end).contains(&target))
            || self.cache.next(target) == Some(target)
        {
            return;
        }
        if let Ok(job) = self.schedule(target, false, true) {
            self.metrics.requests += 1;
            self.warm = Some(job);
        }
    }
    fn forward_boundary(&self) -> u64 {
        if self.pending.get_ref().is_empty() {
            self.cache.through(self.offset)
        } else {
            let end = self.block_start + self.pending.get_ref().len() as u64;
            if self.retain && self.playback_ticket {
                self.cache.through(end)
            } else {
                end
            }
        }
    }
    pub fn urgent_after_seek(&self) -> bool {
        self.playback_ticket
            && self.forward_boundary().saturating_sub(self.offset) * 1000 / self.bytes_per_second
                < 1500
    }
    fn replenish(&mut self) {
        if self.seek_started.is_some() || self.ahead.is_some() {
            return;
        }
        let end = self.forward_boundary();
        let remaining = end.saturating_sub(self.offset);
        // One forward transfer only. Allow at least four seconds of lead
        // or two recent transfer times, including admission and body latency.
        let lead = self
            .response_ms
            .max(262_144_000 / self.throughput.max(1))
            .saturating_mul(2)
            .clamp(4000, 12000);
        let watermark = (self.bytes_per_second * lead / 1000).clamp(BLOCK, 256 * 1024);
        let decision = if !self.streaming {
            "ahead_not_playing"
        } else if self.cancel.background() {
            "ahead_background"
        } else if self.cancel.0.seeking.load(Ordering::Acquire) || self.cancel.superseded() {
            "ahead_seeking"
        } else if commons(&self.url) {
            "ahead_host_pacing"
        } else if self.denial().is_some() {
            "ahead_denied"
        } else if self.renewal.as_ref().is_some_and(|(expiry, _)| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(true, |now| *expiry <= now.as_secs().saturating_add(30))
        }) {
            "ahead_renewal"
        } else if end >= self.byte_len() {
            "ahead_end"
        } else if (!self.pending.get_ref().is_empty() && self.offset < self.block_start)
            || self.offset > end
            || remaining > watermark
        {
            "ahead_buffered"
        } else if self.cache.next(end) == Some(end) {
            "ahead_cached"
        } else if self.retain {
            "ahead_playback"
        } else {
            "ahead_transient_only"
        };
        if self.last_decision != decision {
            crate::startup::measure(decision, remaining);
            self.last_decision = decision;
        }
        if matches!(decision, "ahead_playback" | "ahead_transient_only")
            && !self
                .warm
                .as_ref()
                .is_some_and(|f| (f.start..f.end).contains(&end))
            && let Ok(job) = self.schedule(end, true, false)
        {
            crate::startup::measure(
                "buffered_ms_estimate",
                remaining * 1000 / self.bytes_per_second,
            );
            self.metrics.requests += 1;
            self.ahead = Some(job);
        }
    }
    fn get_bytes(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // A refused later range stops new reads at the boundary. Do not
        // interrupt the already verified active block or retry the refusal.
        if self.pending.position() as usize >= self.pending.get_ref().len() {
            self.expire_history();
            self.archive();
            if let Some(reason) = self.denial() {
                // A failed jump can leave one already completed sequential
                // response. Drain only that contiguous playback buffer. Never
                // wait for a new transfer, replay history or renew the ticket.
                if !self.cancel.0.seeking.load(Ordering::Acquire)
                    && self
                        .ahead
                        .as_ref()
                        .is_some_and(|j| j.start == self.offset && j.ready())
                {
                    let mut job = self.ahead.take().unwrap();
                    let reply = job.wait(&self.cancel)?;
                    if reply.result.is_ok() {
                        self.accept(reply, job.start)?;
                        return self.pending.read(out);
                    }
                }
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
            if self
                .warm
                .as_ref()
                .is_some_and(|j| (j.start..j.end).contains(&self.offset))
            {
                self.collect_warm(true)?;
            }
            if self.ahead.as_ref().is_some_and(|j| {
                (self.retain && j.ready()) || j.start <= self.offset && self.offset < j.end
            }) {
                let mut job = self.ahead.take().unwrap();
                let relevant = (job.start..job.end).contains(&self.offset);
                crate::startup::mark(if job.ready() {
                    "ahead_ready"
                } else {
                    "ahead_wait"
                });
                let reply = job.wait(&self.cancel)?;
                match self.accept(reply, job.start) {
                    Ok(()) => {
                        let end = job.start + self.pending.get_ref().len() as u64;
                        if (job.start..end).contains(&self.offset) {
                            self.pending.set_position(self.offset - job.start);
                            return self.pending.read(out);
                        }
                        self.archive();
                    }
                    Err(e) if !relevant && optional_miss(&e) => {
                        crate::startup::mark("obsolete_ahead_discard");
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::TimedOut
                            && self.metrics.retries < TOTAL_RETRIES =>
                    {
                        self.metrics.retries += 1;
                        crate::startup::measure("transfer_retry", self.metrics.retries);
                        self.cancel.0.constrained.store(true, Ordering::Release);
                    }
                    Err(e) => return Err(e),
                }
            }
            if !self.retain {
                self.ahead = None;
            }
            self.expire_history();
            let lookup = std::time::Instant::now();
            let hit = self.cache.get(self.offset, out);
            if self.seek_started.is_some() {
                crate::startup::measure("cache_lookup_us", lookup.elapsed().as_micros() as u64);
            }
            if hit != 0 {
                self.metrics.cache_hits += 1;
                crate::startup::measure("seek_cache_hit", self.offset);
                return Ok(hit);
            }
            if self.cancel.0.seeking.load(Ordering::Acquire) {
                // A small index-free fixture can span 27 urgent ranges.
                // Never let a missing index trigger an unbounded podcast scan.
                if self.seek_requests >= 32
                    || self
                        .seek_started
                        .is_some_and(|t| t.elapsed() > Duration::from_secs(4))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "seek index unavailable",
                    ));
                }
                self.seek_requests += 1;
            }
            crate::startup::measure("cache_miss", self.offset);
            self.fetch()?;
        }
        self.pending.read(out)
    }
    fn fetch(&mut self) -> io::Result<()> {
        if let Some(reason) = self.denial() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
        }
        if let Some((expiry, renew)) = &mut self.renewal {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| protocol("clock unavailable"))?
                .as_secs();
            crate::startup::measure("ticket_remaining_s", expiry.saturating_sub(now));
            if *expiry <= now.saturating_add(30) {
                self.cancel.check()?;
                crate::startup::mark("ticket_renew");
                let (next, until, denial) = renew(&self.cancel).map_err(|error| {
                    let Some(reason) = error
                        .get_ref()
                        .and_then(|e| e.downcast_ref::<ProviderError>())
                        .copied()
                    else {
                        return error;
                    };
                    if reason.is_access_refusal() {
                        let _ = self.denial.set(reason);
                        return io::Error::new(io::ErrorKind::PermissionDenied, reason);
                    }
                    // The expired URL remains unusable. A temporary failure
                    // resolving its replacement is not a denial of other readers.
                    if matches!(
                        reason,
                        ProviderError::TransientNetwork
                            | ProviderError::Upstream(408 | 500 | 502 | 503 | 504)
                    ) {
                        return io::Error::new(io::ErrorKind::TimedOut, reason);
                    }
                    error
                })?;
                self.cancel.check()?;
                if self.cancel.superseded() {
                    return Err(io::Error::other("superseded media renewal"));
                }
                if let Some(reason) = self.denial.get().or_else(|| denial.get()) {
                    let _ = self.denial.set(*reason);
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, *reason));
                }
                let renewed_at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| protocol("clock unavailable"))?
                    .as_secs();
                if until <= renewed_at.saturating_add(30)
                    || next.scheme() != "https"
                    || !next.username().is_empty()
                    || next.password().is_some()
                    || next.fragment().is_some()
                {
                    return Err(protocol("invalid renewed media ticket"));
                }
                crate::startup::mark("ticket_renewed");
                self.denial = denial;
                self.url = next;
                *expiry = until;
            }
        }
        for attempt in 0..=RETRIES_PER_BLOCK {
            self.cancel.check()?;
            if let Some(reason) = self.denial() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
            self.metrics.requests += 1;
            let cancel = self.cancel.clone();
            let started = std::time::Instant::now();
            let result = with_media_slot(&self.url.clone(), Some(&cancel), || {
                let mut job = self.schedule(self.offset, false, false)?;
                let reply = job.wait(&cancel)?;
                self.accept(reply, job.start)
            });
            match result {
                Ok(()) => {
                    self.cancel.0.recovering.store(false, Ordering::Release);
                    if started.elapsed() >= Duration::from_millis(500) {
                        self.cancel.0.constrained.store(true, Ordering::Release);
                    }
                    self.block_start = self.offset;
                    self.pending.set_position(0);
                    return Ok(());
                }
                Err(error)
                    if error.kind() == io::ErrorKind::TimedOut
                        && attempt < RETRIES_PER_BLOCK
                        && self.metrics.retries < TOTAL_RETRIES =>
                {
                    self.cancel.0.constrained.store(true, Ordering::Release);
                    self.cancel.0.recovering.store(true, Ordering::Release);
                    self.metrics.retries += 1;
                    crate::startup::measure("transfer_retry", self.metrics.retries);
                    runtime()?.block_on(cancel.poll_transfer(
                        async {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            Ok(())
                        },
                        true,
                    ))?;
                }
                Err(error) => {
                    if let Some(reason) = error
                        .get_ref()
                        .and_then(|e| e.downcast_ref::<ProviderError>())
                    {
                        let _ = self.denial.set(*reason);
                    }
                    return Err(error);
                }
            }
        }
        unreachable!()
    }
}

async fn fetch_block(
    client: &backend::Delivery,
    (url, headers, denial): (&reqwest::Url, &reqwest::header::HeaderMap, &TicketDenial),
    (start, end): (u64, u64),
    expected_version: Option<&(u64, String)>,
    identity: &mut Option<(u64, reqwest::header::HeaderValue)>,
    bytes: &mut Vec<u8>,
    metrics: &mut Metrics,
) -> io::Result<Policy> {
    bytes.clear();
    let sent = std::time::Instant::now();
    let mut target = url.clone();
    let mut hops = 0;
    let mut response = loop {
        if let Some(reason) = denial.get() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, *reason));
        }
        crate::startup::measure("range_start", start);
        crate::startup::measure("range_end", end);
        crate::startup::measure("received_bytes", metrics.received_bytes);
        let hop = std::time::Instant::now();
        let response = client
            .range(
                &target,
                headers,
                (start, end),
                identity.as_ref().map(|(_, tag)| tag),
                REQUEST_TIMEOUT
                    .checked_sub(sent.elapsed())
                    .ok_or_else(|| transient("range deadline"))?,
            )
            .await?;
        crate::startup::measure("hop_headers_us", hop.elapsed().as_micros() as u64);
        crate::startup::measure("range_headers", response.status().as_u16().into());
        if !matches!(response.status().as_u16(), 302 | 307 | 308) {
            break response;
        }
        let mut locations = response.headers().get_all(reqwest::header::LOCATION).iter();
        let next = locations
            .next()
            .and_then(|v| v.to_str().ok())
            .filter(|_| {
                hops < 2
                    && locations.next().is_none()
                    && expected_version.is_some()
                    && headers
                        .keys()
                        .all(|name| name == reqwest::header::USER_AGENT)
            })
            .and_then(|location| crate::providers::youtube::media_redirect(&target, location))
            .filter(|next| next != url);
        let Some(next) = next else {
            crate::startup::mark("media_redirect_rejected");
            return Err(protocol("untrusted media redirect"));
        };
        hops += 1;
        metrics.requests += 1;
        crate::startup::measure("redirect_elapsed_us", sent.elapsed().as_micros() as u64);
        crate::startup::mark("media_redirect");
        target = next;
    };
    crate::startup::mark(match response.version() {
        reqwest::Version::HTTP_2 => "http_2",
        reqwest::Version::HTTP_11 => "http_11",
        _ => "http_other",
    });
    if expected_version.is_some() {
        access::observe(
            &response,
            (start, end),
            identity.as_ref().map(|(_, tag)| tag),
        );
    }
    match response.status().as_u16() {
        206 => {}
        401 | 403 => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                if response.status().as_u16() == 401 {
                    ProviderError::HttpUnauthorized
                } else {
                    ProviderError::MediaForbidden
                },
            ));
        }
        404 | 410 => {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                ProviderError::MediaGone,
            ));
        }
        429 => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                ProviderError::RateLimited,
            ));
        }
        408 | 500 | 502 | 503 | 504 => return Err(transient("temporary HTTP server error")),
        _ => return Err(protocol("expected HTTP 206")),
    }
    let headers = response.headers();
    // HeaderMap::get returns only the first value. Never admit an ambiguous
    // representation or range even if its first field looks plausible.
    for name in [CONTENT_RANGE, ETAG, LAST_MODIFIED, CONTENT_ENCODING] {
        if headers.get_all(name).iter().nth(1).is_some() {
            return Err(protocol("ambiguous range response metadata"));
        }
    }
    if headers
        .get(CONTENT_ENCODING)
        .is_some_and(|value| value != "identity")
    {
        return Err(protocol("encoded range response rejected"));
    }
    let (actual_start, actual_end, total) = headers
        .get(CONTENT_RANGE)
        .and_then(|v| parse_range(v.to_str().ok()?))
        .ok_or_else(|| protocol("missing or invalid Content-Range"))?;
    // A CDN may cap a large request at a smaller complete span. Retain all
    // offset and identity checks, and never accept a truncated response body.
    // Require at least a prefix-sized range to bound request amplification.
    if total == 0
        || actual_start != start
        || actual_end < start
        || actual_end > end.min(total - 1)
        || (actual_end < end.min(total - 1) && actual_end - start < 16 * 1024 - 1)
    {
        return Err(protocol("range offset or length mismatch"));
    }
    crate::startup::measure("representation_bytes", total);
    crate::startup::measure("returned_start", actual_start);
    crate::startup::measure("returned_end", actual_end);
    let cacheable = freshness::evaluate(
        headers,
        std::time::SystemTime::now(),
        std::time::Instant::now(),
        sent.elapsed(),
    );
    crate::startup::mark(cacheable.label());
    if let Policy::Fresh(until) = cacheable {
        crate::startup::measure(
            "fresh_ms",
            until
                .saturating_duration_since(std::time::Instant::now())
                .as_millis() as u64,
        )
    }
    let expected = actual_end - start + 1;
    if headers
        .get(CONTENT_LENGTH)
        .is_some_and(|v| v.to_str().ok().and_then(|s| s.parse::<u64>().ok()) != Some(expected))
    {
        return Err(protocol("Content-Length disagrees with Content-Range"));
    }
    // Only native tickets with a matching player and URL revision can use
    // Last-Modified. Never trust a date learned solely from a range response.
    if expected_version.is_some_and(|(length, _)| *length != total) {
        return Err(changed("media length mismatch"));
    }
    let tag = match headers.get(ETAG) {
        Some(tag) if strong_etag(tag) => tag,
        None if let Some((_, date)) = expected_version => headers
            .get(LAST_MODIFIED)
            .filter(|value| value.as_bytes() == date.as_bytes())
            .ok_or_else(|| changed("media revision mismatch"))?,
        _ => {
            crate::startup::mark(if headers.contains_key(ETAG) {
                "etag_not_strong"
            } else {
                "etag_absent"
            });
            return Err(protocol("strong ETag required for resumable transport"));
        }
    };
    if let Some((previous_total, previous_tag)) = identity.as_ref() {
        if *previous_total != total || previous_tag != tag {
            return Err(changed("media representation changed"));
        }
    } else {
        *identity = Some((total, tag.clone()));
    }
    // A fragmented first response should never grow the buffer past one block.
    // The validated span above bounds expected by the selected block size.
    let body_start = std::time::Instant::now();
    bytes.reserve_exact(expected as usize);
    loop {
        let deadline = REQUEST_TIMEOUT
            .saturating_sub(sent.elapsed())
            .min(Duration::from_secs(4));
        let chunk = match tokio::time::timeout(deadline, response.chunk()).await {
            Ok(Ok(Some(chunk))) => chunk,
            Ok(Ok(None)) => break,
            other => {
                if other.is_err() {
                    crate::startup::mark("body_timeout");
                }
                metrics.discarded_bytes += bytes.len() as u64;
                bytes.clear();
                crate::startup::mark("body_interrupted");
                return Err(transient("range body interrupted"));
            }
        };
        if bytes.is_empty() {
            crate::startup::measure("first_body_us", sent.elapsed().as_micros() as u64);
            crate::startup::mark("range_body");
        }
        metrics.received_bytes += chunk.len() as u64;
        if chunk.len() as u64 > expected - bytes.len() as u64 {
            return Err(protocol("oversized range body"));
        }
        bytes.extend_from_slice(&chunk);
        metrics.peak_block_bytes = metrics.peak_block_bytes.max(bytes.len());
    }
    if bytes.len() as u64 != expected {
        metrics.discarded_bytes += bytes.len() as u64;
        bytes.clear();
        crate::startup::mark("body_short");
        return Err(transient("short range body"));
    }
    metrics.verified_blocks += 1;
    metrics.last_body_us = body_start.elapsed().as_micros() as u64;
    crate::startup::measure("body_us", metrics.last_body_us);
    crate::startup::measure("range_total_us", sent.elapsed().as_micros() as u64);
    crate::startup::measure("range_ready", expected);
    Ok(cacheable)
}

impl Read for ResumableReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.prefix_only
            && self.pending.position() >= self.pending.get_ref().len() as u64
            && self.offset < self.byte_len()
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "prefix exhausted",
            ));
        }
        if let Some(kind) = self.failure.get() {
            return Err(io::Error::new(*kind, "transport already failed"));
        }
        let result: io::Result<usize> = (|| {
            self.cancel.check()?;
            if self.offset >= self.identity.as_ref().expect("validated identity").0 {
                return Ok(0);
            }
            if self.cancel.superseded() {
                return Err(io::Error::other("superseded media read"));
            }
            if self.offset == 0
                && self.metrics.verified_blocks == 1
                && self.retain
                && !self.cancel.background()
                && !self.cache.initialized()
            {
                self.cache.init(self.byte_len());
            }
            let count = self.get_bytes(out)?;
            self.offset += count as u64;
            self.replenish();
            Ok(count)
        })();
        if let Err(error) = &result
            && error.kind() != io::ErrorKind::Unsupported
            && !(self.cancel.superseded() && error.kind() == io::ErrorKind::Other)
        {
            let _ = self.failure.set(error.kind());
        }
        result
    }
}

impl Seek for ResumableReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.cancel.check()?;
        self.expire_history();
        let length = self.identity.as_ref().expect("validated identity").0;
        let next = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(delta) => self.offset.checked_add_signed(delta),
            SeekFrom::End(delta) => length.checked_add_signed(delta),
        }
        .ok_or_else(|| protocol("invalid seek offset"))?;
        // Keep the verified block across length probes and short seeks. A miss
        // parks the cursor at the end, deferring a new request until a read.
        let len = self.pending.get_ref().len() as u64;
        crate::startup::measure("seek", next);
        let relative = next.checked_sub(self.block_start).unwrap_or(len);
        self.pending.set_position(relative.min(len));
        self.offset = next;
        Ok(self.offset)
    }
}

#[cfg(test)]
#[path = "audio_engine/ticket_tests.rs"]
mod ticket_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn commons_requests_are_serialized_cancellable_and_host_specific() {
        let media = reqwest::Url::parse("https://upload.wikimedia.org/a.wav").unwrap();
        let other = reqwest::Url::parse("https://upload.wikimedia.org.example.org/a").unwrap();
        let token = Cancellation::default();
        let started = Instant::now();
        with_media_slot(&media, None, || {
            token.cancel();
            let err = with_media_slot(&media, Some(&token), || Ok(())).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::ConnectionAborted);
            assert!(with_media_slot(&other, None, || Ok(())).is_ok());
            Ok(())
        })
        .unwrap();
        with_media_slot(&media, None, || Ok(())).unwrap();
        assert!(started.elapsed() >= COMMONS_INTERVAL);
    }

    #[test]
    fn length_probe_and_short_seeks_reuse_verified_bytes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/test", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 8192);
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream
                .write_all(
                    b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-4/5\r\n\
                      Content-Length: 5\r\nETag: \"v1\"\r\nConnection: close\r\n\r\nabcde",
                )
                .unwrap();
        });
        let mut reader = ResumableReader::open(&url, Cancellation::default()).unwrap();
        server.join().unwrap();

        let mut buf = [0; 3];
        reader.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"abc");
        assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), 5);
        assert_eq!(reader.read(&mut buf).unwrap(), 0);
        reader.seek(SeekFrom::End(-3)).unwrap();
        reader.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"cde");
        reader.rewind().unwrap();
        reader.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"abc");
        assert_eq!(reader.metrics().requests, 1);
        assert_eq!(reader.metrics().verified_blocks, 1);
        assert_eq!(reader.metrics().received_bytes, 5);
        let original = reader.identity.clone();
        reader.renew_before_expiry(1, |_| {
            Ok((
                reqwest::Url::parse("https://example.invalid/stale").unwrap(),
                1,
            ))
        });
        assert_eq!(
            reader.fetch().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(reader.identity, original);
        assert_eq!(reader.metrics().requests, 1);
    }

    #[test]
    fn capped_ranges_continue_at_the_verified_boundary() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for start in [0, 16384, 32768] {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    s.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                    assert!(request.len() < 8192);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.contains(&format!("range: bytes={start}-")));
                if start > 0 {
                    assert!(request.contains("if-range: \"v1\""));
                }
                let end = (start + 16383).min(32999);
                let len = end - start + 1;
                write!(s, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/33000\r\nContent-Length: {len}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n").unwrap();
                s.write_all(&vec![(start / 16384) as u8; len]).unwrap();
            }
        });
        let mut reader = ResumableReader::open(&url, Default::default()).unwrap();
        let mut body = Vec::new();
        reader.read_to_end(&mut body).unwrap();
        assert_eq!(body.len(), 33000);
        assert!(
            body.iter()
                .enumerate()
                .all(|(i, b)| *b == (i / 16384) as u8)
        );
        assert_eq!(reader.metrics().requests, 3);
        server.join().unwrap();
        // An expired ticket can encounter a service-level refusal during
        // renewal. Do not turn it into a generic decoder error or a new GET.
        reader.renew_ticket(1, |_| Err(io::Error::other(ProviderError::LoginRequired)));
        assert!(reader.fetch().is_err());
        assert_eq!(reader.denial(), Some(ProviderError::LoginRequired));
        assert_eq!(reader.metrics().requests, 3);
    }

    #[test]
    fn pinned_audio_uses_small_prefix_then_bounded_larger_ranges() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (start, end) in [(0, 16383), (16384, 278527), (278528, 299999)] {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut raw = Vec::new();
                while !raw.ends_with(b"\r\n\r\n") {
                    assert!(raw.len() < 8192);
                    let mut byte = [0];
                    s.read_exact(&mut byte).unwrap();
                    raw.push(byte[0]);
                }
                assert!(
                    String::from_utf8(raw)
                        .unwrap()
                        .to_ascii_lowercase()
                        .contains(&format!("range: bytes={start}-{end}\r\n"))
                );
                let len = end - start + 1;
                write!(s, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/300000\r\nContent-Length: {len}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n").unwrap();
                s.write_all(&vec![42; len]).unwrap();
            }
        });
        let mut reader = ResumableReader::open_with_headers(
            &url,
            Default::default(),
            Default::default(),
            Some((300000, "test".into())),
            Default::default(),
        )
        .unwrap();
        let mut body = Vec::new();
        reader.read_to_end(&mut body).unwrap();
        assert_eq!(body, vec![42; 300000]);
        assert_eq!(reader.metrics().requests, 3);
        assert_eq!(reader.metrics().peak_block_bytes, 256 * 1024);
        for at in [5000, 100000, 290000, 16380] {
            reader.seek(SeekFrom::Start(at)).unwrap();
            let mut bytes = [0; 64];
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, [42; 64]);
        }
        assert_eq!(reader.metrics().requests, 3);
        assert!(reader.metrics().cache_hits >= 4);
        server.join().unwrap();
    }

    #[test]
    fn pinned_date_checks_every_range_and_preserves_ticket_agent() {
        const DATE: &str = "Thu, 06 Nov 2025 08:01:39 GMT";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (start, end, date) in [
                (0, 16383, DATE),
                (65536, 65539, DATE),
                (16384, 65535, "Thu, 06 Nov 2025 08:01:40 GMT"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 8192);
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.contains("user-agent: fixture-player\r\n"));
                assert!(request.contains(&format!("range: bytes={start}-{end}\r\n")));
                if start != 0 {
                    assert!(
                        request.contains(&format!("if-range: {DATE}\r\n").to_ascii_lowercase())
                    );
                }
                let count = end - start + 1;
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/65540\r\nContent-Length: {count}\r\nLast-Modified: {date}\r\nConnection: close\r\n\r\n").unwrap();
                let _ = stream.write_all(&vec![42; count]);
            }
        });
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::USER_AGENT,
            "fixture-player".parse().unwrap(),
        );
        let mut reader = ResumableReader::open_with_headers(
            &url,
            Default::default(),
            headers,
            Some((65540, DATE.into())),
            Default::default(),
        )
        .unwrap();
        reader.seek(SeekFrom::End(-4)).unwrap();
        let mut bytes = [0; 4];
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [42; 4]);
        reader.rewind().unwrap();
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [42; 4]);
        assert_eq!(reader.metrics().requests, 2);
        assert_eq!(reader.metrics().cache_hits, 1);
        // Only the hole between the verified prefix and tail is requested.
        // The server has changed its revision. Reject the new bytes.
        reader.seek(SeekFrom::Start(16384)).unwrap();
        assert_eq!(
            reader.read(&mut bytes).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(reader.metrics().verified_blocks, 2);
        assert_eq!(reader.metrics().retries, 0);
        server.join().unwrap();
    }

    #[test]
    fn superseded_ranges_cancel_without_revoking_the_track() {
        let token = Cancellation::default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            token.interrupt_range();
            let result: io::Result<()> = token.poll_transfer(std::future::pending(), true).await;
            assert!(result.is_err());
            token.check().unwrap();
            token.begin_seek();
            token.poll_transfer(async { Ok(()) }, true).await.unwrap();
        });
    }

    #[test]
    fn cancellation_interrupts_inflight_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/test", listener.local_addr().unwrap());
        let cancel = Cancellation::default();
        let signal = cancel.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-3/4\r\nContent-Length: 4\r\nETag: \"v1\"\r\n\r\na");
            signal.cancel();
            thread::sleep(Duration::from_millis(300));
        });
        let start = Instant::now();
        let error = ResumableReader::open(&url, cancel).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert!(start.elapsed() < Duration::from_secs(2));
        server.join().unwrap();
    }

    #[test]
    fn etag_requires_strong_quoted_identity() {
        for bad in ["W/\"abc\"", "abc", "*", "\"a\"b\""] {
            assert!(!strong_etag(&bad.parse().unwrap()));
        }
        assert!(strong_etag(&"\"abc\"".parse().unwrap()));
    }
}
