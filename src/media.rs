//! Source adapters for the single persistent playback engine.
use crate::queue::MediaInput;
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use veloce::transport::{Cancellation, ResumableReader};

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Entry {
    File(OsString),
    Http(String),
    External(String),
}

pub(crate) static OFFLINE: AtomicBool = AtomicBool::new(false);
pub(crate) static DOWNLOADED_ONLY: AtomicBool = AtomicBool::new(false);
pub(crate) fn local_only() -> bool {
    OFFLINE.load(Ordering::Acquire) || DOWNLOADED_ONLY.load(Ordering::Acquire)
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.kind())
    }
}

impl Entry {
    pub fn parse(arg: OsString) -> crate::Result<Self> {
        if let Some(s) = arg.to_str() {
            if s.starts_with("rss:") {
                crate::streaming::StreamingBackend::remote(s)?;
                return Ok(Self::Http(s.to_owned()));
            }
            if let Some(id) = s.strip_prefix("yt:") {
                return Ok(Self::External(crate::youtube_input::video_id(id)?));
            }
            if s.starts_with("http://") || s.starts_with("https://") {
                if let Ok(id) = crate::youtube_input::video_id(s) {
                    return Ok(Self::External(id));
                }
                if s.len() > 8192 {
                    return Err("media URL too long".into());
                }
                return Ok(Self::Http(s.to_owned()));
            }
            if s.contains("://") {
                return Err("unsupported media scheme".into());
            }
        }
        if arg.is_empty() {
            return Err("empty media path".into());
        }
        Ok(Self::File(arg))
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::File(_) => "file",
            Self::Http(_) => "http-range",
            Self::External(_) => "innertube",
        }
    }
}

pub type Cancel = Cancellation;

struct Local {
    file: std::fs::File,
    cancel: Cancellation,
    failure: Arc<OnceLock<io::ErrorKind>>,
}

impl Read for Local {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.cancel.check()?;
        self.file.read(out).inspect_err(|error| {
            let _ = self.failure.set(error.kind());
        })
    }
}

impl Seek for Local {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.cancel.check()?;
        self.file.seek(pos).inspect_err(|error| {
            let _ = self.failure.set(error.kind());
        })
    }
}

struct SharedRange(Arc<Mutex<ResumableReader>>);

impl Read for SharedRange {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.lock().unwrap().read(out)
    }
}

impl Seek for SharedRange {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.lock().unwrap().seek(pos)
    }
}

pub struct Prepared {
    pub reader: Box<dyn MediaInput>,
    pub byte_len: Option<u64>,
    pub hint: Option<&'static str>,
    pub completion: Completion,
    pub alternative: Option<Box<Recording>>,
}

pub enum Completion {
    File(Arc<OnceLock<io::ErrorKind>>, Option<f64>),
    Http(Arc<Mutex<ResumableReader>>, Option<f64>),
}

pub struct Finished {
    pub expected_duration: Option<f64>,
    pub metrics: serde_json::Value,
}

impl Completion {
    pub fn finish(&mut self) -> crate::Result<Finished> {
        let (duration, metrics) = match self {
            Self::File(failure, duration) => {
                if let Some(kind) = failure.get() {
                    return Err(io::Error::new(*kind, "local media read failed").into());
                }
                (*duration, serde_json::json!({}))
            }
            Self::Http(reader, duration) => {
                let reader = reader.lock().unwrap();
                let m = reader.metrics();
                veloce::startup::measure("received_bytes", m.received_bytes);
                veloce::startup::measure("verified_blocks", m.verified_blocks);
                if let Some(kind) = reader.failure.get() {
                    if duration.is_some() {
                        if let Some(reason) = reader.denial() {
                            return Err(reason.into());
                        }
                        if *kind == io::ErrorKind::TimedOut {
                            return Err(veloce::providers::ProviderError::TransientNetwork.into());
                        }
                    }
                    return Err(io::Error::new(*kind, "resumable media read failed").into());
                }
                (
                    *duration,
                    serde_json::json!({
                        "requests": m.requests, "retries": m.retries, "cache_hits":m.cache_hits, "at_end":reader.at_end(),"received_bytes":m.received_bytes,
                        "verified_blocks": m.verified_blocks, "discarded_bytes": m.discarded_bytes,
                        "peak_block_bytes": m.peak_block_bytes,
                    }),
                )
            }
        };
        Ok(Finished {
            expected_duration: duration,
            metrics,
        })
    }
}

