use super::*;
#[path = "boundary.rs"]
mod boundary;
pub(super) use boundary::{Lead, finish_queue};
use output::{Output, Resampler};
use pcm::{Block, FRAMES};
use std::sync::atomic::Ordering::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Idle,
    Resolving,
    Preparing,
    Playing,
    Paused,
    Seeking,
    Buffering,
    Ended,
    Recoverable,
    Terminal,
}
impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Resolving => "opening",
            Self::Preparing => "preparing",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Seeking => "seeking",
            Self::Buffering => "buffering",
            Self::Ended => "ended",
            Self::Recoverable => "recovering",
            Self::Terminal => "failed",
        }
    }
}

fn wait_for_space(control: &Control, output: &Output, limit: usize) -> crate::Result<bool> {
    while output.depth() >= limit {
        output.check()?;
        let s = control.state.lock().unwrap();
        if s.action != Action::Run || s.pending_seek.is_some() {
            return Ok(false);
        }
        drop(
            control
                .changed
                .wait_timeout(s, Duration::from_millis(3))
                .unwrap(),
        );
    }
    Ok(true)
}

// One callback can acknowledge both startup and an early seek. Keep one
// pull event per epoch and associate it with the submitted seek if present.
fn pull_owner(first: bool, seek: Option<Trace>) -> Option<Trace> {
    seek.or_else(|| first.then(Trace::current))
}

#[test]
fn early_seek_keeps_its_own_consumer_acknowledgement() {
    let worker = Trace::start("worker");
    let _scope = worker.enter();
    let seek = Trace::start("seek_command");
    assert_eq!(pull_owner(true, Some(seek)).unwrap().id(), seek.id());
    assert_eq!(pull_owner(false, Some(seek)).unwrap().id(), seek.id());
    assert_eq!(pull_owner(true, None).unwrap().id(), worker.id());
    assert!(pull_owner(false, None).is_none());
}

