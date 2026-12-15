//! Single-output interactive streaming queue. At most one audio resolver job.
use crate::media::{self, Cancel, Entry};
use crate::playlist::{Playlist, Repeat};
use crate::queue::MediaInput;
use rodio::{Decoder, OutputStreamBuilder, Sink, Source, buffer::SamplesBuffer};
use serde_json::{Value, json};
use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use veloce::providers::{ProviderError, external::RecoveringAudio};

#[path = "seek_cache.rs"]
mod seek_cache;
use seek_cache::SharedInput;

#[cfg(studio_frontend)]
#[path = "audio_dsp.rs"]
pub mod dsp;

#[path = "indexed_audio.rs"]
mod indexed_audio;
use indexed_audio::IndexedAudio;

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
    duration_ms: Option<u64>,
    phase: &'static str,
    sink: Option<Arc<Sink>>,
}

#[derive(Default)]
struct Control {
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
        state.decoded_ms = 0;
        state.duration_ms = None;
        state.phase = "idle";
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

    fn take_failure(&mut self) -> Option<String> {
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
    device: Option<&rodio::mixer::Mixer>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> crate::Result<Option<Decoded>> {
    let started = Instant::now();
    let input = SharedInput::new(reader, false)?;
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
    let mut source = if control.gui && byte_len.is_none() {
        PlaybackDecoder::Indexed(Box::new(IndexedAudio::new(Box::new(input.clone()))?))
    } else {
        PlaybackDecoder::Native(Box::new(build(input.clone())?))
    };
    let declared_duration = source
        .total_duration()
        .map(|d| d.as_secs_f64())
        .filter(|d| *d > 0.0);
    control.state.lock().unwrap().duration_ms =
        declared_duration.map(|seconds| (seconds * 1000.0) as u64);
    let rate = source.sample_rate();
    let channels = source.channels();
    if !(1..=8).contains(&channels) || !(8_000..=192_000).contains(&rate) {
        return Err("unsupported sample rate or channel count".into());
    }
    let block = (rate as usize / 4) * usize::from(channels);
    let (mixer, mut rendered) = rodio::mixer::mixer(channels, rate);
    let mut sink = Arc::new(Sink::connect_new(device.unwrap_or(&mixer)));
    if device.is_some() {
        control.attach_sink(sink.clone());
    }
    #[cfg(studio_frontend)]
    let mut processor = dsp::Processor::new(rate);
    let mut count = 0u64;
    let mut fingerprint = 0xcbf29ce484222325u64;
    let mut eof = false;
    let mut first_pcm = true;
    loop {
        if !control.wait_running() {
            return Ok(None);
        }
        let requested = control.state.lock().unwrap().pending_seek.take();
        if let Some(ms) = requested {
            // Flush old audio before seeking, not after a slow network read.
            sink.stop();
            let landed = source.seek(ms)?;
            #[cfg(studio_frontend)]
            {
                processor = dsp::Processor::new(rate);
            }
            count = landed.saturating_mul(u64::from(rate)) / 1000 * u64::from(channels);
            sink = Arc::new(Sink::connect_new(device.unwrap_or(&mixer)));
            if device.is_some() {
                control.attach_sink(sink.clone());
            }
            let mut state = control.state.lock().unwrap();
            state.decoded_ms = count * 1000 / (u64::from(rate) * u64::from(channels));
            #[cfg(studio_frontend)]
            {
                state.played = Arc::new(std::sync::atomic::AtomicU64::new(landed));
            }
            state.phase = "playing";
            eof = false;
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
        if device.is_some() && sink.len() >= buffer_blocks {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let frames = if first_pcm && control.gui && device.is_some() {
            (rate as usize / 20) * usize::from(channels)
        } else {
            block
        };
        let samples: Vec<_> = source.by_ref().take(frames).collect();
        if !control.wait_running() {
            return Ok(None);
        }
        if let Some(error) = source.take_failure() {
            return Err(error.into());
        }
        if samples.is_empty() {
            eof = true;
            continue;
        }
        let len = samples.len();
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
                let base = count * 1000 / (u64::from(rate) * u64::from(channels));
                buffer
                    .track_position()
                    .periodic_access(Duration::from_millis(20), move |audio| {
                        clock.store(
                            base + audio.get_pos().as_millis() as u64,
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    })
            };
            sink.append(buffer);
            let first = first_pcm;
            first_pcm = false;
            count += len as u64;
            state.decoded_ms =
                (count as f64 * 1000.0 / (f64::from(rate) * f64::from(channels))) as u64;
            state.phase = "playing";
            if first {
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
            for _ in 0..len {
                rendered.next().ok_or("headless mixer stopped early")?;
            }
            let seconds = len as f64 / (f64::from(rate) * f64::from(channels));
            if !control.wait_playback(Duration::from_secs_f64(seconds)) {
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
    let prefetched = lookahead
        .as_mut()
        .and_then(|(_, next)| next.take_for(entry));
    let prepared = match prefetched {
        Some(pipe) => media::prepare_recovered(pipe, |cancel| control.attach_cancel(cancel)),
        None => media::open(entry, control.gui, |cancel| control.attach_cancel(cancel))?,
    };
    let media::Prepared {
        reader,
        byte_len,
        hint,
        mut completion,
    } = prepared;
    let transfer = match &completion {
        media::Completion::Recovered(pipe) => Some(pipe.reader()),
        _ => None,
    };
    let may_prefetch = matches!(entry, Entry::External(_) | Entry::File(_));
    if control.gui {
        eprintln!("audio_source_open_ms={}", started.elapsed().as_millis());
    }
    let mut reported = false;
    let decoded = play_track(
        control,
        reader,
        byte_len,
        hint,
        device,
        |position, duration| {
            if (control.gui || control.structured) && !reported {
                reported = true;
                eprintln!("audio_track_first_pcm_ms={}", started.elapsed().as_millis());
                if let Some(ms) = transfer.as_ref().and_then(|reader| reader.first_byte_ms()) {
                    eprintln!("audio_resolver_first_byte_ms={ms}");
                    if let Some((_, next)) = lookahead.as_mut() {
                        next.lead_ms = (ms.min(40_000) as u64 + 5000).max(15_000);
                    }
                }
            }
            if let Some((queue, next)) = lookahead.as_mut() {
                let transfer_done =
                    may_prefetch && transfer.as_ref().is_none_or(|reader| reader.producer_eof());
                next.update(queue, entry, position, duration, transfer_done);
            }
        },
    );
    if control.action() != Action::Run {
        return Ok(None);
    }
    let finished = completion.finish(matches!(&decoded, Ok(Some(_))))?;
    let Some(decoded) = decoded? else {
        return Ok(None);
    };
    if let Some(duration) = finished.expected_duration.or(decoded.declared_duration) {
        crate::validate_duration(duration, decoded.seconds)?;
    }
    Ok(Some((decoded, finished)))
}

pub fn run(ids: &[String], headless: bool) -> crate::Result<()> {
    let entries: Vec<_> = ids.iter().cloned().map(Entry::External).collect();
    run_entries(&entries, headless, false)
}

pub fn run_entries(entries: &[Entry], headless: bool, structured: bool) -> crate::Result<()> {
    let output = if headless {
        None
    } else {
        Some(OutputStreamBuilder::open_default_stream()?)
    };
    let device = output.as_ref().map(|stream| stream.mixer());
    let control = Arc::new(Control {
        structured,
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
        let started = Instant::now();
        control.emit(
            format!("session_track_open={track}"),
            json!({"event":"track_open","track":track,"source":entry.kind()}),
        );
        // The entire source adapter, decoder and sink are dropped before
        // acknowledging completion or opening another track.
        let result = run_track(&control, entry, device);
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
                        control.emit(format!("session_track_error={track}"), json!({"event":"track_error","track":track,"source":entry.kind(),"io_kind":kind,"reason":"playback_failed"}));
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
    pub prefetch_hits: usize,
}

struct LiveQueue {
    list: Arc<Playlist>,
    accepting: bool,
    skipped: u64,
    prefetch_hits: usize,
}

pub struct GuiPlayback {
    control: Arc<Control>,
    outcome: Arc<Mutex<Option<PlaybackPhase>>>,
    queue: Arc<Mutex<LiveQueue>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl GuiPlayback {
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
            String::new(),
        )
    }
    pub fn start_configured(
        mut list: Playlist,
        volume: f32,
        headless: bool,
        position_ms: u64,
        #[cfg(studio_frontend)] profile: dsp::Profile,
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
            list: Arc::new(list),
            accepting: true,
            skipped: 0,
            prefetch_hits: 0,
        }));
        let control = Arc::new(Control {
            gui: true,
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
            let result = run_gui_queue(&c, &q, headless, initial);
            q.lock().unwrap().accepting = false;
            let phase = match result {
                Ok(()) => PlaybackPhase::Finished,
                Err(error) => {
                    let reason = if let Some(provider) =
                        error.downcast_ref::<veloce::providers::ProviderError>()
                    {
                        format!("{provider:?}")
                    } else if let Some(io) = error.downcast_ref::<io::Error>() {
                        format!("Media I/O: {:?}", io.kind())
                    } else if error.is::<rodio::stream::StreamError>() {
                        "Cannot open the audio output device".to_owned()
                    } else {
                        "Could not decode the audio stream".to_owned()
                    };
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
            PlaybackCommand::Seek(ms) => self.control.seek(ms),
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
            prefetch_hits: queue.prefetch_hits,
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

// A single speculative source. No second resolver is launched until the
// current transfer has reached verified EOF and released SINGLE_FLIGHT.
#[derive(Default)]
struct Lookahead {
    lead_ms: u64,
    next: Option<(Entry, RecoveringAudio)>,
    #[cfg(feature = "lean-provider")]
    native: Option<Speculation>,
    attempted: Option<Entry>,
    checked: Option<Instant>,
    hits: usize,
}

#[cfg(feature = "lean-provider")]
struct Speculation(
    veloce::transport::Cancellation,
    Option<std::thread::JoinHandle<()>>,
);
#[cfg(feature = "lean-provider")]
impl Drop for Speculation {
    fn drop(&mut self) {
        self.0.cancel();
        if let Some(handle) = self.1.take() {
            let _ = handle.join();
        }
    }
}
impl Lookahead {
    fn take_for(&mut self, entry: &Entry) -> Option<RecoveringAudio> {
        #[cfg(feature = "lean-provider")]
        {
            self.native = None;
        }
        self.attempted = None;
        self.checked = None;
        match self.next.take() {
            Some((saved, pipe)) if &saved == entry => {
                self.hits += 1;
                eprintln!(
                    "audio_prefetch_hit buffered_bytes={} complete={}",
                    pipe.reader().queued_bytes(),
                    pipe.reader().producer_eof()
                );
                Some(pipe)
            }
            _ => None,
        }
    }

    fn update(
        &mut self,
        queue: &Mutex<LiveQueue>,
        current: &Entry,
        position: u64,
        duration: Option<u64>,
        transfer_done: bool,
    ) {
        if self
            .checked
            .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        self.checked = Some(Instant::now());
        let (candidate, duration) = {
            let q = queue.lock().unwrap();
            if !q.accepting
                || q.list.repeat == Repeat::One
                || q.list
                    .current
                    .as_ref()
                    .is_none_or(|item| &item.entry != current)
            {
                (None, duration)
            } else {
                let duration =
                    duration.or_else(|| q.list.current.as_ref().and_then(|i| i.duration_ms));
                let candidate = q
                    .list
                    .upcoming
                    .front()
                    .map(|item| &item.entry)
                    .filter(|entry| matches!(entry, Entry::External(_)))
                    .cloned();
                (candidate, duration)
            }
        };
        if self.attempted != candidate {
            // Drop/reap a stale job before replacing it. No queue lock held.
            self.next = None;
            #[cfg(feature = "lean-provider")]
            {
                self.native = None;
            }
            self.attempted = None;
        }
        if !transfer_done
            || duration
                .is_some_and(|total| total.saturating_sub(position) > self.lead_ms.max(15_000))
        {
            return;
        }
        if let Some(Entry::External(id)) = candidate.as_ref()
            && self.attempted.is_none()
            && !media::OFFLINE.load(std::sync::atomic::Ordering::Acquire)
        {
            self.attempted = candidate.clone();
            #[cfg(feature = "lean-provider")]
            let Ok(native) = media::native_enabled() else {
                return;
            };
            #[cfg(feature = "lean-provider")]
            if native {
                let stop = veloce::transport::Cancellation::default();
                let worker = stop.clone();
                let id = id.clone();
                if let Ok(handle) = std::thread::Builder::new()
                    .name("native-prefetch".into())
                    .spawn(move || {
                        let _ = media::recording(&id, worker);
                    })
                {
                    self.native = Some(Speculation(stop, Some(handle)))
                }
                return;
            }
            if let Ok(pipe) = RecoveringAudio::open_for_engine(id) {
                self.next = candidate.map(|entry| (entry, pipe));
                eprintln!("audio_prefetch_start");
            }
        }
    }
}

// Keep the selection when the next online track would hit the same
// service-wide failure. In particular, never turn a verification prompt
// or rate limit into a burst of additional requests.
fn stop_external_queue(error: &ProviderError) -> bool {
    !matches!(
        error,
        ProviderError::Unplayable
            | ProviderError::AgeVerificationRequired
            | ProviderError::LiveStreamOffline
            | ProviderError::InvalidInput
            | ProviderError::NoDirectAudio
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
    let mut consecutive_failures = 0;
    let mut lookahead = Lookahead::default();
    loop {
        let entry = {
            let mut q = queue.lock().unwrap();
            let Some(item) = q.list.current.as_ref() else {
                q.accepting = false;
                break;
            };
            if !control.begin(1) {
                break;
            }
            if let Some((saved, position)) = initial.take()
                && saved == item.entry
                && position > 0
            {
                control.seek(position);
            }
            item.entry.clone()
        };
        let result = run_track_with(control, &entry, device, Some((queue, &mut lookahead)));
        let mut q = queue.lock().unwrap();
        q.prefetch_hits = lookahead.hits;
        match control.end() {
            Action::Quit => break,
            Action::Skip => {} // The explicit command already selected the next item.
            Action::Run => match result {
                Ok(Some(_)) => {
                    consecutive_failures = 0;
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
                            .is_some_and(stop_external_queue);
                    if service_failure || consecutive_failures >= 3 || q.list.upcoming.is_empty() {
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

/// Test the exact GUI queue (with a fake resolver in CI), without a physical device.
pub fn prefetch_smoke(entries: Vec<Entry>) -> crate::Result<()> {
    if !(2..=3).contains(&entries.len()) {
        return Err("prefetch probe requires two or three external fixtures".into());
    }
    let removed = (entries.len() == 3).then(|| entries[1].clone());
    let last = entries.last().unwrap().clone();
    let mut removed_once = false;
    let playback = GuiPlayback::start(Playlist::from_entries(entries), 0.5, true);
    let started = Instant::now();
    loop {
        let snapshot = playback.snapshot();
        if let Some(entry) = &removed
            && !removed_once
            && snapshot.decoded_ms >= 750
        {
            playback.edit(false, |list| list.remove(entry));
            removed_once = true;
        }
        match snapshot.phase {
            PlaybackPhase::Finished => {
                if snapshot.prefetch_hits != 1
                    || snapshot.skipped != 0
                    || snapshot
                        .list
                        .history
                        .front()
                        .is_none_or(|i| i.entry != last)
                    || removed.as_ref().is_some_and(|entry| {
                        snapshot.list.history.iter().any(|i| &i.entry == entry)
                    })
                {
                    return Err("prefetch was not promoted exactly once".into());
                }
                println!(
                    "gui_prefetch=PASS hits={} elapsed_ms={} removed={removed_once}",
                    snapshot.prefetch_hits,
                    started.elapsed().as_millis()
                );
                return Ok(());
            }
            PlaybackPhase::Failed(reason) => return Err(reason.into()),
            _ => {}
        }
        if started.elapsed() > Duration::from_secs(45) {
            return Err("prefetch fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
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

    #[test]
    fn provider_failure_preserves_selection_but_a_bad_item_can_advance() {
        for error in [
            ProviderError::Network,
            ProviderError::RateLimited,
            ProviderError::ResolverMissing,
            ProviderError::HttpForbidden,
            ProviderError::BotVerificationRequired,
            ProviderError::LoginRequired,
        ] {
            assert!(stop_external_queue(&error));
        }
        assert!(!stop_external_queue(&ProviderError::Unplayable));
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
