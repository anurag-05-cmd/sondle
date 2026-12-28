//! Single-output interactive streaming queue. At most one audio resolver job.
use crate::media::{self, Cancel, Entry};
use crate::playlist::{Playlist, Repeat};
use crate::queue::MediaInput;
use rodio::{Decoder, Source};
#[path = "audio_engine/engine.rs"]
mod engine;
#[path = "audio_engine/output.rs"]
pub(crate) mod output;
#[path = "audio_engine/pcm.rs"]
pub(crate) mod pcm;
use engine::{Phase, play_track};
use output::Output;
use serde_json::{Value, json};
use std::io::{self, Read};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use veloce::diagnostics::{self, Fault};
use veloce::providers::ProviderError;
use veloce::startup::{self, Trace};

#[path = "seek_cache.rs"]
mod seek_cache;
use seek_cache::SharedInput;

#[cfg(studio_frontend)]
#[path = "audio_dsp.rs"]
pub mod dsp;

#[path = "indexed_audio.rs"]
mod indexed_audio;
#[path = "segment_index.rs"]
mod segment_index;
use indexed_audio::IndexedAudio;

#[cfg(studio_frontend)]
pub(crate) fn verify_download(
    path: &std::path::Path,
    expected: f64,
    webm: bool,
    cancel: &Cancel,
) -> crate::Result<f64> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut audio = IndexedAudio::container(Box::new(file), len, webm)?;
    let seconds = audio.scan_duration(cancel)?;
    crate::validate_duration(expected, seconds)?;
    Ok(seconds)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Action {
    #[default]
    Run,
    Skip,
    Quit,
}

#[derive(Default)]
struct State {
    action: Action,
    paused: bool,
    track: usize,
    cancel: Option<Cancel>,
    decoded_ms: u64,
    epoch: u64,
    anchor_ms: u64,
    preview: Option<u64>,
    carried: bool,
    awaiting_pull: bool,
    pending_seek: Option<u64>,
    indexed_ready: bool,
    seek_failed: bool,
    seek_trace: Trace,
    duration_ms: Option<u64>,
    phase: Phase,
}

#[derive(Default)]
struct Control {
    clock: Arc<pcm::Clock>,
    accelerated: bool,
    next_trace: Mutex<Trace>,
    state: Mutex<State>,
    changed: Condvar,
    structured: bool,
    gui: bool,
    volume: Mutex<Option<f32>>,
    #[cfg(studio_frontend)]
    audio: Mutex<dsp::Profile>,
    output: String,
    device_lost: Arc<std::sync::atomic::AtomicBool>,
}

impl Control {
    fn output(&self, headless: bool) -> crate::Result<Output> {
        Output::new(
            self.clock.clone(),
            headless,
            &self.output,
            self.device_lost.clone(),
        )
    }
    fn begin(&self, track: usize) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.action == Action::Quit {
            return false;
        }
        if state.carried && state.action == Action::Run {
            state.carried = false;
            return true;
        }
        self.clock.paused.store(false, Ordering::Release);
        *state = State {
            track,
            phase: Phase::Resolving,
            epoch: self.clock.invalidate(),
            ..State::default()
        };
        true
    }

    fn operation(&self) -> startup::Scope {
        let op = std::mem::take(&mut *self.next_trace.lock().unwrap()).or_start("automatic");
        let scope = op.enter();
        startup::mark("worker");
        startup::measure("recording", op.id());
        scope
    }
    fn attach_cancel(&self, cancel: Cancel) {
        let mut state = self.state.lock().unwrap();
        if state.action != Action::Run {
            cancel.cancel();
        }
        state.cancel = Some(cancel);
    }

    fn emit(&self, legacy: String, mut event: Value) {
        if self.gui {
            return;
        }
        if self.structured {
            event["version"] = json!(1);
            println!("{event}");
        } else {
            println!("{legacy}");
        }
    }

    fn invalid(&self) {
        self.emit(
            "session_command=invalid".into(),
            json!({"event":"command_rejected","reason":"invalid_command"}),
        );
    }

    fn command(&self, command: &str, id: Option<u64>) {
        let mut state = self.state.lock().unwrap();
        match command {
            "quit" | "skip" => {
                let trace = Trace::current().or_start("command");
                trace.mark(if command == "quit" {
                    "user_stop"
                } else {
                    "user_selection"
                });
                trace.mark("cancel_start");
                *self.next_trace.lock().unwrap() = trace;
                if command == "quit" {
                    state.action = Action::Quit;
                } else if state.track != 0 && state.action == Action::Run {
                    state.action = Action::Skip;
                }
                state.paused = false;
                self.clock.invalidate();
                if let Some(cancel) = &state.cancel {
                    cancel.cancel();
                }
            }
            "pause" | "resume" if state.track != 0 && state.action == Action::Run => {
                Trace::current()
                    .or_start("control")
                    .mark(if command == "pause" {
                        "pause"
                    } else {
                        "resume"
                    });
                state.paused = command == "pause";
                if !state.paused && state.phase == Phase::Paused {
                    state.phase = Phase::Seeking;
                }
                self.clock.paused.store(
                    state.paused || state.pending_seek.is_some() || state.phase == Phase::Seeking,
                    Ordering::Release,
                );
            }
            "pause" | "resume" | "status" => {}
            _ => {
                self.invalid();
                return;
            }
        }
        self.emit(
            format!("session_command={command} track={} paused={} action={:?}", state.track, state.paused, state.action),
            json!({"event":"command_ack","id":id,"command":command,"track":state.track,
                "paused":state.paused,"phase":if state.track == 0 {"idle"} else {state.phase.label()},
                "action":format!("{:?}",state.action).to_lowercase(),"decoded_ms":state.decoded_ms}),
        );
        self.changed.notify_all();
    }

    // No epoch was committed. Leave pause to the user's pause latch.
    // Phase::Paused means a *new* seek awaits its first submission. Using
    // it here would keep the consumer stopped on Resume, even with a full
    // ring that the producer cannot write to until the consumer advances.
    fn preserve_seek_epoch(&self, state: &mut State) {
        state.seek_failed = true;
        if let Some(token) = &state.cancel {
            token.end_seek();
        }
        state.phase = Phase::Playing;
        self.clock.paused.store(state.paused, Ordering::Release);
    }

    fn seek(&self, ms: u64) {
        let mut state = self.state.lock().unwrap();
        if self.gui && state.track != 0 && state.action == Action::Run {
            if state.indexed_ready
                && let Some(token) = &state.cancel
            {
                token.interrupt_range();
            }
            self.clock.paused.store(true, Ordering::Release);
            state.phase = Phase::Seeking;
            state.seek_failed = false;
            state.seek_trace = Trace::current().or_start("seek_command");
            state.seek_trace.value("seek_requested_ms", ms);
            state.preview = None;
            state.pending_seek = Some(state.duration_ms.map_or(ms, |d| ms.min(d)));
            self.changed.notify_all();
        }
    }

    fn action(&self) -> Action {
        self.state.lock().unwrap().action
    }

    fn wait_running(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        while state.paused && state.action == Action::Run && state.pending_seek.is_none() {
            state = self.changed.wait(state).unwrap();
        }
        state.action == Action::Run
    }

    // A paced headless block consumes wall time only while not paused.
    fn wait_playback(&self, deadline: &mut Instant) -> bool {
        let mut state = self.state.lock().unwrap();
        while state.action == Action::Run {
            if state.pending_seek.is_some() {
                return true;
            }
            let now = Instant::now();
            if state.paused {
                state = self.changed.wait(state).unwrap();
                *deadline += now.elapsed();
            } else if now >= *deadline {
                return true;
            } else {
                state = self.changed.wait_timeout(state, *deadline - now).unwrap().0;
            }
        }
        false
    }

    fn end(&self) -> Action {
        let mut state = self.state.lock().unwrap();
        state.cancel = None;
        self.clock.running.store(false, Ordering::Release);
        if let Some(us) = self.clock.position(state.epoch) {
            state.anchor_ms = us / 1000;
        }
        startup::measure("last_consumed_ms", state.anchor_ms);
        startup::measure("last_decoded_ms", state.decoded_ms);
        state.track = 0;
        // Preserve the last confirmed position and duration for failures.
        // begin() resets both when switching to a different recording.
        state.phase = Phase::Ended;
        if state.action != Action::Run {
            self.next_trace.lock().unwrap().mark("cancel_done");
        }
        state.paused = false;
        state.action
    }
}