pub(super) fn play_track(
    control: &Control,
    input: Input,
    byte_len: Option<u64>,
    hint: Option<&str>,
    completion: &media::Completion,
    output: &mut Output,
    mut progress: impl FnMut(u64, Option<u64>),
) -> crate::Result<Option<Decoded>> {
    let started = Instant::now();
    let clock = &control.clock;

    let recording = Trace::current().id();
    startup::measure("output_rate", output.rate.into());
    startup::measure("software_output", output.headless().into());
    startup::mark(match hint {
        Some("webm") => "webm_opus",
        Some("m4a") => "mp4_aac",
        _ => "native_media",
    });
    startup::mark("bytes_available");
    let decoder_start = Instant::now();
    startup::mark("decoder_start");
    control.state.lock().unwrap().phase = Phase::Preparing;
    let mut carry = None;
    let mut source = match input {
        Input::Raw(reader) => PlaybackDecoder::open(reader, byte_len, hint, completion)?,
        Input::Ready(source, lead) => {
            carry = lead;
            startup::mark("decoder_hit");
            source
        }
    };
    startup::measure(
        "decoder_prepare_us",
        decoder_start.elapsed().as_micros() as u64,
    );
    startup::mark("decoder_ready");
    let expected = match completion {
        media::Completion::Http(_, d) | media::Completion::File(_, d) => *d,
    };
    let declared_duration = source
        .total_duration()
        .map(|d| d.as_secs_f64())
        .filter(|d| *d > 0.)
        .or(expected);
    let duration = declared_duration.map(|d| (d * 1000.) as u64);
    let rate = source.sample_rate();
    let channels = source.channels();
    if !(1..=8).contains(&channels) || !(8000..=192000).contains(&rate) {
        return Err("unsupported PCM layout".into());
    }
    startup::measure("source_rate", rate.into());
    startup::measure("channels", channels.into());
    startup::measure("duration_ms", duration.unwrap_or(0));
    startup::measure("generation", clock.epoch.load(Acquire));
    let ch = channels as usize;
    let per_sec = u64::from(rate) * u64::from(channels);
    let micros = |count: u64| count.saturating_mul(1_000_000) / per_sec;
    let mut epoch = clock.epoch.load(Acquire);
    {
        let mut s = control.state.lock().unwrap();
        s.duration_ms = duration;
        s.indexed_ready = matches!(source, PlaybackDecoder::Indexed(_));
    }
    // Device callbacks can exceed one 512-frame producer block. Prepare a
    // short contiguous batch before releasing the new epoch to the callback.
    let prime_frames = if output.headless() {
        FRAMES
    } else {
        (rate as usize * 35 / 1000).clamp(FRAMES, 3072)
    };
    let mut staged = false;
    let mut input = Vec::with_capacity(prime_frames * ch);
    let mut converted =
        Vec::with_capacity((FRAMES * 2 * output.rate as usize).div_ceil(rate as usize) + 2);
    let mut resampler = Resampler::default();
    resampler.gain = control.volume.lock().unwrap().unwrap_or(1.);
    #[cfg(studio_frontend)]
    let mut dsp = dsp::Processor::new(rate);
    startup::mark("dsp_ready");
    let mut count = 0u64;
    let mut fingerprint = 0xcbf29ce484222325u64;
    let mut first = true;
    let mut submitted = false;
    if let Some(lead) = carry {
        resampler = lead.resampler;
        #[cfg(studio_frontend)]
        {
            dsp = lead.dsp;
        }
        count = lead.count;
        submitted = true;
        first = false;
        startup::measure("continuous_prefix_frames", count / ch as u64);
        if let media::Completion::Http(r, _) = completion {
            r.lock().unwrap().stream();
        }
    }
    let mut trace = None;
    let mut pull = None;
    let mut deadline = None;
    let mut rollback = false;
    // A superseded seek may already have mutated the decoder. In that
    // case only a full seek/rollback can synchronize it with audible PCM.
    let mut decoder_aligned = true;
    let mut starves = std::collections::VecDeque::with_capacity(3);
    let mut next_sample = 0;
    let mut next_context = 0;
    let mut last_request = 0;
    #[cfg(studio_frontend)]
    let mut last_profile = None;
    let mut dry = clock.underruns.load(Relaxed);
    let mut warm_at = started + Duration::from_millis(400);
    let mut last_prediction: Option<u64> = None;
    'produce: loop {
        if let Some(t) = pull
            && let Some(position) = clock.position(epoch)
        {
            let t: Trace = t;
            t.value("consumed_epoch", epoch);
            t.value("consumed_us", position);
            t.value("first_pull_us", clock.first_pull_us.load(Acquire));
            t.mark("output_pull");
            pull = None;
        }
        if !control.wait_running() {
            return Ok(None);
        }
        output.check()?;
        if !first
            && !control.accelerated
            && Instant::now() >= warm_at
            && clock.position(epoch).is_some()
            && !clock.paused.load(Acquire)
            && let media::Completion::Http(reader, _) = completion
        {
            warm_at = Instant::now() + Duration::from_millis(60);
            let intent = control
                .state
                .lock()
                .unwrap()
                .preview
                .take()
                .filter(|ms| last_prediction.is_none_or(|prior| prior.abs_diff(*ms) >= 500))
                .map(|ms| {
                    last_prediction = Some(ms);
                    let at = match &source {
                        PlaybackDecoder::Indexed(decoder) => decoder.prediction(ms),
                        _ => None,
                    };
                    (ms, at)
                });
            let mut reader = reader.lock().unwrap();
            reader.resume_after_seek();
            reader.prepare_bytes(intent, started.elapsed() > Duration::from_secs(2));
        }
        let request = {
            let mut s = control.state.lock().unwrap();
            s.pending_seek.take().map(|target| {
                if let Some(token) = &s.cancel {
                    token.begin_seek()
                }
                s.phase = Phase::Seeking;
                (
                    target,
                    s.seek_trace,
                    clock.position(epoch).map_or(s.anchor_ms, |t| t / 1000),
                )
            })
        };
        if let Some((target, op, prior)) = request {
            let _scope = op.enter();
            startup::mark("seek_start");
            startup::measure("recording", recording);
            startup::measure("target_ms", target);
            startup::measure("previous_ms", prior);
            last_request = op.id();
            let target = duration.map_or(target, |d| target.min(d.saturating_sub(50)));
            if let media::Completion::Http(reader, _) = completion {
                let mut r = reader.lock().unwrap();
                let at = match &source {
                    PlaybackDecoder::Indexed(decoder) => decoder.new_fragment(target),
                    _ => None,
                };
                if decoder_aligned && (r.denial().is_some() || at.is_some()) {
                    if r.denial().is_some()
                        || at.is_some_and(|(at, span)| r.stage_fragment(at, span).is_err())
                    {
                        let terminal = r.failure.get().is_some();
                        drop(r);
                        let mut s = control.state.lock().unwrap();
                        if s.action != Action::Run {
                            return Ok(None);
                        }
                        if terminal {
                            return Err(PlaybackFault::Seek.into());
                        }
                        if s.pending_seek.is_some() {
                            startup::mark("seek_superseded");
                            continue;
                        }
                        control.preserve_seek_epoch(&mut s);
                        drop(s);
                        startup::mark("seek_failed");
                        startup::measure("seek_preserved_ms", prior);
                        startup::measure("preserved_epoch", epoch);
                        diagnostics::trigger(Fault::Seek);
                        deadline = None;
                        continue;
                    }
                } else {
                    r.start_seek();
                }
            }
            rollback = false;
            decoder_aligned = false;
            staged = false;
            let mut prepare = |ms| -> crate::Result<u64> {
                let at = source.seek(ms)?;
                if !output.headless() {
                    input.clear();
                    input.extend(source.by_ref().take(prime_frames * ch));
                    if let Some(fault) = source.take_failure() {
                        return Err(fault.into());
                    }
                    if input.is_empty()
                        || !input.len().is_multiple_of(ch)
                        || input.iter().any(|v| !v.is_finite())
                    {
                        return Err(PlaybackFault::PrematureEnd.into());
                    }
                    staged = true;
                    startup::measure("seek_prime_frames", (input.len() / ch) as u64);
                }
                Ok(at)
            };
            let landed = match prepare(target) {
                Ok(at) => at,
                Err(_) => {
                    let mut s = control.state.lock().unwrap();
                    if s.action != Action::Run {
                        return Ok(None);
                    }
                    if s.pending_seek.is_some() {
                        startup::mark("seek_superseded");
                        continue;
                    }
                    startup::mark("seek_failed");
                    s.seek_failed = true;
                    rollback = true;
                    diagnostics::trigger(Fault::Seek);
                    drop(s);
                    if let media::Completion::Http(r, _) = completion {
                        {
                            let mut r = r.lock().unwrap();
                            r.restore_after_timeout();
                            r.start_seek();
                        }
                    }
                    match prepare(prior) {
                        Ok(at) => at,
                        Err(_) if control.state.lock().unwrap().pending_seek.is_some() => continue,
                        Err(_) => return Err(PlaybackFault::Seek.into()),
                    }
                }
            };
            let mut s = control.state.lock().unwrap();
            if s.pending_seek.is_some() || s.action != Action::Run {
                startup::mark("seek_superseded");
                continue;
            }
            // seek() has already decoded the target packet and discarded preroll.
            decoder_aligned = true;
            epoch = clock.invalidate();
            pull = None;
            clock.paused.store(s.paused, Release);
            s.epoch = epoch;
            s.awaiting_pull = true;
            last_prediction = None;
            // Let the consumer confirm this epoch before requesting more
            // forward data. A short dwell avoids waste on repeated jumps.
            // Demand reads remain available throughout.
            let urgent = matches!(completion,media::Completion::Http(reader,_) if reader.lock().unwrap().urgent_after_seek());
            warm_at = Instant::now() + Duration::from_millis(if urgent { 0 } else { 180 });
            s.anchor_ms = landed;
            s.decoded_ms = landed;
            count = landed * u64::from(rate) / 1000 * u64::from(channels);
            if let Some(token) = &s.cancel {
                token.end_seek()
            }
            s.phase = if s.paused {
                Phase::Paused
            } else {
                Phase::Seeking
            };
            startup::measure(if rollback { "rollback_ms" } else { "landed_ms" }, landed);
            startup::measure("seek_paused", s.paused.into());
            next_sample = 0;
            startup::measure("prepared_epoch", epoch);
            trace = Some(op);
            deadline = None;
            submitted = false;
            resampler = Resampler::default();
            resampler.gain = control.volume.lock().unwrap().unwrap_or(1.);
            #[cfg(studio_frontend)]
            {
                dsp = dsp::Processor::new(rate);
            }
            continue;
        }
        #[cfg(studio_frontend)]
        let profile = *control.audio.lock().unwrap();
        #[cfg(studio_frontend)]
        let (speed, limit) = (profile.speed(), profile.blocks() * 5);
        #[cfg(studio_frontend)]
        if last_profile != Some(profile) {
            startup::measure("speed_percent", profile.speed.into());
            startup::measure("buffer_blocks", limit as u64);
            startup::measure("normalization", profile.normalize.into());
            startup::measure("limiter", profile.limiter.into());
            startup::measure("mono", profile.mono.into());
            last_profile = Some(profile);
        }
        #[cfg(not(studio_frontend))]
        let (speed, limit) = (1.0f32, 20);
        // All queued blocks before the first staged batch belong to
        // invalid epochs. Use free physical slots for that batch instead
        // of sleeping for the callback to retire stale blocks. Only the
        // consumer advances its cursor. Restore the profile limit after it.
        let limit = if staged { pcm::CAPACITY } else { limit };
        if !wait_for_space(control, output, limit)? {
            continue;
        }
        let underruns = clock.underruns.load(Acquire);
        if dry != underruns {
            let now = startup::micros();
            while starves
                .front()
                .is_some_and(|&at| now.saturating_sub(at) > 60_000_000)
            {
                starves.pop_front();
            }
            starves.push_back(now);
            startup::measure("starved_epoch", clock.starved_epoch.load(Relaxed));
            startup::measure("starvation_frames", clock.starved_frames.load(Relaxed));
            startup::measure("underrun_total", underruns);
            startup::measure("queued_at_starvation", output.depth() as u64);
            if starves.len() >= 3 || underruns - dry >= 3 {
                diagnostics::trigger(Fault::Starvation);
                starves.clear();
            }
            dry = underruns;
            startup::mark("sink_starved");
            control.state.lock().unwrap().phase = Phase::Buffering;
        }
        let prime = !output.headless() && (first || staged);
        if !std::mem::take(&mut staged) {
            input.clear();
            let _scope = trace.map(Trace::enter);
            input.extend(
                source
                    .by_ref()
                    .take(if first { prime_frames } else { FRAMES } * ch),
            );
        }
        if let Some(fault) = source.take_failure() {
            if control.state.lock().unwrap().pending_seek.is_some() {
                continue;
            }
            // The demuxer also returns a packet error when its byte source
            // stops at a refused range. Do not diagnose that as codec failure.
            let refused = match completion {
                media::Completion::Http(reader, _) => {
                    let reader = reader.lock().unwrap();
                    reader.failure.get() == Some(&std::io::ErrorKind::PermissionDenied)
                        && reader.denial().is_some()
                }
                _ => false,
            };
            startup::mark(if refused {
                "media_read_refused"
            } else {
                "decoder_packet_failure"
            });
            return Err(fault.into());
        }
        if input.is_empty() && resampler.delay() == 0 {
            if control.state.lock().unwrap().pending_seek.is_some() {
                continue;
            }
            if !submitted {
                return Err(PlaybackFault::PrematureEnd.into());
            }
            if control.gui {
                break;
            }
            // Keep the consumer enabled until the last partial block drains.
            if !wait_for_space(control, output, 1)? {
                continue;
            }
            clock.running.store(false, Release);
            startup::measure("underruns", clock.underruns.load(Relaxed));
            break;
        }
        if input.len() % ch != 0 || input.iter().any(|v| !v.is_finite()) {
            return Err("invalid PCM".into());
        }
        if !control.gui {
            for sample in &input {
                fingerprint =
                    (fingerprint ^ u64::from(sample.to_bits())).wrapping_mul(0x100000001b3);
            }
        }
        if first {
            startup::mark("decoded")
        }
        if let Some(op) = trace {
            op.mark("seek_decoded")
        }
        #[cfg(studio_frontend)]
        if !input.is_empty() {
            dsp.process(&mut input, ch, rate, profile);
        }
        let gain = control.volume.lock().unwrap().unwrap_or(1.);
        let step = f64::from(rate) * f64::from(speed) / f64::from(output.rate);
        let base = micros(count.saturating_sub(resampler.delay() * ch as u64));
        resampler.convert(&input, ch, step, gain, &mut converted);
        count += input.len() as u64;
        let span = micros(count.saturating_sub(resampler.delay() * ch as u64)) - base;
        let burst = if prime { 3 } else { 1 };
        for (i, batch) in converted.chunks(burst * FRAMES).enumerate() {
            let blocks = batch.len().div_ceil(FRAMES);
            if !wait_for_space(control, output, limit + 1 - blocks)? {
                continue 'produce;
            }
            let time = |n: usize| base + span * n as u64 / converted.len() as u64;
            let start = i * burst * FRAMES;
            let mut s = control.state.lock().unwrap();
            while s.paused && s.action == Action::Run && s.pending_seek.is_none() {
                s = control.changed.wait(s).unwrap();
            }
            if s.action != Action::Run {
                return Ok(None);
            }
            if s.pending_seek.is_some() {
                continue 'produce;
            }
            clock.paused.store(false, Release);
            s.decoded_ms = time(start + batch.len()) / 1000;
            s.phase = Phase::Playing;
            if let Some(op) = trace {
                op.mark(if rollback {
                    "rollback_submitted"
                } else {
                    "seek_submitted"
                })
            }
            if first {
                if let media::Completion::Http(source, _) = completion {
                    let locked = source.lock().unwrap();
                    startup::measure("body_bytes_at_first_pcm", locked.metrics().received_bytes);
                    startup::measure("media_bytes_total", locked.byte_len());
                }
                startup::mark("submitted")
            }
            for (j, frames) in batch.chunks(FRAMES).enumerate() {
                let at = start + j * FRAMES;
                let mut b = Block::new(epoch, time(at));
                b.len = frames.len();
                b.end_us = time(at + b.len);
                b.data[..b.len].copy_from_slice(frames);
                output.push_batch(b, j + 1 == blocks);
            }
            if first || trace.is_some() {
                trace
                    .unwrap_or_else(Trace::current)
                    .value("pcm_submitted_frames", batch.len() as u64);
            }
            submitted = true;
            if !output.headless()
                && let Some(owner) = pull_owner(first, trace)
            {
                if first && trace.is_some() {
                    startup::measure("startup_seek_op", owner.id());
                }
                pull = Some(owner);
            }
            if let Some(op) = trace.take()
                && output.headless()
            {
                let _scope = op.enter();
                let us = clock.position(epoch).ok_or("missing consumer timestamp")?;
                startup::measure("pcm_epoch", epoch);
                startup::measure("pcm_end_us", us);
                op.mark(if rollback {
                    "rollback_pull"
                } else {
                    "seek_mixer_pull"
                })
            }
            if first {
                first = false;
                if let media::Completion::Http(source, _) = completion {
                    source.lock().unwrap().stream();
                }
                if output.headless() {
                    startup::mark("first_mixer_pull")
                }
                if control.gui {
                    veloce::startup::stderr_line(format_args!(
                        "audio_decoder_first_pcm_ms={}",
                        started.elapsed().as_millis()
                    ));
                }
                control.emit(
                    "session_first_pcm=pass".into(),
                    json!({"event":"first_pcm","track":s.track,"rate":rate,"channels":channels}),
                );
            }
        }
        if micros(count) >= next_sample {
            next_sample = micros(count) + 1_000_000;
            startup::measure("recording", recording);
            let now = startup::micros();
            if now >= next_context {
                next_context = now + 15_000_000;
                startup::measure("duration_ms", duration.unwrap_or_default());
                startup::measure("output_rate", output.rate.into());
                startup::measure("source_rate", rate.into());
                startup::measure("channels", channels.into());
                startup::mark(match hint {
                    Some("webm") => "webm_opus",
                    Some("m4a") => "mp4_aac",
                    _ => "native_media",
                });
                #[cfg(studio_frontend)]
                {
                    last_profile = None;
                }
            }
            startup::measure("last_seek_op", last_request);
            startup::measure("epoch", epoch);
            startup::measure("pcm_blocks", output.depth() as u64);
            startup::measure("decoded_ms", micros(count) / 1000);
            if let Some(us) = clock.position(epoch) {
                startup::measure("consumed_ms", us / 1000);
            }
        }
        progress(micros(count) / 1000, duration);
        if output.headless() && !control.accelerated {
            // Relative sleeps accumulate the host timer's rounding on every block.
            // Carry small scheduling errors forward, but never catch up a long stall.
            let now = Instant::now();
            let at = deadline
                .filter(|&t| now.saturating_duration_since(t) <= Duration::from_millis(40))
                .unwrap_or(now);
            let mut due = at + Duration::from_secs_f64(span as f64 / 1e6 / f64::from(speed));
            if !control.wait_playback(&mut due) {
                return Ok(None);
            }
            deadline = Some(due);
        }
    }
    Ok(Some(Decoded {
        seconds: count as f64 / per_sec as f64,
        samples: count,
        fingerprint,
        declared_duration,
    }))
}