// Resolve offline audio at the last possible moment. A saved song keeps its
// catalogue identity in the queue, likes, history, lyrics and session restore.
#[cfg(studio_frontend)]
#[derive(Clone)]
pub(crate) struct SavedAudio {
    pub path: std::path::PathBuf,
    pub bytes: u64,
    pub seconds: f64,
    pub webm: bool,
}

#[cfg(studio_frontend)]
pub(crate) static SAVED: std::sync::RwLock<std::collections::BTreeMap<String, SavedAudio>> =
    std::sync::RwLock::new(std::collections::BTreeMap::new());

#[cfg(studio_frontend)]
pub(crate) fn available_offline(entry: &Entry) -> bool {
    match entry {
        Entry::External(id) => SAVED.read().is_ok_and(|index| index.contains_key(id)),
        Entry::File(_) => true,
        Entry::Http(_) => false,
    }
}

pub fn open(entry: &Entry, attach: impl Fn(Cancel)) -> crate::Result<Prepared> {
    open_attached(entry, Cancel::default(), &attach)
}

pub fn open_with(entry: &Entry, token: Cancel) -> crate::Result<Prepared> {
    open_attached(entry, token, &|_| {})
}

fn open_attached(entry: &Entry, token: Cancel, attach: &dyn Fn(Cancel)) -> crate::Result<Prepared> {
    #[cfg(studio_frontend)]
    if let Entry::External(id) = entry {
        let saved = SAVED.read().ok().and_then(|index| index.get(id).cloned());
        if let Some(copy) = saved
            && std::fs::symlink_metadata(&copy.path)
                .is_ok_and(|m| m.is_file() && m.len() == copy.bytes)
        {
            let mut local = open_attached(&Entry::File(copy.path.into_os_string()), token, attach)?;
            local.hint = Some(if copy.webm { "webm" } else { "m4a" });
            if let Completion::File(_, duration) = &mut local.completion {
                *duration = Some(copy.seconds);
            }
            veloce::startup::mark("offline_copy");
            return Ok(local);
        }
    }
    if !matches!(entry, Entry::File(_)) && local_only() {
        return Err("Play a download or local file in this mode".into());
    }
    // A prohibited remote open must never publish an active transport.
    attach(token.clone());
    token.check()?;
    match entry {
        Entry::File(path) => {
            let mut file = std::fs::File::open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() {
                return Err("media path must be a regular file".into());
            }
            let mut head = [0; 12];
            let n = file.read(&mut head)?;
            file.rewind()?;
            let hint = if head[..n].starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
                Some("webm")
            } else if n >= 8 && &head[4..8] == b"ftyp" {
                Some("m4a")
            } else {
                None
            };
            let failure = Arc::new(OnceLock::new());
            Ok(Prepared {
                reader: Box::new(Local {
                    file,
                    cancel: token,
                    failure: failure.clone(),
                }),
                byte_len: Some(metadata.len()),
                hint,
                alternative: None,
                completion: Completion::File(failure, None),
            })
        }
        Entry::Http(url) => crate::streaming::StreamingBackend::remote(url)?.open(token),
        Entry::External(id) => crate::streaming::StreamingBackend::NativeYouTube(id).open(token),
    }
}

pub(crate) fn http(source: ResumableReader) -> Prepared {
    let byte_len = source.byte_len();
    let hint = if source.webm() {
        Some("webm")
    } else {
        source.fragmented_aac().then_some("m4a")
    };
    let reader = Arc::new(Mutex::new(source));
    Prepared {
        reader: Box::new(SharedRange(reader.clone())),
        byte_len: Some(byte_len),
        hint,
        alternative: None,
        completion: Completion::Http(reader, None),
    }
}

use veloce::providers::{
    ProviderError,
    youtube::{LeanProvider, Recording},
};

