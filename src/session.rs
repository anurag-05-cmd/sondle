//! Single-output interactive streaming queue. At most one audio resolver job.
use crate::media::{self, Cancel, Entry};
use crate::playlist::{Playlist, Repeat};
use crate::queue::MediaInput;
use rodio::{Decoder, OutputStreamBuilder, Sink, Source, buffer::SamplesBuffer};
use serde_json::{Value, json};
use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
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
    #[cfg(studio_frontend)]
    played: Arc<std::sync::atomic::AtomicU64>,
    pending_seek: Option<u64>,
    indexed_ready: bool,
    seek_failed: bool,
    seek_trace: Trace,
    duration_ms: Option<u64>,
    phase: &'static str,
    sink: Option<Arc<Sink>>,
}

#[derive(Default)]
struct Control {
    accelerated: bool,
    next_trace: Mutex<Trace>,
    state: Mutex<State>,
    changed: Condvar,
    structured: bool,
    gui: bool,
    volume: Mutex<Option<f32>>,
    #[cfg(studio_frontend)]
    audio: Mutex<dsp::Profile>,
    #[cfg(studio_frontend)]
    output: String,
    #[cfg(studio_frontend)]
    device_lost: Arc<std::sync::atomic::AtomicBool>,
}

impl Control {
    fn begin(&self, track: usize) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.action == Action::Quit {
            return false;
        }
        *state = State {
            track,
            phase: "opening",
            ..State::default()
        };
        true
    }

    fn operation(&self) -> startup::Scope {
        let op = std::mem::take(&mut *self.next_trace.lock().unwrap()).or_start("automatic");
        let scope = op.enter();
        startup::mark("worker");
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

    fn attach_sink(&self, sink: Arc<Sink>) {
        let mut state = self.state.lock().unwrap();
        if state.action != Action::Run {
            sink.stop();
        } else if state.paused {
            sink.pause();
        }
        sink.set_volume(self.volume.lock().unwrap().unwrap_or(1.0));
        #[cfg(studio_frontend)]
        sink.set_speed(self.audio.lock().unwrap().speed());
        state.sink = Some(sink);
    }

    fn command(&self, command: &str, id: Option<u64>) {
        let mut state = self.state.lock().unwrap();
        match command {
            "quit" | "skip" => {
                let trace = Trace::current().or_start("command");
                trace.mark("cancel_start");
                *self.next_trace.lock().unwrap() = trace;
                if command == "quit" {
                    state.action = Action::Quit;
                } else if state.track != 0 && state.action == Action::Run {
                    state.action = Action::Skip;
                }
                state.paused = false;
                if let Some(sink) = &state.sink {
                    sink.stop();
                }
                if let Some(cancel) = &state.cancel {
                    cancel.cancel();
                }
            }
            "pause" | "resume" if state.track != 0 && state.action == Action::Run => {
                state.paused = command == "pause";
                if let Some(sink) = &state.sink {
                    if state.paused {
                        sink.pause();
                    } else {
                        sink.play();
                    }
                }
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
                "paused":state.paused,"phase":if state.track == 0 {"idle"} else {state.phase},
                "action":format!("{:?}",state.action).to_lowercase(),"decoded_ms":state.decoded_ms}),
        );
        self.changed.notify_all();
    }

    fn seek(&self, ms: u64) {
        let mut state = self.state.lock().unwrap();
        if self.gui && state.track != 0 && state.action == Action::Run {
            if state.indexed_ready
                && let Some(token) = &state.cancel
            {
                token.interrupt_range();
            }
            state.phase = "seeking";
            state.seek_failed = false;
            state.seek_trace = Trace::current().or_start("seek_command");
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
    fn wait_playback(&self, mut remaining: Duration) -> bool {
        let mut state = self.state.lock().unwrap();
        while state.action == Action::Run {
            if state.pending_seek.is_some() {
                return true;
            }
            if state.paused {
                state = self.changed.wait(state).unwrap();
            } else if remaining.is_zero() {
                return true;
            } else {
                let start = Instant::now();
                state = self.changed.wait_timeout(state, remaining).unwrap().0;
                remaining = remaining.saturating_sub(start.elapsed());
            }
        }
        false
    }

    fn end(&self) -> Action {
        let mut state = self.state.lock().unwrap();
        state.cancel = None;
        state.sink = None;
        state.track = 0;
        // Preserve the last confirmed position and duration for failures.
        // begin() resets both when switching to a different recording.
        state.phase = "idle";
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

fn play_track(
    control: &Control,
    reader: Box<dyn MediaInput>,
    byte_len: Option<u64>,
    hint: Option<&str>,
    completion: &media::Completion,
    device: Option<&rodio::mixer::Mixer>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> crate::Result<Option<Decoded>> {
    let started = Instant::now();
    startup::mark("decoder_start");
    let build = |input: SharedInput| -> crate::Result<Decoder<SharedInput>> {
        let mut builder = Decoder::builder().with_data(input);
        if let Some(byte_len) = byte_len {
            builder = builder.with_byte_len(byte_len).with_seekable(true);
        }
        if let Some(hint) = hint {
            builder = builder.with_hint(hint);
        }
        Ok(builder.build()?)
    };
    let mut source = if let (Some(len), Some("webm")) = (byte_len, hint) {
        PlaybackDecoder::Indexed(Box::new(IndexedAudio::container(reader, len, true)?))
    } else if let (Some(len), Some("m4a")) = (byte_len, hint) {
        startup::mark("progressive");
        PlaybackDecoder::Indexed(Box::new(IndexedAudio::ranged(reader, len)?))
    } else if control.gui && byte_len.is_none() {
        PlaybackDecoder::Indexed(Box::new(IndexedAudio::new(reader)?))
    } else {
        PlaybackDecoder::Native(Box::new(build(SharedInput::new(reader, false)?)?))
    };
    startup::mark("decoder_ready");
    control.state.lock().unwrap().indexed_ready = matches!(source, PlaybackDecoder::Indexed(_));
    let expected = match completion {
        media::Completion::Http(_, duration) | media::Completion::File(_, duration) => *duration,
    };
    let declared_duration = source
        .total_duration()
        .map(|d| d.as_secs_f64())
        .filter(|d| *d > 0.0)
        .or(expected);
    control.state.lock().unwrap().duration_ms =
        declared_duration.map(|seconds| (seconds * 1000.0) as u64);
    let rate = source.sample_rate();
    let channels = source.channels();
    if !(1..=8).contains(&channels) || !(8_000..=192_000).contains(&rate) {
        return Err("unsupported sample rate or channel count".into());
    }
    // An Opus decode of a 250 ms batch delayed incoming seeks by over
    // 60 ms even with no network reads. Bound non-interruptible CPU work.
    let opus = hint == Some("webm");
    let block = (rate as usize / if opus { 25 } else { 4 }) * usize::from(channels);
    let (mixer, mut rendered) = rodio::mixer::mixer(channels, rate);
    let mut sink = Arc::new(Sink::connect_new(device.unwrap_or(&mixer)));
    startup::mark("sink_ready");
    if device.is_some() {
        control.attach_sink(sink.clone());
    }
    #[cfg(studio_frontend)]
    let mut processor = dsp::Processor::new(rate);
    startup::mark("dsp_ready");
    let mut seek_trace = None;
    let mut consumed = (startup::active() && device.is_some())
        .then(|| Arc::new(std::sync::atomic::AtomicU64::new(0)));
    let mut count = 0u64;
    let mut fingerprint = 0xcbf29ce484222325u64;
    let mut eof = false;
    let mut first_pcm = true;
    let mut submitted_since_seek = false;
    loop {
        if let Some(stamp) = &consumed {
            let us = stamp.load(std::sync::atomic::Ordering::Relaxed);
            if us != 0 {
                startup::at("output_pull", us);
                consumed = None;
            }
        }
        if !control.wait_running() {
            return Ok(None);
        }
        let requested = {
            let mut state = control.state.lock().unwrap();
            if state.pending_seek.is_some()
                && let Some(token) = &state.cancel
            {
                token.begin_seek();
            }
            state.pending_seek.take().map(|ms| (ms, state.seek_trace))
        };
        if let Some((ms, trace)) = requested {
            let prior = {
                let state = control.state.lock().unwrap();
                #[cfg(studio_frontend)]
                let played = state.played.load(std::sync::atomic::Ordering::Relaxed);
                #[cfg(not(studio_frontend))]
                let played = state.decoded_ms;
                if device.is_some() {
                    played
                } else {
                    state.decoded_ms
                }
            };
            let ms =
                declared_duration.map_or(ms, |d| ms.min(((d * 1000.0) as u64).saturating_sub(50)));
            let _scope = trace.enter();
            seek_trace = Some(trace);
            startup::mark("seek_start");
            // Flush old audio before seeking, not after a slow network read.
            // The output stream and decoder stay alive. Only detach an actual
            // backlog. Sink::clear waits for a paused output to drain.
            let flush = device.is_some() && !sink.empty();
            if let Some(mixer) = device.filter(|_| flush) {
                sink.stop();
                sink = Arc::new(Sink::connect_new(mixer));
                control.attach_sink(sink.clone());
            }
            startup::mark("seek_flush_done");
            let landed = match source.seek(ms) {
                Ok(at) => at,
                Err(_) if control.state.lock().unwrap().pending_seek.is_some() => continue,
                Err(_) => {
                    if control.action() != Action::Run {
                        return Ok(None);
                    }
                    // A demuxer may reject an out-of-index target while the
                    // previous position is still readable. Restore it in place.
                    startup::mark("seek_failed");
                    let mut state = control.state.lock().unwrap();
                    if state.pending_seek.is_some() {
                        continue;
                    }
                    state.seek_failed = true;
                    drop(state);
                    if let media::Completion::Http(reader, _) = completion {
                        reader.lock().unwrap().restore_after_timeout();
                    }
                    match source.seek(prior) {
                        Ok(at) => at,
                        Err(_) if control.state.lock().unwrap().pending_seek.is_some() => continue,
                        Err(_) => return Err(PlaybackFault::Seek.into()),
                    }
                }
            };
            startup::measure("landed_ms", landed);
            #[cfg(studio_frontend)]
            {
                processor = dsp::Processor::new(rate);
            }
            count = landed.saturating_mul(u64::from(rate)) / 1000 * u64::from(channels);
            let mut state = control.state.lock().unwrap();
            if state.pending_seek.is_some() {
                continue;
            }
            if state.paused {
                state.phase = "paused";
            }
            state.decoded_ms = count * 1000 / (u64::from(rate) * u64::from(channels));
            #[cfg(studio_frontend)]
            {
                state.played = Arc::new(std::sync::atomic::AtomicU64::new(landed));
            }
            eof = false;
            submitted_since_seek = false;
            continue;
        }
        #[cfg(studio_frontend)]
        let buffer_blocks = control.audio.lock().unwrap().blocks();
        #[cfg(not(studio_frontend))]
        let buffer_blocks = 4;
        #[cfg(studio_frontend)]
        if device.is_some() {
            let target = control.volume.lock().unwrap().unwrap_or(1.);
            let diff = target - sink.volume();
            if diff != 0. {
                sink.set_volume(if diff.abs() < 0.002 {
                    target
                } else {
                    target - diff * 0.65
                });
            }
        }
        if eof {
            if device.is_none() || sink.empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        // Preserve the configured output time budget (six 40 ms chunks
        // instead of a single 250 ms chunk), including at higher speeds.
        let buffer_blocks = if opus {
            buffer_blocks * 6
        } else {
            buffer_blocks
        };
        if device.is_some() && sink.len() >= buffer_blocks {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let frames = if seek_trace.is_some() || (first_pcm && control.gui) {
            // First 20 ms is sufficient for the mixer. Keep normal blocks
            // after that, including the real output backpressure policy.
            (rate as usize / 50) * usize::from(channels)
        } else {
            block
        };
        let samples: Vec<_> = {
            let _io = seek_trace.map(Trace::enter);
            source.by_ref().take(frames).collect()
        };
        if !control.wait_running() {
            return Ok(None);
        }
        if let Some(fault) = source.take_failure() {
            let state = control.state.lock().unwrap();
            if state.pending_seek.is_some() && state.cancel.as_ref().is_some_and(Cancel::superseded)
            {
                continue;
            }
            return Err(fault.into());
        }
        if samples.is_empty() {
            if control.state.lock().unwrap().pending_seek.is_some() {
                continue;
            }
            if !submitted_since_seek {
                return Err(PlaybackFault::PrematureEnd.into());
            }
            eof = true;
            continue;
        }
        let len = samples.len();
        if let Some(trace) = seek_trace {
            trace.mark("seek_decoded");
        }
        if first_pcm {
            startup::mark("decoded");
        }
        for sample in &samples {
            if !sample.is_finite() {
                return Err("invalid PCM".into());
            }
            // A deterministic regression fingerprint, not a cryptographic digest.
            fingerprint = (fingerprint ^ u64::from(sample.to_bits())).wrapping_mul(0x100000001b3);
        }
        #[cfg(studio_frontend)]
        let samples = {
            let mut processed = samples;
            let profile = *control.audio.lock().unwrap();
            processor.process(&mut processed, usize::from(channels), rate, profile);
            processed
        };
        let seek_pull;
        {
            let mut state = control.state.lock().unwrap();
            while state.paused && state.action == Action::Run && state.pending_seek.is_none() {
                state = control.changed.wait(state).unwrap();
            }
            if state.action != Action::Run {
                return Ok(None);
            }
            if state.pending_seek.is_some() {
                count += len as u64;
                continue;
            }
            let buffer = SamplesBuffer::new(channels, rate, samples);
            #[cfg(studio_frontend)]
            let buffer = {
                let clock = state.played.clone();
                let mut pull = if first_pcm { consumed.clone() } else { None };
                let base = count * 1000 / (u64::from(rate) * u64::from(channels));
                buffer
                    .track_position()
                    .periodic_access(Duration::from_millis(20), move |audio| {
                        if let Some(stamp) = pull.take() {
                            stamp.store(startup::micros(), std::sync::atomic::Ordering::Relaxed);
                        }
                        clock.store(
                            base + audio.get_pos().as_millis() as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    })
            };
            if startup::active()
                && device.is_some()
                && !first_pcm
                && seek_trace.is_none()
                && sink.empty()
            {
                startup::mark("sink_starved");
            }
            #[cfg(not(studio_frontend))]
            if let Some(stamp) = consumed.clone().filter(|_| first_pcm) {
                let mut stamp = Some(stamp);
                let traced = buffer.periodic_access(Duration::from_millis(20), move |_| {
                    if let Some(stamp) = stamp.take() {
                        stamp.store(startup::micros(), std::sync::atomic::Ordering::Relaxed);
                    }
                });
                sink.append(traced);
            } else {
                sink.append(buffer);
            }
            #[cfg(studio_frontend)]
            sink.append(buffer);
            seek_pull = seek_trace.filter(|_| device.is_none());
            if let Some(trace) = seek_trace.take() {
                if let Some(cancel) = &state.cancel {
                    cancel.end_seek();
                }
                trace.mark("seek_submitted");
            }
            let first = first_pcm;
            first_pcm = false;
            count += len as u64;
            state.decoded_ms =
                (count as f64 * 1000.0 / (f64::from(rate) * f64::from(channels))) as u64;
            state.phase = "playing";
            submitted_since_seek = true;
            if first {
                startup::mark("submitted");
                if control.gui {
                    eprintln!(
                        "audio_decoder_first_pcm_ms={}",
                        started.elapsed().as_millis()
                    );
                }
                control.emit("session_first_pcm=pass".into(), json!({"event":"first_pcm","track":state.track,"rate":rate,"channels":channels}));
            }
        }
        progress(
            count * 1000 / (u64::from(rate) * u64::from(channels)),
            declared_duration.map(|seconds| (seconds * 1000.0) as u64),
        );
        if device.is_none() {
            for i in 0..len {
                rendered.next().ok_or("headless mixer stopped early")?;
                if i == 0 && count == len as u64 {
                    startup::mark("first_mixer_pull");
                }
                if i == 0
                    && let Some(trace) = seek_pull
                {
                    trace.mark("seek_mixer_pull");
                }
            }
            let seconds = len as f64 / (f64::from(rate) * f64::from(channels));
            if !control.accelerated && !control.wait_playback(Duration::from_secs_f64(seconds)) {
                return Ok(None);
            }
        }
    }
    if control.action() != Action::Run {
        return Ok(None);
    }
    if count == 0 {
        return Err("no audio decoded".into());
    }
    Ok(Some(Decoded {
        seconds: count as f64 / (f64::from(rate) * f64::from(channels)),
        samples: count,
        fingerprint,
        declared_duration,
    }))
}

fn run_track(
    control: &Control,
    entry: &Entry,
    device: Option<&rodio::mixer::Mixer>,
) -> crate::Result<Option<(Decoded, media::Finished)>> {
    run_track_with(control, entry, device, None)
}

fn run_track_with(
    control: &Control,
    entry: &Entry,
    device: Option<&rodio::mixer::Mixer>,
    mut lookahead: Option<(&Mutex<LiveQueue>, &mut Lookahead)>,
) -> crate::Result<Option<(Decoded, media::Finished)>> {
    let started = Instant::now();
    let job = lookahead
        .as_mut()
        .and_then(|(_, next)| std::mem::take(*next).native);
    #[cfg(studio_frontend)]
    let job = job.filter(|_| !media::available_offline(entry));
    let mut prepared = match job
        .map(|job| job.take(entry, control))
        .transpose()?
        .flatten()
    {
        Some(prepared) => prepared,
        None => media::open(entry, |cancel| control.attach_cancel(cancel))?,
    };
    loop {
        startup::mark("source_ready");
        let media::Prepared {
            alternative,
            reader,
            byte_len,
            hint,
            mut completion,
        } = prepared;
        let foreground = control.state.lock().unwrap().cancel.clone();
        let may_prefetch = matches!(entry, Entry::External(_) | Entry::File(_));
        if control.gui {
            eprintln!("audio_source_open_ms={}", started.elapsed().as_millis());
        }
        let mut first_submission = None;
        let decoded = play_track(
            control,
            reader,
            byte_len,
            hint,
            &completion,
            device,
            |position, duration| {
                if (control.gui || control.structured) && first_submission.is_none() {
                    eprintln!("audio_track_first_pcm_ms={}", started.elapsed().as_millis());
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
        // Only try the same recording's already selected alternate before any PCM.
        // A denied ticket, cancellation, or seek never initiates another request.
        if decoded.is_err()
            && first_submission.is_none()
            && finished.is_ok()
            && !control.state.lock().unwrap().seek_failed
            && let (Some(other), Some(cancel)) = (alternative, foreground)
        {
            cancel.check()?;
            startup::mark("decoder_fallback");
            prepared = media::open_recording(*other, cancel)?;
            continue;
        }
        let finished = finished?;
        let Some(decoded) = decoded? else {
            return Ok(None);
        };
        if hint == Some("m4a")
            && finished.expected_duration.is_none()
            && decoded.declared_duration.is_none()
            && finished.metrics["at_end"] != true
        {
            return Err(PlaybackFault::PrematureEnd.into());
        }
        if let Some(duration) = finished.expected_duration.or(decoded.declared_duration) {
            crate::validate_duration(duration, decoded.seconds)
                .map_err(|_| PlaybackFault::PrematureEnd)?;
        }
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
    let output = if headless {
        None
    } else {
        Some(OutputStreamBuilder::open_default_stream()?)
    };
    let device = output.as_ref().map(|stream| stream.mixer());
    let control = Arc::new(Control {
        structured,
        accelerated,
        next_trace: Mutex::new(trace),
        ..Control::default()
    });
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

struct LiveQueue {
    list: Arc<Playlist>,
    deferred_seek: Option<(Entry, u64)>,
    accepting: bool,
    skip_failed: bool,
    skipped: u64,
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
                    } else if error.is::<rodio::stream::StreamError>() {
                        "Cannot open the audio output device".to_owned()
                    } else {
                        "Could not decode the audio stream".to_owned()
                    };
                    if std::env::var_os("SONDLE_PLAYBACK_TRACE").is_some() {
                        eprintln!("playback_failure={reason}");
                    }
                    PlaybackPhase::Failed(reason)
                }
            };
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
        if let Some(sink) = &self.control.state.lock().unwrap().sink {
            sink.set_speed(profile.speed());
        }
    }
    #[cfg(studio_frontend)]
    pub fn lost_device(&self) -> bool {
        self.control
            .device_lost
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }
    pub fn set_volume(&self, value: f32) {
        #[cfg(not(studio_frontend))]
        let state = self.control.state.lock().unwrap();
        let value = value.clamp(0.0, 1.0);
        *self.control.volume.lock().unwrap() = Some(value);
        #[cfg(not(studio_frontend))]
        if let Some(sink) = &state.sink {
            sink.set_volume(value);
        }
    }

    #[cfg(studio_frontend)]
    pub fn set_skip_failed(&self, enabled: bool) {
        self.queue.lock().unwrap().skip_failed = enabled;
    }
    pub fn snapshot(&self) -> PlaybackSnapshot {
        let queue = self.queue.lock().unwrap();
        let state = self.control.state.lock().unwrap();
        let phase = self.outcome.lock().unwrap().clone().unwrap_or_else(|| {
            if state.action == Action::Quit {
                PlaybackPhase::Stopping
            } else if state.action == Action::Skip {
                PlaybackPhase::Opening
            } else if state.paused {
                PlaybackPhase::Paused
            } else if state.cancel.as_ref().is_some_and(Cancel::recovering) {
                PlaybackPhase::Recovering
            } else if state.phase == "seeking" {
                PlaybackPhase::Seeking
            } else if state.phase == "playing" {
                PlaybackPhase::Playing
            } else {
                PlaybackPhase::Opening
            }
        });
        PlaybackSnapshot {
            list: queue.list.clone(),
            decoded_ms: state.decoded_ms,
            #[cfg(studio_frontend)]
            played_ms: state.played.load(std::sync::atomic::Ordering::Relaxed),
            duration_ms: state.duration_ms,
            phase,
            skipped: queue.skipped,
            #[cfg(studio_frontend)]
            seek_pending: queue.deferred_seek.is_some()
                || state.pending_seek.is_some()
                || state.phase == "seeking",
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

type OpenResult = Result<media::Prepared, ProviderError>;
struct Preparation {
    entry: Entry,
    stop: Cancel,
    started: Instant,
    speculative: bool,
    handle: Option<std::thread::JoinHandle<OpenResult>>,
}
impl Drop for Preparation {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.stop.cancel();
            let _ = handle.join();
        }
    }
}
impl Preparation {
    fn launch(entry: &Entry, foreground: Option<Trace>) -> Option<Self> {
        let Entry::External(id) = entry else {
            return None;
        };
        #[cfg(studio_frontend)]
        if media::available_offline(entry) {
            return None;
        }
        if media::local_only() {
            return None;
        }
        let stop = Cancel::default();
        stop.set_background(foreground.is_none());
        let worker = stop.clone();
        let id = id.clone();
        let started = Instant::now();
        let handle = std::thread::Builder::new()
            .name("native-prepare".into())
            .spawn(move || {
                let _scope = foreground
                    .unwrap_or_else(|| Trace::start("prefetch"))
                    .enter();
                startup::mark("prepare_start");
                let result = media::native_open(&id, worker).map_err(|e| {
                    e.downcast_ref::<ProviderError>()
                        .copied()
                        .unwrap_or(ProviderError::ResolverFailed)
                });
                startup::mark(if result.is_ok() {
                    "prepare_done"
                } else {
                    "prepare_failed"
                });
                result
            })
            .ok()?;
        Some(Self {
            entry: entry.clone(),
            stop,
            started,
            speculative: foreground.is_none(),
            handle: Some(handle),
        })
    }

    fn take(mut self, entry: &Entry, control: &Control) -> crate::Result<Option<media::Prepared>> {
        if &self.entry != entry || media::local_only() {
            startup::mark("discarded");
            return Ok(None);
        }
        // Transfer cancellation before waiting. A second skip interrupts the
        // original network call, and dropping this wrapper leaves its reader live.
        self.stop.set_background(false);
        control.attach_cancel(self.stop.clone());
        let handle = self.handle.take().expect("owned preparation");
        let ready = handle.is_finished();
        let result = handle.join().map_err(|_| ProviderError::ResolverFailed)?;
        self.stop.check()?;
        if media::local_only() {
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
            if self.started.elapsed() >= Duration::from_secs(900) || !prepared.reusable() {
                startup::mark("stale_prefix");
                return Ok(None);
            }
            startup::mark(if ready { "prefix_hit" } else { "promoted" });
        }
        Ok(Some(prepared))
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
        if !eligible || media::local_only() {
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
                        .filter(|e| matches!(e, Entry::External(_)) && *e != current)
                        .cloned()
                };
            (
                candidate,
                duration.or_else(|| current_item.and_then(|i| i.duration_ms)),
            )
        };
        if self.attempted != candidate {
            self.native = None;
            self.attempted = None;
        }
        // Resolve close to the transition. Preparing at the beginning of a
        // long track ages tickets and lets unrelated network outages persist.
        let Some(remaining) = duration.map(|ms| ms.saturating_sub(position)) else {
            return;
        };
        if remaining > 15_000 || (remaining > 3000 && elapsed < Duration::from_millis(750)) {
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

#[cfg(studio_frontend)]
fn studio_output(control: &Control) -> crate::Result<rodio::OutputStream> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let lost = control.device_lost.clone();
    let callback = move |_: cpal::StreamError| {
        lost.store(true, std::sync::atomic::Ordering::Relaxed);
    };
    let host = cpal::default_host();
    if !control.output.is_empty()
        && let Ok(mut devices) = host.output_devices()
        && let Some(device) = devices.find(|d| d.name().is_ok_and(|name| name == control.output))
        && let Ok(stream) = OutputStreamBuilder::from_device(device).and_then(|b| {
            b.with_error_callback(callback.clone())
                .open_stream_or_fallback()
        })
    {
        return Ok(stream);
    }
    if let Ok(stream) = OutputStreamBuilder::from_default_device()
        .and_then(|b| b.with_error_callback(callback).open_stream_or_fallback())
    {
        return Ok(stream);
    }
    Ok(OutputStreamBuilder::open_default_stream()?)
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
    let output = if headless {
        None
    } else {
        #[cfg(studio_frontend)]
        let stream = studio_output(control)?;
        #[cfg(not(studio_frontend))]
        let stream = OutputStreamBuilder::open_default_stream()?;
        Some(stream)
    };
    let device = output.as_ref().map(|stream| stream.mixer());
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
        let (during_seek, pending) = {
            let state = control.state.lock().unwrap();
            (
                state.phase == "seeking" || state.pending_seek.is_some() || state.seek_failed,
                state.pending_seek,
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
                    if !q.skip_failed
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
            ready.reader,
            ready.byte_len,
            ready.hint,
            &ready.completion,
            None,
            |_, _| control.command("quit", None),
        )?;
        return Ok(());
    }
    let selection = entries.first().cloned();
    let queued = entries.len().saturating_sub(1);
    let queue = GuiPlayback::start_at(Playlist::from_entries(entries), 0.02, headless, 0);
    for step in script.split(',') {
        match step {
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
                            if state.pending_seek.is_none() && state.phase != "seeking" {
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
    let mut audio = IndexedAudio::new(Box::new(std::fs::File::open(path)?))?;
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
            handle: Some(std::thread::spawn(move || work(worker))),
        }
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
        let join = std::thread::spawn(move || job.take(&entry, &worker).is_err());
        let start = Instant::now();
        while control.state.lock().unwrap().cancel.is_none() {
            assert!(start.elapsed() < Duration::from_secs(2));
            std::thread::yield_now()
        }
        control.command("skip", None);
        assert!(join.join().unwrap());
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
        assert_eq!(state.phase, "seeking");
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
