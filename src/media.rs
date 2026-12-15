//! Source adapters for the single persistent playback engine.
use crate::queue::MediaInput;
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use veloce::providers::external::{PipeAudio, PipeAudioReader, RecoveringAudio, YtDlpCliResolver};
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
            Self::External(_) => "external-pipe",
        }
    }
}

#[derive(Clone)]
pub enum Cancel {
    Token(Cancellation),
    Pipe(PipeAudioReader),
    Recovered(PipeAudioReader, Arc<AtomicBool>),
}

impl Cancel {
    pub fn cancel(&self) {
        match self {
            Self::Token(token) => token.cancel(),
            Self::Pipe(reader) | Self::Recovered(reader, _) => reader.cancel(),
        }
    }

    pub fn recovering(&self) -> bool {
        matches!(self, Self::Recovered(_, flag) if flag.load(Ordering::Acquire))
    }
}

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
    File(Arc<OnceLock<io::ErrorKind>>),
    Http(Arc<Mutex<ResumableReader>>),
    External(PipeAudio),
    Recovered(RecoveringAudio),
}

pub struct Finished {
    pub expected_duration: Option<f64>,
    pub metrics: serde_json::Value,
}

impl Completion {
    pub fn finish(&mut self, decoder_ok: bool) -> crate::Result<Finished> {
        // The decoder can wrap the originating I/O failure in a probe error.
        // Preserve a timed-out read even when the producer is still running.
        if !decoder_ok {
            let timed_out = match self {
                Self::Recovered(pipe) => pipe.reader().timed_out(),
                Self::External(pipe) => pipe.reader().timed_out(),
                _ => false,
            };
            if timed_out {
                return Err(veloce::providers::ProviderError::MediaPipeIdleTimeout.into());
            }
        }
        let (duration, metrics) = match self {
            Self::File(failure) => {
                if let Some(kind) = failure.get() {
                    return Err(io::Error::new(*kind, "local media read failed").into());
                }
                (None, serde_json::json!({}))
            }
            Self::Http(reader) => {
                let reader = reader.lock().unwrap();
                if let Some(kind) = reader.failure.get() {
                    return Err(io::Error::new(*kind, "resumable media read failed").into());
                }
                let m = reader.metrics();
                (
                    None,
                    serde_json::json!({
                        "requests": m.requests, "retries": m.retries,"received_bytes":m.received_bytes,
                        "verified_blocks": m.verified_blocks, "discarded_bytes": m.discarded_bytes,
                        "peak_block_bytes": m.peak_block_bytes,
                    }),
                )
            }
            Self::Recovered(pipe) => {
                if !decoder_ok && !pipe.reader().producer_eof() {
                    return Ok(Finished {
                        expected_duration: None,
                        metrics: serde_json::json!({}),
                    });
                }
                let (duration, peak) = pipe.finish()?;
                (
                    Some(duration),
                    serde_json::json!({"resolver_peak_commit": peak, "prefix_recovery": true}),
                )
            }
            Self::External(pipe) => {
                if !decoder_ok && !pipe.reader().producer_eof() {
                    return Ok(Finished {
                        expected_duration: None,
                        metrics: serde_json::json!({}),
                    });
                }
                let (duration, peak) = pipe.finish()?;
                (
                    Some(duration),
                    serde_json::json!({"resolver_peak_commit": peak}),
                )
            }
        };
        Ok(Finished {
            expected_duration: duration,
            metrics,
        })
    }
}

pub fn prepare_recovered(pipe: RecoveringAudio, attach: impl Fn(Cancel)) -> Prepared {
    let reader = pipe.reader();
    attach(Cancel::Recovered(reader.clone(), pipe.recovery_flag()));
    Prepared {
        reader: Box::new(reader),
        byte_len: None,
        hint: Some("m4a"),
        completion: Completion::Recovered(pipe),
    }
}