fn read_commands(control: Arc<Control>) {
    // Bounded line parser: a malformed/long command cannot allocate unbounded RAM.
    let mut input = io::stdin().lock();
    let mut line = [0; 512];
    let mut used = 0;
    let mut overflow = false;
    let mut byte = [0];
    while matches!(input.read(&mut byte), Ok(1)) {
        if byte[0] == b'\n' {
            if !overflow {
                if let Ok(command) = std::str::from_utf8(&line[..used]) {
                    if control.structured {
                        match serde_json::from_str::<Value>(command) {
                            Ok(value) => match (value["cmd"].as_str(), value["id"].as_u64()) {
                                (Some(cmd), Some(id)) => control.command(cmd, Some(id)),
                                _ => control.invalid(),
                            },
                            Err(_) => control.invalid(),
                        }
                    } else {
                        control.command(command.trim(), None);
                    }
                    if control.action() == Action::Quit {
                        break;
                    }
                } else {
                    control.invalid();
                }
            } else {
                control.invalid();
            }
            used = 0;
            overflow = false;
        } else if used < line.len() {
            line[used] = byte[0];
            used += 1;
        } else {
            overflow = true;
        }
    }
    // EOF leaves the queue running; a process without stdin is still usable.
}

#[derive(Debug)]
enum PlaybackFault {
    PrematureEnd,
    Seek,
    Decode(Box<dyn std::error::Error>),
}
impl std::fmt::Display for PlaybackFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PrematureEnd => "Audio ended early. Press Play to retry.",
            Self::Seek => "Could not seek. Press Play to resume.",
            Self::Decode(_) => "Audio decoding failed. Press Play to retry.",
        })
    }
}
impl std::error::Error for PlaybackFault {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Decode(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

struct Decoded {
    seconds: f64,
    samples: u64,
    fingerprint: u64,
    declared_duration: Option<f64>,
}

enum PlaybackDecoder {
    Native(Box<Decoder<SharedInput>>),
    Indexed(Box<IndexedAudio>),
}

impl PlaybackDecoder {
    fn sample_rate(&self) -> u32 {
        match self {
            Self::Native(s) => s.sample_rate(),
            Self::Indexed(s) => s.rate(),
        }
    }

    fn channels(&self) -> u16 {
        match self {
            Self::Native(s) => s.channels(),
            Self::Indexed(s) => s.channels(),
        }
    }

    fn total_duration(&self) -> Option<Duration> {
        match self {
            Self::Native(s) => s.total_duration(),
            Self::Indexed(s) => s.duration(),
        }
    }

    fn seek(&mut self, ms: u64) -> crate::Result<u64> {
        match self {
            Self::Native(s) => {
                s.try_seek(Duration::from_millis(ms))?;
                startup::mark("seek_bytes_available");
                Ok(ms)
            }
            Self::Indexed(s) => s.seek(ms),
        }
    }

    fn take_failure(&mut self) -> Option<PlaybackFault> {
        match self {
            Self::Native(_) => None,
            Self::Indexed(s) => s.take_failure(),
        }
    }
}

impl Iterator for PlaybackDecoder {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Native(s) => s.next(),
            Self::Indexed(s) => s.next(),
        }
    }
}

impl PlaybackDecoder {
    fn open(
        reader: Box<dyn MediaInput>,
        byte_len: Option<u64>,
        hint: Option<&str>,
        completion: &media::Completion,
    ) -> crate::Result<Self> {
        if let (Some(len), Some(kind @ ("webm" | "m4a"))) = (byte_len, hint) {
            let range = match completion {
                media::Completion::Http(r, _) => r.lock().unwrap().index_range,
                _ => None,
            };
            return Ok(Self::Indexed(Box::new(IndexedAudio::with_index(
                reader,
                len,
                kind == "webm",
                range,
            )?)));
        }
        let mut builder = Decoder::builder().with_data(SharedInput::new(reader));
        if let Some(len) = byte_len {
            builder = builder.with_byte_len(len).with_seekable(true);
        }
        if let Some(kind) = hint {
            builder = builder.with_hint(kind)
        }
        Ok(Self::Native(Box::new(builder.build()?)))
    }
}
fn run_track(
    control: &Control,
    entry: &Entry,
    device: &mut Output,
) -> crate::Result<Option<(Decoded, media::Finished)>> {
    run_track_with(control, entry, device, None)
}

fn run_track_with(
    control: &Control,
    entry: &Entry,
    device: &mut Output,
    mut lookahead: Option<(&Mutex<LiveQueue>, &mut Lookahead)>,
) -> crate::Result<Option<(Decoded, media::Finished)>> {
    let started = Instant::now();
    let job = lookahead
        .as_mut()
        .and_then(|(_, next)| std::mem::take(*next).native);
    #[cfg(studio_frontend)]
    let job =
        job.filter(|_| !matches!(entry, Entry::External(_)) || !media::available_offline(entry));
    let mut prepared = match job
        .map(|job| job.take(entry, control))
        .transpose()?
        .flatten()
    {
        Some(prepared) => prepared,
        None => media::open(entry, |cancel| control.attach_cancel(cancel))?.into(),
    };
    loop {
        startup::mark("source_ready");
        let Seed {
            alternative,
            input,
            byte_len,
            hint,
            mut completion,
        } = prepared;
        let foreground = control.state.lock().unwrap().cancel.clone();
        let may_prefetch = predictable(entry)
            && (!matches!(entry, Entry::Http(_)) || hint.is_some())
            && match &completion {
                media::Completion::File(..) => true,
                media::Completion::Http(reader, _) => reader.lock().unwrap().promotable(),
            };
        if control.gui {
            veloce::startup::stderr_line(format_args!(
                "audio_source_open_ms={}",
                started.elapsed().as_millis()
            ));
        }
        let mut first_submission = None;
        let decoded = play_track(
            control,
            input,
            byte_len,
            hint,
            &completion,
            device,
            |position, duration| {
                if (control.gui || control.structured) && first_submission.is_none() {
                    veloce::startup::stderr_line(format_args!(
                        "audio_track_first_pcm_ms={}",
                        started.elapsed().as_millis()
                    ));
                }
                let elapsed = first_submission.get_or_insert_with(Instant::now).elapsed();
                if let Some((queue, next)) = lookahead.as_mut() {
                    next.update(
                        queue,
                        entry,
                        position,
                        duration,
                        elapsed,
                        may_prefetch && !foreground.as_ref().is_some_and(Cancel::constrained),
                    );
                }
            },
        );
        if control.action() != Action::Run {
            return Ok(None);
        }
        startup::measure(
            "playback_position_ms",
            control.state.lock().unwrap().decoded_ms,
        );
        let finished = completion.finish();
        if finished.is_err() {
            startup::mark("transport_failure");
            control.state.lock().unwrap().phase = Phase::Recoverable;
        }
        // Only try the same recording's already selected alternate before any PCM.
        // A denied ticket, cancellation, or seek never initiates another request.
        if decoded.is_err()
            && first_submission.is_none()
            && finished.is_ok()
            && {
                let state = control.state.lock().unwrap();
                !state.seek_failed && state.phase != Phase::Seeking && state.pending_seek.is_none()
            }
            && let (Some(other), Some(cancel)) = (alternative, foreground)
        {
            cancel.check()?;
            startup::mark("decoder_fallback");
            prepared = media::open_recording(*other, cancel)?.into();
            continue;
        }
        let finished = finished?;
        let Some(decoded) = decoded? else {
            return Ok(None);
        };
        if matches!(completion, media::Completion::Http(..))
            && matches!(hint, Some("m4a" | "webm"))
            && finished.expected_duration.is_none()
            && decoded.declared_duration.is_none()
            && finished.metrics["at_end"] != true
        {
            return Err(PlaybackFault::PrematureEnd.into());
        }
        if let Some(duration) = finished.expected_duration.or(decoded.declared_duration)
            && crate::validate_duration(duration, decoded.seconds).is_err()
        {
            startup::measure("expected_ms", (duration * 1000.) as u64);
            startup::measure("observed_ms", (decoded.seconds * 1000.) as u64);
            diagnostics::trigger(Fault::Duration);
            return Err(PlaybackFault::PrematureEnd.into());
        }
        // Validate the old recording before making its successor eligible.
        if let Some((queue, next)) = lookahead.as_mut() {
            engine::finish_queue(control, device, queue, next)?;
        }
        startup::mark("natural_end");
        return Ok(Some((decoded, finished)));
    }
}

