use super::*;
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

pub(super) fn play_track(
    control: &Control,
    reader: Box<dyn MediaInput>,
    byte_len: Option<u64>,
    hint: Option<&str>,
    completion: &media::Completion,
    output: &mut Output,
    mut progress: impl FnMut(u64, Option<u64>),
) -> crate::Result<Option<Decoded>> {
    let started = Instant::now();
    let clock = &control.clock;

    startup::mark("decoder_start");
    control.state.lock().unwrap().phase = Phase::Preparing;
    let mut source = PlaybackDecoder::open(reader, byte_len, hint, completion)?;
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
    let ch = channels as usize;
    let per_sec = u64::from(rate) * u64::from(channels);
    let micros = |count: u64| count.saturating_mul(1_000_000) / per_sec;
    let mut epoch = clock.epoch.load(Acquire);
    {
        let mut s = control.state.lock().unwrap();
        s.duration_ms = duration;
        s.indexed_ready = matches!(source, PlaybackDecoder::Indexed(_));
    }
    let mut input = Vec::with_capacity(FRAMES * ch);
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
    let mut trace = None;
    let mut pull = None;
    let mut deadline = None;
    let mut dry = clock.underruns.load(Relaxed);
    'produce: loop {
        if let Some(t) = pull
            && clock.position(epoch).is_some()
        {
            let t: Trace = t;
            t.mark("output_pull");
            pull = None;
        }
        if !control.wait_running() {
            return Ok(None);
        }
        output.check()?;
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
            if let media::Completion::Http(source, _) = completion {
                source.lock().unwrap().start_seek();
            }
            let target = duration.map_or(target, |d| target.min(d.saturating_sub(50)));
            let landed = match source.seek(target) {
                Ok(at) => at,
                Err(_) => {
                    let mut s = control.state.lock().unwrap();
                    if s.action != Action::Run {
                        return Ok(None);
                    }
                    if s.pending_seek.is_some() {
                        continue;
                    }
                    startup::mark("seek_failed");
                    s.seek_failed = true;
                    drop(s);
                    if let media::Completion::Http(r, _) = completion {
                        {
                            let mut r = r.lock().unwrap();
                            r.restore_after_timeout();
                            r.start_seek();
                        }
                    }
                    match source.seek(prior) {
                        Ok(at) => at,
                        Err(_) if control.state.lock().unwrap().pending_seek.is_some() => continue,
                        Err(_) => return Err(PlaybackFault::Seek.into()),
                    }
                }
            };
            let mut s = control.state.lock().unwrap();
            if s.pending_seek.is_some() || s.action != Action::Run {
                continue;
            }
            // seek() has already decoded the target packet and discarded preroll.
            epoch = clock.invalidate();
            clock.paused.store(s.paused, Release);
            s.epoch = epoch;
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
            startup::measure("landed_ms", landed);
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
        #[cfg(not(studio_frontend))]
        let (speed, limit) = (1.0f32, 20);
        if !wait_for_space(control, output, limit)? {
            continue;
        }
        let underruns = clock.underruns.load(Relaxed);
        if dry != underruns {
            dry = underruns;
            startup::mark("sink_starved");
            control.state.lock().unwrap().phase = Phase::Buffering;
        }
        input.clear();
        {
            let _scope = trace.map(Trace::enter);
            input.extend(source.by_ref().take(FRAMES * ch));
        }
        if let Some(fault) = source.take_failure() {
            if control.state.lock().unwrap().pending_seek.is_some() {
                continue;
            }
            return Err(fault.into());
        }
        if input.is_empty() {
            if control.state.lock().unwrap().pending_seek.is_some() {
                continue;
            }
            if !submitted {
                return Err(PlaybackFault::PrematureEnd.into());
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
        dsp.process(&mut input, ch, rate, profile);
        let gain = control.volume.lock().unwrap().unwrap_or(1.);
        let step = f64::from(rate) * f64::from(speed) / f64::from(output.rate);
        resampler.convert(&input, ch, step, gain, &mut converted);
        let base = micros(count);
        count += input.len() as u64;
        let span = micros(count) - base;
        for (i, frames) in converted.chunks(FRAMES).enumerate() {
            if !wait_for_space(control, output, limit)? {
                continue 'produce;
            }
            let time = |n: usize| base + span * n as u64 / converted.len() as u64;
            let mut b = Block::new(epoch, time(i * FRAMES));
            b.len = frames.len();
            b.end_us = time(i * FRAMES + b.len);
            b.data[..frames.len()].copy_from_slice(frames);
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
            s.decoded_ms = b.end_us / 1000;
            s.phase = Phase::Playing;
            if let Some(op) = trace {
                op.mark("seek_submitted")
            }
            if first {
                startup::mark("submitted")
            }
            output.push(b);
            submitted = true;
            if let Some(op) = trace.take() {
                if output.headless() {
                    let _scope = op.enter();
                    let us = clock.position(epoch).ok_or("missing consumer timestamp")?;
                    startup::measure("pcm_epoch", epoch);
                    startup::measure("pcm_end_us", us);
                    op.mark("seek_mixer_pull")
                } else {
                    pull = Some(op)
                }
            }
            if first {
                first = false;
                if let media::Completion::Http(source, _) = completion {
                    source.lock().unwrap().stream();
                }
                if output.headless() {
                    startup::mark("first_mixer_pull")
                } else {
                    pull = Some(Trace::current())
                }
                if control.gui {
                    eprintln!(
                        "audio_decoder_first_pcm_ms={}",
                        started.elapsed().as_millis()
                    );
                }
                control.emit(
                    "session_first_pcm=pass".into(),
                    json!({"event":"first_pcm","track":s.track,"rate":rate,"channels":channels}),
                );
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