// Two reusable resolver sessions. The registry is held only for admission,
// never over HTTP. Independent recordings can resolve concurrently.
static POOL: [Mutex<Option<LeanProvider>>; 2] = [const { Mutex::new(None) }; 2];
type Answer = std::result::Result<Recording, ProviderError>;
type Flight = Arc<OnceLock<Option<Answer>>>;
static IN_FLIGHT: Mutex<std::collections::BTreeMap<String, Flight>> =
    Mutex::new(std::collections::BTreeMap::new());

#[cfg(studio_frontend)]
pub(crate) fn cached_captions(id: &str) -> Option<Arc<serde_json::Value>> {
    POOL.iter()
        .find_map(|p| Some(p.try_lock().ok()?.as_ref()?.cached(id)?.captions.clone()))
}

fn coalesce(
    id: &str,
    stop: &Cancellation,
    work: impl FnOnce() -> Answer,
) -> crate::Result<Recording> {
    loop {
        stop.check()?;
        let (owner, flight) = {
            let mut flights = IN_FLIGHT
                .lock()
                .map_err(|_| "resolver registry unavailable")?;
            if let Some(f) = flights.get(id) {
                (false, f.clone())
            } else {
                if flights.len() >= 8 {
                    return Err(ProviderError::TransientNetwork.into());
                }
                let f = Flight::default();
                flights.insert(id.to_owned(), f.clone());
                veloce::startup::measure("resolver_inflight", flights.len() as u64);
                (true, f)
            }
        };
        if owner {
            struct Release<'a>(&'a str, Flight);
            impl Drop for Release<'_> {
                fn drop(&mut self) {
                    if let Ok(mut flights) = IN_FLIGHT.lock() {
                        flights.remove(self.0);
                        veloce::startup::measure("resolver_inflight", flights.len() as u64);
                    }
                    let _ = self.1.set(None);
                }
            }
            let _release = Release(id, flight.clone());
            let answer = work();
            // An abandoned lookup with no reply may be taken over. A completed
            // denial belongs to the shared lookup even when its owner leaves.
            if stop.check().is_ok()
                || answer.is_ok()
                || matches!(answer, Err(reason) if reason.is_access_refusal())
            {
                let _ = flight.set(Some(answer.clone()));
            }
            stop.check()?;
            return Ok(answer?);
        }
        veloce::startup::mark("resolver_join");
        while flight.get().is_none() {
            stop.check()?;
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        stop.check()?;
        veloce::startup::mark("resolver_join_done");
        if let Some(Some(answer)) = flight.get() {
            return Ok(answer.clone()?);
        }
    }
}

#[cfg(studio_frontend)]
static WARMING: Mutex<Option<Cancellation>> = Mutex::new(None);

#[cfg(studio_frontend)]
pub(crate) fn warm_visitor() {
    if local_only() {
        return;
    }
    let Ok(mut slot) = WARMING.try_lock() else {
        return;
    };
    if slot.is_some() {
        return;
    }
    let Ok(runtime) = veloce::transport::runtime() else {
        return;
    };
    let stop = Cancellation::default();
    stop.set_background(true);
    *slot = Some(stop.clone());
    runtime.spawn_blocking(move || {
        let _scope = veloce::startup::Trace::start("search_warm").enter();
        if !local_only() {
            veloce::transport::warm_client();
            let _ = LeanProvider::prime_visitor(stop);
        }
        if let Ok(mut slot) = WARMING.lock() {
            *slot = None;
        }
    });
}
#[cfg(studio_frontend)]
pub(crate) fn cancel_warmup() {
    if let Ok(slot) = WARMING.lock()
        && let Some(stop) = slot.as_ref()
    {
        stop.cancel();
    }
}

pub(crate) fn recording(id: &str, stop: Cancellation) -> crate::Result<Recording> {
    if OFFLINE.load(Ordering::Acquire) {
        return Err("Offline Mode".into());
    }
    let start = std::time::Instant::now();
    let result = coalesce(id, &stop, || resolve(id, stop.clone()));
    veloce::startup::measure("resolver_total_us", start.elapsed().as_micros() as u64);
    result
}