pub fn run(ids: &[String], headless: bool) -> crate::Result<()> {
    let entries: Vec<_> = ids.iter().cloned().map(Entry::External).collect();
    run_entries(&entries, headless, false)
}

pub fn run_entries(entries: &[Entry], headless: bool, structured: bool) -> crate::Result<()> {
    run_mode(entries, headless, structured, false)
}

pub fn run_fixture(entries: &[Entry]) -> crate::Result<()> {
    if !entries.iter().all(|entry| match entry {
        Entry::File(_) => true,
        Entry::Http(url) => reqwest::Url::parse(url)
            .is_ok_and(|u| u.scheme() == "http" && u.host_str() == Some("127.0.0.1")),
        Entry::External(_) => false,
    }) {
        return Err("Only local fixtures can run accelerated".into());
    }
    run_mode(entries, true, true, true)
}

fn run_mode(
    entries: &[Entry],
    headless: bool,
    structured: bool,
    accelerated: bool,
) -> crate::Result<()> {
    let trace = Trace::start("command");
    let control = Arc::new(Control {
        structured,
        accelerated,
        next_trace: Mutex::new(trace),
        ..Control::default()
    });
    let device = &mut control.output(headless)?;
    let input_control = control.clone();
    std::thread::spawn(move || read_commands(input_control));
    let mut completed = 0;
    let mut skipped = 0;
    let mode = if headless { "headless" } else { "device" };
    control.emit(
        format!("session_ready tracks={} mode={mode}", entries.len()),
        json!({"event":"ready","tracks":entries.len(),"mode":mode}),
    );
    for (index, entry) in entries.iter().enumerate() {
        let track = index + 1;
        if !control.begin(track) {
            break;
        }
        let _operation = control.operation();
        let started = Instant::now();
        control.emit(
            format!("session_track_open={track}"),
            json!({"event":"track_open","track":track,"source":entry.kind()}),
        );
        // The entire source adapter, decoder and sink are dropped before
        // acknowledging completion or opening another track.
        let result = run_track(&control, entry, device);
        startup::mark("track_end");
        let action = control.end();
        match action {
            Action::Quit => {
                control.emit(
                    format!("session_track_cancelled={track}"),
                    json!({"event":"track_cancelled","track":track}),
                );
                break;
            }
            Action::Skip => {
                skipped += 1;
                control.emit(
                    format!("session_track_skipped={track}"),
                    json!({"event":"track_skipped","track":track}),
                );
            }
            Action::Run => {
                let (decoded, finished) = match result {
                    Ok(Some(result)) => result,
                    Ok(None) => return Err("session ended without PCM".into()),
                    Err(error) => {
                        let kind = error
                            .downcast_ref::<io::Error>()
                            .map(|error| format!("{:?}", error.kind()));
                        let provider = error
                            .downcast_ref::<ProviderError>()
                            .map(ToString::to_string);
                        let reason = match error.downcast_ref::<PlaybackFault>() {
                            Some(PlaybackFault::PrematureEnd) => "premature_end",
                            Some(PlaybackFault::Decode(_)) => "decoder_error",
                            Some(PlaybackFault::Seek) => "seek_error",
                            None if provider.is_some() => "provider_error",
                            None if kind.is_some() => "transport_error",
                            None => "playback_failed",
                        };
                        startup::mark(reason);
                        diagnostics::trigger(Fault::Stopped);
                        control.emit(format!("session_track_error={track}"), json!({"event":"track_error","track":track,"source":entry.kind(),"io_kind":kind,"provider_error":provider,"reason":reason}));
                        return if structured {
                            Err("engine track failed".into())
                        } else {
                            Err(error)
                        };
                    }
                };
                completed += 1;
                let wall_ms = started.elapsed().as_millis();
                let verified = finished
                    .expected_duration
                    .or(decoded.declared_duration)
                    .is_some();
                control.emit(
                    format!("session_track_complete={track} decoded_seconds={:.3} wall_ms={wall_ms}",decoded.seconds),
                    json!({"event":"track_complete","track":track,"decoded_seconds":decoded.seconds,
                        "samples":decoded.samples,"pcm_fingerprint":format!("{:016x}",decoded.fingerprint),
                        "duration_verified":verified,"wall_ms":wall_ms,"transport":finished.metrics}),
                );
            }
        }
        if structured {
            control.emit(
                String::new(),
                json!({"event":"resources","track":track,"player":crate::windows::snapshot()?}),
            );
        }
    }
    let quit = control.action() == Action::Quit;
    control.emit(
        format!("session_finished completed={completed} skipped={skipped} quit={quit}"),
        json!({"event":"finished","completed":completed,"skipped":skipped,"quit":quit}),
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackCommand {
    Pause,
    Resume,
    Next,
    Previous,
    Stop,
    Seek(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackPhase {
    Opening,
    Seeking,
    Playing,
    Paused,
    Recovering,
    Stopping,
    Finished,
    Failed(String),
}

#[derive(Clone)]
pub struct PlaybackSnapshot {
    pub list: Arc<Playlist>,
    pub decoded_ms: u64,
    #[cfg(studio_frontend)]
    pub played_ms: u64,
    pub duration_ms: Option<u64>,
    pub phase: PlaybackPhase,
    pub skipped: u64,
    #[cfg(studio_frontend)]
    pub seek_pending: bool,
    #[cfg(studio_frontend)]
    pub seek_failed: bool,
}

struct Boundary {
    trace: Trace,
    old: u64,
    next: u64,
    cancel: Cancel,
}
struct LiveQueue {
    boundary: Option<Boundary>,
    list: Arc<Playlist>,
    deferred_seek: Option<(Entry, u64)>,
    accepting: bool,
    skip_failed: bool,
    skipped: u64,
}

impl LiveQueue {
    // Queue -> state, as for explicit selections. A mutation either
    // precedes the consumer's CAS or applies to the newly audible item.
    fn settle(&mut self, control: &Control, edit: bool) {
        let Some(b) = &self.boundary else { return };
        if edit && control.clock.revoke(b.old) {
            self.boundary = None;
            control.changed.notify_all();
            return;
        }
        if control.clock.epoch.load(Ordering::Acquire) != b.next {
            return;
        }
        let b = self.boundary.take().unwrap();
        let mut s = control.state.lock().unwrap();
        if s.action != Action::Run {
            return;
        }
        let _scope = b.trace.enter();
        startup::measure("last_consumed_ms", s.decoded_ms);
        startup::measure("boundary_epoch", b.next);
        startup::mark("queue_natural");
        Arc::make_mut(&mut self.list).advance(true);
        *s = State {
            track: 1,
            epoch: b.next,
            cancel: Some(b.cancel),
            phase: Phase::Playing,
            carried: true,
            paused: s.paused,
            ..Default::default()
        };
    }
}

pub struct GuiPlayback {
    control: Arc<Control>,
    outcome: Arc<Mutex<Option<PlaybackPhase>>>,
    queue: Arc<Mutex<LiveQueue>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl GuiPlayback {
    #[cfg(all(feature = "legacy-gui", not(studio_frontend)))]
    pub fn start(list: Playlist, volume: f32, headless: bool) -> Self {
        Self::start_at(list, volume, headless, 0)
    }

    pub fn start_at(list: Playlist, volume: f32, headless: bool, position_ms: u64) -> Self {
        Self::start_configured(
            list,
            volume,
            headless,
            position_ms,
            #[cfg(studio_frontend)]
            dsp::Profile::default(),
            #[cfg(studio_frontend)]
            false,
            #[cfg(studio_frontend)]
            String::new(),
        )
    }
    pub fn start_configured(
        mut list: Playlist,
        volume: f32,
        headless: bool,
        position_ms: u64,
        #[cfg(studio_frontend)] profile: dsp::Profile,
        #[cfg(studio_frontend)] skip_failed: bool,
        #[cfg(studio_frontend)] output: String,
    ) -> Self {
        if list.current.is_none() {
            list.advance(false);
        }
        let initial = list
            .current
            .as_ref()
            .map(|item| (item.entry.clone(), position_ms));
        let queue = Arc::new(Mutex::new(LiveQueue {
            boundary: None,
            deferred_seek: None,
            list: Arc::new(list),
            accepting: true,
            skip_failed: false,
            skipped: 0,
        }));
        #[cfg(studio_frontend)]
        {
            queue.lock().unwrap().skip_failed = skip_failed;
        }
        let control = Arc::new(Control {
            gui: true,
            next_trace: Mutex::new(Trace::current().or_start("dispatch")),
            volume: Mutex::new(Some(volume.clamp(0.0, 1.0))),
            #[cfg(studio_frontend)]
            audio: Mutex::new(profile.bounded()),
            #[cfg(studio_frontend)]
            output,
            ..Control::default()
        });
        let outcome = Arc::new(Mutex::new(None));
        let c = control.clone();
        let o = outcome.clone();
        let q = queue.clone();
        let worker = std::thread::spawn(move || {
            c.next_trace.lock().unwrap().mark("worker_start");
            let result = run_gui_queue(&c, &q, headless, initial);
            q.lock().unwrap().accepting = false;
            let phase = match result {
                Ok(()) => PlaybackPhase::Finished,
                Err(error) => {
                    let reason = if let Some(provider) =
                        error.downcast_ref::<veloce::providers::ProviderError>()
                    {
                        format!("{provider:?}")
                    } else if let Some(fault) = error.downcast_ref::<PlaybackFault>() {
                        fault.to_string()
                    } else if let Some(io) = error.downcast_ref::<io::Error>() {
                        format!("Media I/O: {:?}", io.kind())
                    } else if error.is::<cpal::DefaultStreamConfigError>() {
                        "Cannot open the audio output device".to_owned()
                    } else {
                        "Could not decode the audio stream".to_owned()
                    };
                    if startup::tracing() {
                        veloce::startup::stderr_line(format_args!("playback_failure={reason}"));
                    }
                    PlaybackPhase::Failed(reason)
                }
            };
            if matches!(phase, PlaybackPhase::Failed(_)) {
                c.state.lock().unwrap().phase = Phase::Terminal;
                diagnostics::trigger(Fault::Stopped);
            }
            *o.lock().unwrap() = Some(phase);
        });
        Self {
            control,
            outcome,
            queue,
            worker: Some(worker),
        }
    }

    /// Queue -> control lock order is shared by UI and worker. Switches mutate
    /// current and cancel the old decoder atomically relative to track completion.
    pub fn edit(
        &self,
        switch: bool,
        change: impl FnOnce(&mut Playlist) -> bool,
    ) -> Option<Playlist> {
        let mut queue = self.queue.lock().unwrap();
        if !queue.accepting || self.control.action() == Action::Quit {
            return None;
        }
        queue.settle(&self.control, true);
        if change(Arc::make_mut(&mut queue.list))
            && switch
            && self.control.state.lock().unwrap().track != 0
        {
            self.control.command("skip", None);
        }
        Some((*queue.list).clone())
    }

    pub fn command(&self, command: PlaybackCommand) {
        match command {
            PlaybackCommand::Next => {
                self.edit(true, |list| {
                    list.advance(false);
                    true
                });
            }
            PlaybackCommand::Previous => {
                self.edit(true, Playlist::previous);
            }
            PlaybackCommand::Pause => self.control.command("pause", None),
            PlaybackCommand::Resume => self.control.command("resume", None),
            PlaybackCommand::Stop => self.control.command("quit", None),
            PlaybackCommand::Seek(ms) => {
                // A selection can replace the queue entry before the playback
                // thread starts it. Never apply a pending seek to another ID.
                let mut queue = self.queue.lock().unwrap();
                queue.settle(&self.control, true);
                let s = self.control.state.lock().unwrap();
                let changing = s.action == Action::Skip || s.track == 0;
                drop(s);
                if changing {
                    queue.deferred_seek =
                        queue.list.current.as_ref().map(|i| (i.entry.clone(), ms));
                } else {
                    self.control.seek(ms);
                }
            }
        }
    }

    #[cfg(studio_frontend)]
    pub fn set_audio(&self, profile: dsp::Profile) {
        let profile = profile.bounded();
        *self.control.audio.lock().unwrap() = profile;
    }
    #[cfg(studio_frontend)]
    pub fn lost_device(&self) -> bool {
        self.control
            .device_lost
            .load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn set_volume(&self, value: f32) {
        let value = value.clamp(0.0, 1.0);
        *self.control.volume.lock().unwrap() = Some(value);
    }

    #[cfg(studio_frontend)]
    pub fn set_skip_failed(&self, enabled: bool) {
        self.queue.lock().unwrap().skip_failed = enabled;
    }
    pub fn preview(&self, target: u64) {
        let mut s = self.control.state.lock().unwrap();
        if s.action == Action::Run
            && s.track != 0
            && s.pending_seek.is_none()
            && s.phase == Phase::Playing
        {
            s.preview = Some(target);
        }
    }
    pub fn snapshot(&self) -> PlaybackSnapshot {
        let mut queue = self.queue.lock().unwrap();
        queue.settle(&self.control, false);
        let state = self.control.state.lock().unwrap();
        let phase = self.outcome.lock().unwrap().clone().unwrap_or_else(|| {
            if state.action == Action::Quit {
                PlaybackPhase::Stopping
            } else if state.action == Action::Skip {
                PlaybackPhase::Opening
            } else if state.paused {
                PlaybackPhase::Paused
            } else if matches!(state.phase, Phase::Buffering | Phase::Recoverable)
                || state.cancel.as_ref().is_some_and(Cancel::recovering)
            {
                PlaybackPhase::Recovering
            } else if state.phase == Phase::Seeking {
                PlaybackPhase::Seeking
            } else if matches!(state.phase, Phase::Playing | Phase::Paused) {
                PlaybackPhase::Playing
            } else {
                PlaybackPhase::Opening
            }
        });
        PlaybackSnapshot {
            list: queue.list.clone(),
            decoded_ms: state.decoded_ms,
            #[cfg(studio_frontend)]
            played_ms: self
                .control
                .clock
                .position(state.epoch)
                .map_or(state.anchor_ms, |us| us / 1000),
            duration_ms: state.duration_ms,
            phase,
            skipped: queue.skipped,
            #[cfg(studio_frontend)]
            seek_pending: queue.deferred_seek.is_some()
                || state.pending_seek.is_some()
                || state.phase == Phase::Seeking
                || (state.awaiting_pull
                    && !state.paused
                    && self.control.clock.position(state.epoch).is_none()),
            #[cfg(studio_frontend)]
            seek_failed: state.seek_failed,
        }
    }
}

impl Drop for GuiPlayback {
    fn drop(&mut self) {
        self.command(PlaybackCommand::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

// One owned job for either device startup or the next native recording.
// Queue identity is checked again on take. Never join under the queue lock.
#[derive(Default)]
struct Lookahead {
    native: Option<Preparation>,
    attempted: Option<Entry>,
    checked: Option<Instant>,
}

enum Input {
    Raw(Box<dyn MediaInput>),
    Ready(PlaybackDecoder, Option<Box<engine::Lead>>),
}
struct Seed {
    input: Input,
    byte_len: Option<u64>,
    hint: Option<&'static str>,
    completion: media::Completion,
    alternative: Option<Box<veloce::providers::youtube::Recording>>,
}
impl From<media::Prepared> for Seed {
    fn from(p: media::Prepared) -> Self {
        Self {
            input: Input::Raw(p.reader),
            byte_len: p.byte_len,
            hint: p.hint,
            completion: p.completion,
            alternative: p.alternative,
        }
    }
}
impl Seed {
    fn fresh(&self, entry: &Entry) -> bool {
        match &self.completion {
            media::Completion::File(..) => matches!(entry, Entry::File(_)),
            media::Completion::Http(r, _) => {
                let r = r.lock().unwrap();
                if matches!(entry, Entry::External(_)) {
                    r.signed_range_fresh()
                } else {
                    r.promotable()
                }
            }
        }
    }
    // The active engine alone opens the decoder. Probing a speculative
    // prefix cannot wait for a second range or seize a foreground permit.
    fn prime(mut self) -> Self {
        use std::io::Seek;
        if !matches!(self.input, Input::Raw(_)) {
            return self;
        }
        if let media::Completion::Http(r, _) = &self.completion {
            if self.hint.is_none() {
                return self;
            }
            r.lock().unwrap().prefix_only(true);
        }
        let Input::Raw(reader) = self.input else {
            unreachable!()
        };
        let mut shared = SharedInput::new(reader);
        let result = PlaybackDecoder::open(
            Box::new(shared.clone()),
            self.byte_len,
            self.hint,
            &self.completion,
        );
        if let media::Completion::Http(r, _) = &self.completion {
            r.lock().unwrap().prefix_only(false);
        }
        self.input = match result {
            Ok(decoder) => {
                startup::mark("l3_ready");
                Input::Ready(decoder, None)
            }
            Err(_) => {
                startup::mark("l3_deferred");
                let _ = shared.rewind();
                Input::Raw(Box::new(shared))
            }
        };
        self
    }
}

type OpenResult = Result<media::Prepared, ProviderError>;
struct Preparation {
    entry: Entry,
    stop: Cancel,
    started: Instant,
    speculative: bool,
    handle: Option<tokio::task::JoinHandle<OpenResult>>,
    seed: Option<Result<Seed, ProviderError>>,
}
impl Drop for Preparation {
    fn drop(&mut self) {
        if self.seed.is_some() {
            self.stop.cancel();
            startup::mark("seed_discarded");
        }
        if let Some(handle) = self.handle.take() {
            self.stop.cancel();
            // Abort queued work. A running blocking closure holds its own
            // permit until its cancellable provider call actually returns.
            handle.abort();
            startup::mark("prepare_cancel");
        }
    }
}
impl Preparation {
    fn launch(entry: &Entry, foreground: Option<Trace>) -> Option<Self> {
        if foreground.is_some() && !matches!(entry, Entry::External(_)) {
            return None;
        }
        #[cfg(studio_frontend)]
        if matches!(entry, Entry::External(_)) && media::available_offline(entry) {
            return None;
        }
        if media::local_only() && !matches!(entry, Entry::File(_)) {
            return None;
        }
        static SPEC: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        static ACTIVE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let permit = if foreground.is_none() { &SPEC } else { &ACTIVE }
            .try_acquire()
            .ok()?;
        let stop = Cancel::default();
        stop.set_background(foreground.is_none());
        let worker = stop.clone();
        let pending = entry.clone();
        let started = Instant::now();
        let handle = veloce::transport::runtime().ok()?.spawn_blocking(move || {
            let _permit = permit;
            let _scope = foreground
                .unwrap_or_else(|| Trace::start("prefetch"))
                .enter();
            startup::mark("prepare_start");
            let result = media::open_with(&pending, worker).map_err(|e| {
                e.downcast_ref::<ProviderError>()
                    .copied()
                    .unwrap_or(ProviderError::ResolverFailed)
            });
            if let Ok(prepared) = &result
                && let media::Completion::Http(r, _) = &prepared.completion
            {
                startup::measure("l2_prefix", r.lock().unwrap().metrics().received_bytes)
            }
            startup::mark(if result.is_ok() {
                "prepare_done"
            } else {
                "prepare_failed"
            });
            result
        });
        Some(Self {
            entry: entry.clone(),
            stop,
            started,
            speculative: foreground.is_none(),
            seed: None,
            handle: Some(handle),
        })
    }

    fn collect(&mut self) -> crate::Result<()> {
        if let Some(handle) = self.handle.take() {
            let result = veloce::transport::runtime()?
                .block_on(handle)
                .map_err(|_| ProviderError::ResolverFailed)?;
            self.seed = Some(result.map(Seed::from));
        }
        Ok(())
    }
    fn preheat(&mut self) {
        if self.handle.as_ref().is_some_and(|h| h.is_finished()) && self.collect().is_ok() {
            self.seed = self.seed.take().map(|s| {
                s.map(|seed| {
                    if seed.fresh(&self.entry) {
                        seed.prime()
                    } else {
                        seed
                    }
                })
            })
        }
    }
    fn take(mut self, entry: &Entry, control: &Control) -> crate::Result<Option<Seed>> {
        let offline = || media::local_only() && !matches!(entry, Entry::File(_));
        if &self.entry != entry || offline() {
            startup::mark("discarded");
            return Ok(None);
        }
        // Transfer cancellation before waiting. A second skip interrupts the
        // original network call, and dropping this wrapper leaves its reader live.
        self.stop.set_background(false);
        control.attach_cancel(self.stop.clone());
        let ready = self.handle.as_ref().is_none_or(|h| h.is_finished());
        while self.handle.as_ref().is_some_and(|h| !h.is_finished()) {
            self.stop.check()?;
            std::thread::sleep(Duration::from_millis(2));
        }
        self.collect()?;
        let result = self.seed.take().ok_or(ProviderError::ResolverFailed)?;
        self.stop.check()?;
        if offline() {
            return Err("Offline Mode".into());
        }
        // A speculative fetch is not a playback attempt. Do one normal
        // foreground open after temporary failures, never after a denial.
        let prepared = match result {
            Err(
                ProviderError::TransientNetwork
                | ProviderError::Network
                | ProviderError::Upstream(408 | 500 | 502 | 503 | 504)
                | ProviderError::ExpiredTicket,
            ) if self.speculative => {
                startup::mark("prefetch_unavailable");
                return Ok(None);
            }
            other => other?,
        };
        if self.speculative {
            if let media::Completion::Http(r, _) = &prepared.completion
                && let Some(denial) = r.lock().unwrap().denial()
            {
                return Err(denial.into());
            }
            if !matches!(prepared.input, Input::Ready(_, Some(_)))
                && (self.started.elapsed() >= Duration::from_secs(900) || !prepared.fresh(entry))
            {
                startup::mark("stale_prefix");
                return Ok(None);
            }
            startup::mark(if ready { "prefix_hit" } else { "promoted" });
        }
        Ok(Some(prepared))
    }
}
// Direct third-party media is user initiated. Only loopback fixtures,
// explicit local files and native catalogue entries support prediction.
fn predictable(entry: &Entry) -> bool {
    match entry {
        Entry::Http(url) => url.starts_with("http://127.0.0.1:"),
        _ => true,
    }
}
impl Lookahead {
    fn update(
        &mut self,
        queue: &Mutex<LiveQueue>,
        current: &Entry,
        position: u64,
        duration: Option<u64>,
        elapsed: Duration,
        eligible: bool,
    ) {
        if self
            .checked
            .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        self.checked = Some(Instant::now());
        if !eligible || (media::local_only() && !matches!(current, Entry::File(_))) {
            self.native = None;
            return;
        }
        let (candidate, duration) = {
            let q = queue.lock().unwrap();
            let current_item = q.list.current.as_ref().filter(|i| &i.entry == current);
            let candidate =
                if !q.accepting || q.list.repeat == Repeat::One || current_item.is_none() {
                    None
                } else {
                    q.list
                        .upcoming
                        .front()
                        .map(|i| &i.entry)
                        .filter(|e| predictable(e) && *e != current)
                        .cloned()
                };
            (
                candidate,
                duration.or_else(|| current_item.and_then(|i| i.duration_ms)),
            )
        };
        if self.attempted != candidate {
            if self.native.is_some() {
                startup::mark("speculation_discarded");
            }
            self.native = None;
            self.attempted = None;
        }
        let remaining = duration
            .map(|ms| ms.saturating_sub(position))
            .unwrap_or(u64::MAX);
        if let Some(job) = &mut self.native {
            if remaining <= 4000 {
                job.preheat()
            }
            return;
        }
        // An early manual skip is more likely than a full podcast play.
        // Keep a single verified prefix, never a page of search results.
        if elapsed < Duration::from_millis(850) && remaining > 3000 {
            return;
        }
        if elapsed < Duration::from_millis(100) && remaining > 500 {
            return;
        }
        if let Some(entry) = candidate
            && self.attempted.is_none()
        {
            self.native = Preparation::launch(&entry, None);
            self.attempted = Some(entry);
        }
    }
}

// Keep the selection when the next online track would hit the same
// service-wide failure. In particular, never turn a verification prompt
// or rate limit into a burst of additional requests.
fn stop_external_queue(
    error: &ProviderError,
    failures: u32,
    current: &Entry,
    next: Option<&Entry>,
) -> bool {
    if *error == ProviderError::MediaForbidden {
        // A media URL can be refused even after a successful player lookup.
        // Only advance once, never to the same recording or an implicit repeat.
        return failures != 1 || next.is_none_or(|entry| entry == current);
    }
    !matches!(
        error,
        ProviderError::Unplayable
            | ProviderError::AgeVerificationRequired
            | ProviderError::LiveStreamOffline
            | ProviderError::InvalidInput
            | ProviderError::NoDirectAudio
            | ProviderError::MediaGone
            | ProviderError::CipheredAudio
            | ProviderError::ProtectedAudio
    )
}

fn run_gui_queue(
    control: &Control,
    queue: &Mutex<LiveQueue>,
    headless: bool,
    mut initial: Option<(Entry, u64)>,
) -> crate::Result<()> {
    let initial_trace = *control.next_trace.lock().unwrap();
    let mut lookahead = Lookahead::default();
    if !headless && let Some((entry, _)) = &initial {
        lookahead.native = Preparation::launch(entry, Some(initial_trace));
    }
    initial_trace.mark("device_start");
    let device = &mut control.output(headless)?;
    initial_trace.mark("device_ready");
    let mut consecutive_failures = 0;
    loop {
        let (entry, _operation) = {
            let mut q = queue.lock().unwrap();
            let resume = q.deferred_seek.take().or(initial.take());
            let Some(item) = q.list.current.as_ref() else {
                q.accepting = false;
                break;
            };
            if !control.begin(1) {
                break;
            }
            if let Some((saved, position)) = resume
                && saved == item.entry
                && position > 0
            {
                control.seek(position);
            }
            (item.entry.clone(), control.operation())
        };
        let result = run_track_with(control, &entry, device, Some((queue, &mut lookahead)));
        startup::mark("track_end");
        let mut q = queue.lock().unwrap();
        q.settle(control, false);
        {
            let state = control.state.lock().unwrap();
            if state.carried && state.action == Action::Run {
                consecutive_failures = 0;
                continue;
            }
            if state.carried {
                lookahead = Lookahead::default();
            }
        }
        let (during_seek, pending, started_playback) = {
            let state = control.state.lock().unwrap();
            (
                state.phase == Phase::Seeking || state.pending_seek.is_some() || state.seek_failed,
                state.pending_seek,
                state.decoded_ms > 0,
            )
        };
        match control.end() {
            Action::Quit => break,
            Action::Skip => {
                // An explicit selection starts a new sequence of attempts.
                consecutive_failures = 0;
            }
            Action::Run => match result {
                Ok(Some(_)) => {
                    consecutive_failures = 0;
                    if let Some(target) = pending {
                        q.deferred_seek = Some((entry, target));
                        continue;
                    }
                    startup::mark("queue_natural");
                    Arc::make_mut(&mut q.list).advance(true);
                }
                failure => {
                    consecutive_failures += 1;
                    // A failed stream must not re-enter Repeat All/One.
                    // Stop after three consecutive failures to avoid a request storm.
                    let service_failure = matches!(entry, Entry::External(_))
                        && failure
                            .as_ref()
                            .err()
                            .and_then(|error| error.downcast_ref::<ProviderError>())
                            .is_some_and(|e| {
                                stop_external_queue(
                                    e,
                                    consecutive_failures,
                                    &entry,
                                    q.list.upcoming.front().map(|i| &i.entry),
                                )
                            });
                    let transport_failure = failure.as_ref().err().is_some_and(|e| {
                        e.is::<io::Error>()
                            || e.is::<PlaybackFault>()
                            || e.is::<cpal::DefaultStreamConfigError>()
                    });
                    let reason = match failure
                        .as_ref()
                        .err()
                        .and_then(|e| e.downcast_ref::<PlaybackFault>())
                    {
                        Some(PlaybackFault::Decode(_)) => "decoder_failure",
                        Some(PlaybackFault::PrematureEnd) => "premature_eof",
                        Some(PlaybackFault::Seek) => "seek_terminal",
                        _ if service_failure => "provider_failure",
                        _ if transport_failure => "media_failure",
                        _ => "open_failure",
                    };
                    startup::mark(reason);
                    if started_playback
                        || transport_failure
                        || !q.skip_failed
                        || during_seek
                        || service_failure
                        || consecutive_failures >= 3
                        || q.list.upcoming.is_empty()
                    {
                        // Reject edits under the same lock as the terminal
                        // decision so a racing selection can start a new worker.
                        q.accepting = false;
                        return failure.and_then(|_| Err("track ended without PCM".into()));
                    }
                    startup::mark("queue_failure_skip");
                    diagnostics::trigger(Fault::Skipped);
                    q.skipped += 1;
                    Arc::make_mut(&mut q.list).discard_failed();
                }
            },
        }
        if q.list.current.is_none() {
            q.accepting = false;
            break;
        }
    }
    Ok(())
}

/// Reproduce desktop queue changes without a renderer or profile.
pub fn queue_probe(entries: Vec<Entry>, script: &str, headless: bool) -> crate::Result<()> {
    #[cfg(windows)]
    if !headless && startup::tracing() {
        // WASAPI timestamps use QPC scaled to 100-ns units. Calibrate
        // outside the callback once for the explicit device probe.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn QueryPerformanceCounter(value: *mut i64) -> i32;
            fn QueryPerformanceFrequency(value: *mut i64) -> i32;
        }
        let mut ticks = 0;
        let mut freq = 0;
        let op = Trace::start("device_probe");
        // SAFETY: each pointer refers to a distinct live i64 output.
        if unsafe {
            QueryPerformanceFrequency(&mut freq) != 0 && QueryPerformanceCounter(&mut ticks) != 0
        } && freq > 0
        {
            op.value("qpc_us", (ticks as u128 * 1_000_000 / freq as u128) as u64);
        }
    }
    // Time the same decoder and mixer after a verified prefix has arrived.
    if headless && script == "prepared" {
        let [Entry::Http(url)] = entries.as_slice() else {
            return Err("expected loopback fixture".into());
        };
        if !reqwest::Url::parse(url)
            .is_ok_and(|u| u.scheme() == "http" && u.host_str() == Some("127.0.0.1"))
        {
            return Err("expected loopback fixture".into());
        }
        let control = Control {
            gui: true,
            ..Default::default()
        };
        control.begin(1);
        let ready = {
            let _scope = Trace::start("prepare").enter();
            media::open(&entries[0], |cancel| control.attach_cancel(cancel))?
        };
        let _scope = Trace::start("prepared_dispatch").enter();
        play_track(
            &control,
            Input::Raw(ready.reader),
            ready.byte_len,
            ready.hint,
            &ready.completion,
            &mut control.output(true)?,
            |_, _| control.command("quit", None),
        )?;
        return Ok(());
    }
    // Only explicit local fixtures may cycle in the diagnostic harness.
    let loopback = entries.iter().all(|entry| matches!(entry, Entry::Http(url)
        if reqwest::Url::parse(url).is_ok_and(|u| u.scheme()=="http" && u.host_str()==Some("127.0.0.1"))));
    let selection = entries.first().cloned();
    let queued = entries.len().saturating_sub(1);
    let queue = GuiPlayback::start_at(Playlist::from_entries(entries), 0.02, headless, 0);
    for step in script.split(',') {
        match step {
            "repeat-all" if headless && loopback => {
                queue
                    .edit(false, |list| {
                        list.repeat = Repeat::All;
                        true
                    })
                    .ok_or("queue already stopped")?;
            }
            "next" => queue.command(PlaybackCommand::Next),
            "prev" => queue.command(PlaybackCommand::Previous),
            "pause" => queue.command(PlaybackCommand::Pause),
            "resume" => queue.command(PlaybackCommand::Resume),
            "ready" | "end" | "failed" | "paused" => {
                let since = Instant::now();
                loop {
                    let s = queue.snapshot();
                    if s.skipped > 0 {
                        return Err("queue skipped a track".into());
                    }
                    match s.phase {
                        PlaybackPhase::Failed(e) if step == "failed" => {
                            if s.list.current.as_ref().map(|i| &i.entry) != selection.as_ref()
                                || s.list.upcoming.len() != queued
                                || !s.list.history.is_empty()
                            {
                                return Err("failed track changed queue".into());
                            }
                            println!("failure_preserved position={} reason={e}", s.decoded_ms);
                            break;
                        }
                        PlaybackPhase::Failed(e) => return Err(e.into()),
                        PlaybackPhase::Paused if step == "paused" => {
                            let state = queue.control.state.lock().unwrap();
                            if state.pending_seek.is_none() && state.phase != Phase::Seeking {
                                break;
                            }
                        }
                        PlaybackPhase::Finished if step == "end" && s.skipped == 0 => break,
                        PlaybackPhase::Finished => {
                            return Err("queue ended early or skipped a track".into());
                        }
                        PlaybackPhase::Playing if step == "ready" => break,
                        _ => {}
                    }
                    if step != "end" && since.elapsed() > Duration::from_secs(60) {
                        return Err("queue startup timeout".into());
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            _ if step.starts_with("past=") => {
                let s = queue.snapshot();
                if s.phase != PlaybackPhase::Playing
                    || s.decoded_ms < step[5..].parse::<u64>()?
                    || s.list.current.as_ref().map(|i| &i.entry) != selection.as_ref()
                {
                    return Err("paced playback stalled or lost selection".into());
                }
                startup::measure("paced_position_ms", s.decoded_ms);
            }
            _ if step.starts_with("preview=") => queue.preview(step[8..].parse()?),
            _ if step.starts_with("seek=") => {
                queue.command(PlaybackCommand::Seek(step[5..].parse()?))
            }
            _ => std::thread::sleep(Duration::from_millis(step.parse()?)),
        }
    }
    drop(queue);
    println!("queue_probe=complete");
    Ok(())
}

/// Deterministic fragmented MP4 seek probe. No sound device or network.
pub fn indexed_seek_smoke(path: &std::ffi::OsStr) -> crate::Result<()> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut audio = IndexedAudio::container(Box::new(file), len, false)?;
    let per_second = audio.rate() as usize * usize::from(audio.channels());
    let decoded = audio.by_ref().take(per_second * 2).count();
    if decoded != per_second * 2 {
        return Err("seek fixture too short".into());
    }
    for target in [400, 1500, 800, 2500] {
        let landed = audio.seek(target)?;
        if landed.abs_diff(target) > 30 {
            return Err("indexed seek landed outside tolerance".into());
        }
        let block: Vec<_> = audio.by_ref().take(per_second / 10).collect();
        if block.len() != per_second / 10 || !block.iter().any(|sample| sample.abs() > 0.00001) {
            return Err("no PCM after indexed seek".into());
        }
    }
    println!("indexed_seek=PASS");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_refusal_resumes_existing_ring_without_a_producer_push() {
        let control = Control {
            gui: true,
            ..Control::default()
        };
        control.begin(1);
        let epoch = control.clock.epoch.load(Ordering::Acquire);
        control.command("pause", None);
        control.seek(111000);
        {
            let mut state = control.state.lock().unwrap();
            assert_eq!(state.pending_seek.take(), Some(111000));
            control.preserve_seek_epoch(&mut state);
            assert!(state.paused && state.seek_failed);
            assert!(control.clock.paused.load(Ordering::Acquire));
        }
        control.command("resume", None);
        assert!(!control.clock.paused.load(Ordering::Acquire));
        assert_eq!(control.clock.epoch.load(Ordering::Acquire), epoch);
        // A committed paused seek still waits for the first new PCM.
        control.command("pause", None);
        control.state.lock().unwrap().phase = Phase::Paused;
        control.command("resume", None);
        assert!(control.clock.paused.load(Ordering::Acquire));
    }

    #[test]
    fn queue_edits_on_either_side_of_consumer_boundary() {
        let control = Control::default();
        control.begin(1);
        let old = control.clock.epoch.load(Ordering::Acquire);
        let a = Entry::File("first.wav".into());
        let b = Entry::File("second.wav".into());
        let mut list = Playlist::from_entries(vec![a.clone(), b.clone()]);
        list.advance(false);
        let mut q = LiveQueue {
            list: Arc::new(list),
            boundary: None,
            accepting: true,
            skipped: 0,
            skip_failed: false,
            deferred_seek: None,
        };
        for edit in [true, false] {
            let id = control.clock.reserve();
            assert!(control.clock.arm(old));
            q.boundary = Some(Boundary {
                trace: Trace::default(),
                old,
                next: id,
                cancel: Cancel::default(),
            });
            q.settle(&control, edit);
            assert_eq!(q.list.current.as_ref().unwrap().entry, a);
            if edit {
                assert!(!control.clock.armed());
                continue;
            }
            let (mut tx, mut reader) = pcm::ring(control.clock.clone());
            let mut block = pcm::Block::new(id, 0);
            block.len = 1;
            block.end_us = 21;
            control.clock.running.store(true, Ordering::Release);
            control.clock.queued.store(1, Ordering::Release);
            assert!(tx.push(block).is_ok());
            assert_eq!(reader.render(1, |_, _| {}), 1);
            q.settle(&control, true);
            q.settle(&control, false);
            assert_eq!(q.list.current.as_ref().unwrap().entry, b);
            assert_eq!(q.list.history.len(), 1);
            assert_eq!(control.clock.position(id), Some(21));
        }
    }

    fn preparation(
        entry: Entry,
        work: impl FnOnce(Cancel) -> OpenResult + Send + 'static,
    ) -> Preparation {
        let stop = Cancel::default();
        let worker = stop.clone();
        Preparation {
            entry,
            stop,
            speculative: true,
            started: Instant::now(),
            seed: None,
            handle: Some(
                veloce::transport::runtime()
                    .unwrap()
                    .spawn_blocking(move || work(worker)),
            ),
        }
    }

    #[test]
    fn stalled_preparation_never_joins_on_drop() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let job = preparation(Entry::External("AAAAAAAAAAA".into()), move |stop| {
            tx.send(()).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(2));
            assert!(stop.check().is_err());
            Err(ProviderError::ResolverFailed)
        });
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let token = job.stop.clone();
        let start = Instant::now();
        drop(job);
        assert!(start.elapsed() < Duration::from_millis(100));
        assert!(token.check().is_err());
        release.send(()).unwrap();
    }
    #[test]
    fn in_flight_denial_is_propagated_without_a_second_resolve() {
        let control = Control::default();
        assert!(control.begin(1));
        let entry = Entry::External("AAAAAAAAAAA".into());
        let job = preparation(entry.clone(), |stop| {
            std::thread::sleep(Duration::from_millis(10));
            stop.check().unwrap();
            Err(ProviderError::HttpForbidden)
        });
        let result = job.take(&entry, &control);
        assert_eq!(
            result.err().unwrap().downcast_ref::<ProviderError>(),
            Some(&ProviderError::HttpForbidden)
        );
    }

    #[test]
    fn speculative_network_failure_allows_one_normal_open_but_denials_never_do() {
        let entry = Entry::External("AAAAAAAAAAA".into());
        for reason in [
            ProviderError::TransientNetwork,
            ProviderError::Network,
            ProviderError::Upstream(503),
            ProviderError::ExpiredTicket,
            ProviderError::RateLimited,
            ProviderError::MediaForbidden,
            ProviderError::LoginRequired,
            ProviderError::MediaGone,
        ] {
            for speculative in [true, false] {
                let control = Control::default();
                assert!(control.begin(1));
                let mut job = preparation(entry.clone(), move |_| Err(reason));
                job.speculative = speculative;
                let result = job.take(&entry, &control);
                if speculative
                    && matches!(
                        reason,
                        ProviderError::TransientNetwork
                            | ProviderError::Network
                            | ProviderError::Upstream(503)
                            | ProviderError::ExpiredTicket
                    )
                {
                    assert!(matches!(result, Ok(None)));
                } else {
                    assert_eq!(
                        result.err().unwrap().downcast_ref::<ProviderError>(),
                        Some(&reason)
                    );
                }
            }
        }
    }

    #[test]
    fn changing_queue_cancels_and_reaps_the_previous_preparation() {
        let entry = Entry::External("AAAAAAAAAAA".into());
        let current = Entry::File("fixture".into());
        let mut list = Playlist::from_entries(vec![current.clone(), entry.clone()]);
        list.advance(false);
        let queue = Mutex::new(LiveQueue {
            boundary: None,
            deferred_seek: None,
            list: Arc::new(list),
            accepting: true,
            skip_failed: false,
            skipped: 0,
        });
        let job = preparation(entry.clone(), |stop| {
            let start = Instant::now();
            while stop.check().is_ok() && start.elapsed() < Duration::from_secs(2) {
                std::thread::yield_now()
            }
            Err(ProviderError::ResolverFailed)
        });
        let token = job.stop.clone();
        let mut next = Lookahead {
            native: Some(job),
            attempted: Some(entry),
            checked: None,
        };
        next.update(&queue, &current, 1200, None, Duration::from_secs(1), true);
        assert!(token.check().is_ok());
        Arc::make_mut(&mut queue.lock().unwrap().list).repeat = Repeat::One;
        next.checked = None;
        next.update(&queue, &current, 1500, None, Duration::from_secs(1), true);
        assert!(next.native.is_none() && token.check().is_err());
    }

    #[test]
    fn skip_while_promoting_interrupts_network_work() {
        let control = Arc::new(Control::default());
        assert!(control.begin(1));
        let entry = Entry::External("AAAAAAAAAAA".into());
        let job = preparation(entry.clone(), |stop| {
            let start = Instant::now();
            while stop.check().is_ok() && start.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(ProviderError::ResolverFailed)
        });
        let token = job.stop.clone();
        let worker = control.clone();
        // Decoder state stays on the engine thread. The second thread
        // represents the UI issuing a skip while promotion is in progress.
        let join = std::thread::spawn(move || {
            let start = Instant::now();
            while worker.state.lock().unwrap().cancel.is_none() {
                assert!(start.elapsed() < Duration::from_secs(2));
                std::thread::yield_now()
            }
            worker.command("skip", None);
        });
        assert!(job.take(&entry, &control).is_err());
        join.join().unwrap();
        assert!(token.check().is_err());
    }

    #[test]
    fn provider_failure_preserves_selection_but_a_bad_item_can_advance() {
        let current = Entry::External("AAAAAAAAAAA".into());
        let next = Entry::External("BBBBBBBBBBB".into());
        for error in [
            ProviderError::HttpUnauthorized,
            ProviderError::Network,
            ProviderError::RateLimited,
            ProviderError::ResolverMissing,
            ProviderError::HttpForbidden,
            ProviderError::BotVerificationRequired,
            ProviderError::LoginRequired,
        ] {
            assert!(stop_external_queue(&error, 1, &current, Some(&next)));
        }
        assert!(!stop_external_queue(
            &ProviderError::Unplayable,
            1,
            &current,
            Some(&next)
        ));
        for error in [
            ProviderError::MediaGone,
            ProviderError::ProtectedAudio,
            ProviderError::CipheredAudio,
        ] {
            assert!(!stop_external_queue(&error, 1, &current, Some(&next)));
        }
        let denied = ProviderError::MediaForbidden;
        assert!(!stop_external_queue(&denied, 1, &current, Some(&next)));
        assert!(stop_external_queue(&denied, 2, &current, Some(&next)));
        assert!(stop_external_queue(&denied, 1, &current, Some(&current)));
        assert!(stop_external_queue(&denied, 1, &current, None));
    }

    #[test]
    fn seek_requests_coalesce_and_wake_paused_playback() {
        let control = Control {
            gui: true,
            ..Control::default()
        };
        assert!(control.begin(1));
        control.state.lock().unwrap().duration_ms = Some(4000);
        control.command("pause", None);
        control.seek(1000);
        control.seek(5000);
        assert!(control.wait_running());
        let state = control.state.lock().unwrap();
        assert_eq!(state.pending_seek, Some(4000));
        assert_eq!(state.phase, Phase::Seeking);
        assert!(state.paused);
    }

    #[test]
    fn skip_is_track_scoped_but_quit_is_session_scoped() {
        let control = Control::default();
        assert!(control.begin(1));
        control.command("pause", None);
        assert!(control.state.lock().unwrap().paused);
        control.command("resume", None);
        assert!(control.wait_running());
        control.command("skip", None);
        assert!(!control.wait_running());
        assert_eq!(control.end(), Action::Skip);
        assert!(control.begin(2));
        assert!(control.wait_running());
        control.command("quit", None);
        assert_eq!(control.end(), Action::Quit);
        assert!(!control.begin(3));
    }
}