pub fn open(entry: &Entry, recover: bool, attach: impl Fn(Cancel)) -> crate::Result<Prepared> {
    if !matches!(entry, Entry::File(_)) && OFFLINE.load(Ordering::Acquire) {
        return Err("Offline Mode requires a local audio file".into());
    }
    let token = Cancellation::default();
    attach(Cancel::Token(token.clone()));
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
                completion: Completion::File(failure),
            })
        }
        Entry::Http(url) => {
            let source = ResumableReader::open(url, token)?;
            let byte_len = source.byte_len();
            let reader = Arc::new(Mutex::new(source));
            Ok(Prepared {
                reader: Box::new(SharedRange(reader.clone())),
                byte_len: Some(byte_len),
                hint: None,
                completion: Completion::Http(reader),
            })
        }
        #[cfg(feature = "lean-provider")]
        Entry::External(id) if native_enabled()? => native_open(id, token),
        Entry::External(id) if recover => {
            eprintln!("playback_provider=yt-dlp");
            let pipe = RecoveringAudio::open_for_engine(id)?;
            Ok(prepare_recovered(pipe, attach))
        }
        Entry::External(id) => {
            eprintln!("playback_provider=yt-dlp");
            let pipe = YtDlpCliResolver::from_env().stream_authorized_audio(id)?;
            let reader = pipe.reader();
            attach(Cancel::Pipe(reader.clone()));
            Ok(Prepared {
                reader: Box::new(reader),
                byte_len: None,
                hint: Some("m4a"),
                completion: Completion::External(pipe),
            })
        }
    }
}

#[cfg(feature = "lean-provider")]
pub(crate) fn native_enabled() -> crate::Result<bool> {
    match std::env::var("SONDLE_RESOLVER").as_deref() {
        Ok("innertube") => Ok(true),
        Err(std::env::VarError::NotPresent) | Ok("yt-dlp") => Ok(false),
        _ => Err("Expected SONDLE_RESOLVER=innertube or yt-dlp".into()),
    }
}

#[cfg(feature = "lean-provider")]
static POOL: Mutex<Option<veloce::providers::youtube::LeanProvider>> = Mutex::new(None);

#[cfg(all(feature = "lean-provider", studio_frontend))]
pub(crate) fn cached_captions(id: &str) -> Option<Arc<serde_json::Value>> {
    Some(POOL.try_lock().ok()?.as_ref()?.cached(id)?.captions.clone())
}

#[cfg(feature = "lean-provider")]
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
    let mut guard = POOL.lock().map_err(|_| "Native resolver unavailable")?;
    stop.check()?;
    if guard.is_none() {
        *guard = Some(LeanProvider::new()?);
    }
    let provider = guard.as_mut().ok_or("Native resolver unavailable")?;
    let (requests, bytes) = provider.metrics();
    let answer = provider.recording(id, stop);
    let (total, size) = provider.metrics();
    eprintln!(
        "resolver_result={}",
        serde_json::json!({"provider":"innertube","ms":start.elapsed().as_secs_f64()*1000.0,"requests":total-requests,"bytes":size-bytes,"cache_hit":total==requests && answer.is_ok(),"error":answer.as_ref().err().map(|e|e.to_string())})
    );
    Ok(answer?)
}

#[cfg(feature = "lean-provider")]
fn native_open(id: &str, stop: Cancellation) -> crate::Result<Prepared> {
    eprintln!("playback_provider=innertube");
    let record = recording(id, stop.clone())?;
    let ticket = record.ticket;
    ticket.ensure_fresh()?;
    let mut source =
        ResumableReader::open(&ticket.url, stop).map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied => veloce::providers::ProviderError::HttpForbidden,
            io::ErrorKind::WouldBlock => veloce::providers::ProviderError::RateLimited,
            io::ErrorKind::TimedOut => veloce::providers::ProviderError::TransientNetwork,
            _ => veloce::providers::ProviderError::InvalidResponse,
        })?;
    if let Some(expiry) = ticket.expires_at {
        let id = id.to_owned();
        let duration = record.song.duration_ms;
        source.renew_before_expiry(expiry, move |stop| {
            let item = recording(&id, stop.clone())
                .map_err(|_| io::Error::other("ticket renewal failed"))?;
            if item.song.duration_ms != duration || ticket.bitrate != item.ticket.bitrate {
                return Err(io::Error::other("recording changed"));
            }
            let renewed = reqwest::Url::parse(&item.ticket.url)
                .map_err(|_| io::Error::other("bad ticket"))?;
            Ok((
                renewed,
                item.ticket
                    .expires_at
                    .ok_or_else(|| io::Error::other("missing expiration"))?,
            ))
        });
    }
    let len = source.byte_len();
    let reader = Arc::new(Mutex::new(source));
    Ok(Prepared {
        reader: Box::new(SharedRange(reader.clone())),
        byte_len: Some(len),
        hint: Some("m4a"),
        completion: Completion::Http(reader),
    })
}