fn resolve(id: &str, stop: Cancellation) -> Answer {
    let start = std::time::Instant::now();
    veloce::startup::mark("resolver_wait");
    let mut guard = loop {
        if stop.check().is_err() || OFFLINE.load(Ordering::Acquire) {
            return Err(ProviderError::ResolverFailed);
        }
        let mut first = None;
        // Reserve lane zero for a user selection or ticket renewal. A
        // download and a speculative next track cannot occupy both lanes.
        for (index, lane) in POOL.iter().enumerate() {
            if let Ok(guard) = lane.try_lock() {
                if let Some(cached) = guard.as_ref().and_then(|p| p.cached(id)) {
                    veloce::startup::mark("ticket_hit");
                    return Ok(cached.clone());
                }
                if first.is_none() && (index != 0 || !stop.background()) {
                    first = Some(guard);
                }
            }
        }
        if let Some(guard) = first {
            break guard;
        }
        if POOL.iter().all(Mutex::is_poisoned) {
            return Err(ProviderError::ResolverFailed);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    veloce::startup::mark("resolver_acquired");
    stop.check().map_err(|_| ProviderError::ResolverFailed)?;
    if guard.is_none() {
        *guard = Some(LeanProvider::new()?);
    }
    veloce::startup::measure("resolver_wait_us", start.elapsed().as_micros() as u64);
    let provider = guard.as_mut().ok_or(ProviderError::ResolverFailed)?;
    let (requests, bytes) = provider.metrics();
    let answer = provider.recording(id, stop);
    veloce::startup::mark("resolver_done");
    let (total, size) = provider.metrics();
    veloce::startup::stderr_line(format_args!(
        "resolver_result={}",
        serde_json::json!({"provider":"innertube","ms":start.elapsed().as_secs_f64()*1000.0,"requests":total-requests,"bytes":size-bytes,"cache_hit":total==requests && answer.is_ok(),"error":answer.as_ref().err().map(|e|e.to_string())})
    ));
    answer
}

pub(crate) fn native_open(id: &str, stop: Cancellation) -> crate::Result<Prepared> {
    veloce::startup::stderr_line(format_args!("playback_provider=innertube"));
    let record = recording(id, stop.clone())?;
    veloce::startup::mark("l1_resolved");
    let backup = record.alternative();
    let first = open_recording(record, stop.clone());
    if let Ok(mut prepared) = first {
        prepared.alternative = backup.map(Box::new);
        return Ok(prepared);
    }
    recover_open(first, &stop, || {
        backup.map(|alt| open_recording(alt, stop.clone()))
    })
}

pub(crate) fn recover_open(
    first: crate::Result<Prepared>,
    stop: &Cancellation,
    backup: impl FnOnce() -> Option<crate::Result<Prepared>>,
) -> crate::Result<Prepared> {
    if let Err(error) = &first
        && stop.check().is_ok()
        && matches!(
            error.downcast_ref::<ProviderError>(),
            Some(
                ProviderError::InvalidResponse
                    | ProviderError::TransientNetwork
                    | ProviderError::ExpiredTicket
            )
        )
    {
        let started = std::time::Instant::now();
        if let Some(result) = backup() {
            veloce::startup::measure("fallback_open_us", started.elapsed().as_micros() as u64);
            return result;
        }
    }
    first
}

pub(crate) fn open_recording(record: Recording, stop: Cancellation) -> crate::Result<Prepared> {
    stop.check()?;
    if let Some(denial) = record.denial.get() {
        return Err((*denial).into());
    }
    record.ticket.ensure_fresh()?;
    let webm = record.webm;
    veloce::startup::mark(if webm { "format_opus" } else { "format_aac_lc" });
    veloce::startup::measure("audio_bitrate", record.ticket.bitrate);
    if let Some(until) = record.ticket.expires_at
        && let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
    {
        veloce::startup::measure("ticket_remaining_s", until.saturating_sub(now.as_secs()));
    }
    let mut source = record.open_playback(stop).map_err(|error| {
        record.denial.get().copied().unwrap_or(match error.kind() {
            io::ErrorKind::TimedOut => veloce::providers::ProviderError::TransientNetwork,
            _ => veloce::providers::ProviderError::InvalidResponse,
        })
    })?;
    source.index_range = record.index;
    let duration = record.song.duration_ms;
    if let Some(expiry) = record.ticket.expires_at {
        let id = record.song.id.clone();
        source.renew_ticket(expiry, move |stop| {
            let item = recording(&id, stop.clone()).map_err(|error| {
                io::Error::other(
                    error
                        .downcast_ref::<veloce::providers::ProviderError>()
                        .copied()
                        .unwrap_or(veloce::providers::ProviderError::ResolverFailed),
                )
            })?;
            let item = if record.same_audio(&item) {
                item
            } else {
                item.alternative()
                    .filter(|other| record.same_audio(other))
                    .ok_or_else(|| io::Error::other("recording changed"))?
            };
            let renewed = reqwest::Url::parse(&item.ticket.url)
                .map_err(|_| io::Error::other("bad ticket"))?;
            Ok((
                renewed,
                item.ticket
                    .expires_at
                    .ok_or_else(|| io::Error::other("missing expiration"))?,
                item.denial,
            ))
        });
    }
    let len = source.byte_len();
    let hint = if webm {
        Some("webm")
    } else {
        source.fragmented_aac().then_some("m4a")
    };
    let reader = Arc::new(Mutex::new(source));
    Ok(Prepared {
        reader: Box::new(SharedRange(reader.clone())),
        byte_len: Some(len),
        hint,
        alternative: None,
        completion: Completion::Http(reader, duration.map(|ms| ms as f64 / 1000.0)),
    })
}

#[cfg(test)]
#[test]
fn cancelled_owner_does_not_replay_a_completed_refusal() {
    for reason in [
        ProviderError::HttpForbidden,
        ProviderError::HttpUnauthorized,
        ProviderError::RateLimited,
        ProviderError::LoginRequired,
        ProviderError::BotVerificationRequired,
        ProviderError::AgeVerificationRequired,
        ProviderError::ResolverFailed,
    ] {
        let id = "cancel-flight";
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let owner = scope.spawn(move || {
                let stop = Cancellation::default();
                let error = coalesce(id, &stop, || {
                    tx.send(()).unwrap();
                    let start = std::time::Instant::now();
                    while Arc::strong_count(&IN_FLIGHT.lock().unwrap()[id]) < 4 {
                        assert!(start.elapsed().as_secs() < 5);
                        std::thread::yield_now();
                    }
                    // The response arrived, but the owner was superseded before publication.
                    stop.cancel();
                    Err(reason)
                })
                .err()
                .unwrap();
                assert_eq!(
                    error.downcast_ref::<io::Error>().unwrap().kind(),
                    io::ErrorKind::ConnectionAborted
                );
            });
            rx.recv().unwrap();
            let error = coalesce(id, &Cancellation::default(), || Err(ProviderError::Network))
                .err()
                .unwrap();
            let expected = if reason == ProviderError::ResolverFailed {
                ProviderError::Network // No provider reply. The listener can become owner.
            } else {
                reason
            };
            assert_eq!(error.downcast_ref::<ProviderError>(), Some(&expected));
            owner.join().unwrap();
        });
        assert!(!IN_FLIGHT.lock().unwrap().contains_key(id));
    }
}

