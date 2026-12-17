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

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.kind())
    }
}

impl Entry {
    pub fn parse(arg: OsString) -> crate::Result<Self> {
        if let Some(s) = arg.to_str() {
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
    #[cfg(studio_frontend)]
    if let Entry::External(id) = entry {
        let saved = SAVED.read().ok().and_then(|index| index.get(id).cloned());
        if let Some(copy) = saved
            && std::fs::symlink_metadata(&copy.path)
                .is_ok_and(|m| m.is_file() && m.len() == copy.bytes)
        {
            let mut local = open(&Entry::File(copy.path.into_os_string()), attach)?;
            local.hint = Some("m4a");
            if let Completion::File(_, duration) = &mut local.completion {
                *duration = Some(copy.seconds);
            }
            veloce::startup::mark("offline_copy");
            return Ok(local);
        }
    }
    if !matches!(entry, Entry::File(_)) && OFFLINE.load(Ordering::Acquire) {
        return Err("Offline Mode requires a local audio file".into());
    }
    let token = Cancellation::default();
    attach(token.clone());
    token.check()?;
    match entry {
        Entry::File(path) => {
            let file = std::fs::File::open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() {
                return Err("media path must be a regular file".into());
            }
            let failure = Arc::new(OnceLock::new());
            Ok(Prepared {
                reader: Box::new(Local {
                    file,
                    cancel: token,
                    failure: failure.clone(),
                }),
                byte_len: Some(metadata.len()),
                hint: None,
                completion: Completion::File(failure, None),
            })
        }
        Entry::Http(url) => {
            let source = ResumableReader::open(url, token)?;
            let byte_len = source.byte_len();
            let hint = source.fragmented_aac().then_some("m4a");
            let reader = Arc::new(Mutex::new(source));
            Ok(Prepared {
                reader: Box::new(SharedRange(reader.clone())),
                byte_len: Some(byte_len),
                hint,
                completion: Completion::Http(reader, None),
            })
        }
        Entry::External(id) => native_open(id, token),
    }
}

static POOL: Mutex<Option<veloce::providers::youtube::LeanProvider>> = Mutex::new(None);

#[cfg(studio_frontend)]
pub(crate) fn cached_captions(id: &str) -> Option<Arc<serde_json::Value>> {
    Some(POOL.try_lock().ok()?.as_ref()?.cached(id)?.captions.clone())
}

pub(crate) fn recording(
    id: &str,
    stop: Cancellation,
) -> crate::Result<veloce::providers::youtube::Recording> {
    use veloce::providers::youtube::LeanProvider;
    let start = std::time::Instant::now();
    stop.check()?;
    if OFFLINE.load(Ordering::Acquire) {
        return Err("Offline Mode".into());
    }
    veloce::startup::mark("resolver_wait");
    // A cancelled speculative worker must not block its owner's join behind
    // another request (including an unrelated ticket refresh).
    let mut guard = loop {
        stop.check()?;
        if OFFLINE.load(Ordering::Acquire) {
            return Err("Offline Mode".into());
        }
        match POOL.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err("Native resolver unavailable".into());
            }
        }
    };
    veloce::startup::mark("resolver_acquired");
    stop.check()?;
    if guard.is_none() {
        *guard = Some(LeanProvider::new()?);
    }
    let provider = guard.as_mut().ok_or("Native resolver unavailable")?;
    let (requests, bytes) = provider.metrics();
    let answer = provider.recording(id, stop);
    veloce::startup::mark("resolver_done");
    let (total, size) = provider.metrics();
    eprintln!(
        "resolver_result={}",
        serde_json::json!({"provider":"innertube","ms":start.elapsed().as_secs_f64()*1000.0,"requests":total-requests,"bytes":size-bytes,"cache_hit":total==requests && answer.is_ok(),"error":answer.as_ref().err().map(|e|e.to_string())})
    );
    Ok(answer?)
}

impl Prepared {
    pub fn reusable(&self) -> bool {
        matches!(&self.completion,Completion::Http(reader,_) if reader.lock().unwrap().signed_range_fresh())
    }
}

pub(crate) fn native_open(id: &str, stop: Cancellation) -> crate::Result<Prepared> {
    eprintln!("playback_provider=innertube");
    let record = recording(id, stop.clone())?;
    record.ticket.ensure_fresh()?;
    veloce::startup::mark("format_aac_lc");
    veloce::startup::measure("audio_bitrate", record.ticket.bitrate);
    if let Some(until) = record.ticket.expires_at
        && let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
    {
        veloce::startup::measure("ticket_remaining_s", until.saturating_sub(now.as_secs()));
    }
    let mut source = record.open_audio(stop).map_err(|error| {
        record.denial.get().copied().unwrap_or(match error.kind() {
            io::ErrorKind::TimedOut => veloce::providers::ProviderError::TransientNetwork,
            _ => veloce::providers::ProviderError::InvalidResponse,
        })
    })?;
    let duration = record.song.duration_ms;
    if let Some(expiry) = record.ticket.expires_at {
        let id = id.to_owned();
        source.renew_ticket(expiry, move |stop| {
            let item = recording(&id, stop.clone()).map_err(|error| {
                io::Error::other(
                    error
                        .downcast_ref::<veloce::providers::ProviderError>()
                        .copied()
                        .unwrap_or(veloce::providers::ProviderError::ResolverFailed),
                )
            })?;
            if !record.same_audio(&item) {
                return Err(io::Error::other("recording changed"));
            }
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
    let hint = source.fragmented_aac().then_some("m4a");
    let reader = Arc::new(Mutex::new(source));
    Ok(Prepared {
        reader: Box::new(SharedRange(reader.clone())),
        byte_len: Some(len),
        hint,
        completion: Completion::Http(reader, duration.map(|ms| ms as f64 / 1000.0)),
    })
}