#[cfg(test)]
#[test]
fn concurrent_listeners_share_one_denial() {
    let id = "flight-test";
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let owner = scope.spawn(move || {
            let result = coalesce(id, &Cancellation::default(), || {
                tx.send(()).unwrap();
                let start = std::time::Instant::now();
                while Arc::strong_count(&IN_FLIGHT.lock().unwrap()[id]) < 4 {
                    assert!(start.elapsed().as_secs() < 5);
                    std::thread::yield_now();
                }
                Err(ProviderError::MediaForbidden)
            });
            assert!(result.is_err());
        });
        rx.recv().unwrap();
        let err = coalesce(id, &Cancellation::default(), || {
            panic!("duplicate resolver")
        })
        .err()
        .unwrap();
        assert_eq!(
            err.downcast_ref::<ProviderError>(),
            Some(&ProviderError::MediaForbidden)
        );
        owner.join().unwrap();
    });
    assert!(!IN_FLIGHT.lock().unwrap().contains_key(id));
    for reason in [
        ProviderError::HttpForbidden,
        ProviderError::RateLimited,
        ProviderError::BotVerificationRequired,
        ProviderError::MediaForbidden,
    ] {
        assert!(
            recover_open(Err(reason.into()), &Cancellation::default(), || panic!(
                "denied"
            ))
            .is_err()
        );
    }
}
