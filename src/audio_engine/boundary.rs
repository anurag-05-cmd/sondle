//! Producer-side transition. The consumer owns only the atomic boundary.
//! Retain the decoder, DSP and fractional phase after the prequeued prefix.
use super::*;

pub(crate) struct Lead {
    pub(super) count: u64,
    pub(super) resampler: Resampler,
    #[cfg(studio_frontend)]
    pub(super) dsp: dsp::Processor,
}

fn render_prefix(
    source: &mut PlaybackDecoder,
    control: &Control,
    output: &Output,
) -> Option<(Lead, Vec<[f32; 2]>, u64)> {
    let rate = source.sample_rate();
    let channels = usize::from(source.channels());
    if !(8000..=192000).contains(&rate) || !(1..=8).contains(&channels) {
        return None;
    }
    #[cfg(studio_frontend)]
    let profile = *control.audio.lock().unwrap();
    #[cfg(studio_frontend)]
    let speed = profile.speed();
    #[cfg(not(studio_frontend))]
    let speed = 1f32;
    let step = f64::from(rate) * f64::from(speed) / f64::from(output.rate);
    // At most six output blocks. Short prefixes fall back to normal opening.
    let frames = ((FRAMES as f64 * 5. * step).floor() as usize).clamp(1, 3072);
    let count = frames * channels;
    #[cfg_attr(not(studio_frontend), allow(unused_mut))]
    let mut input: Vec<_> = source.by_ref().take(count).collect();
    if input.len() != count
        || input.iter().any(|x| !x.is_finite())
        || source.take_failure().is_some()
    {
        return None;
    }
    let gain = control.volume.lock().unwrap().unwrap_or(1.);
    let mut resampler = Resampler::default();
    resampler.gain = gain;
    #[cfg(studio_frontend)]
    let mut dsp = dsp::Processor::new(rate);
    #[cfg(studio_frontend)]
    dsp.process(&mut input, channels, rate, profile);
    let mut converted = Vec::with_capacity(6 * FRAMES);
    resampler.convert(&input, channels, step, gain, &mut converted);
    let audible = frames as u64 - resampler.delay();
    Some((
        Lead {
            count: count as u64,
            resampler,
            #[cfg(studio_frontend)]
            dsp,
        },
        converted,
        audible * 1_000_000 / u64::from(rate),
    ))
}

pub(crate) fn finish_queue(
    control: &Control,
    output: &mut Output,
    queue: &Mutex<LiveQueue>,
    lookahead: &mut Lookahead,
) -> crate::Result<()> {
    if let Some(job) = lookahead.native.as_mut()
        && let Some(Ok(seed)) = job.seed.as_mut()
        && matches!(seed.input, Input::Ready(_, None))
        && seed.fresh(&job.entry)
        && job.started.elapsed() < Duration::from_secs(900)
        && !job.stop.constrained()
    {
        let Input::Ready(source, _) = &mut seed.input else {
            unreachable!()
        };
        if let media::Completion::Http(r, _) = &seed.completion {
            r.lock().unwrap().prefix_only(true)
        }
        let prefix = render_prefix(source, control, output);
        if let media::Completion::Http(r, _) = &seed.completion {
            r.lock().unwrap().prefix_only(false)
        }
        if let Some((resume, samples, span)) = prefix
            && !samples.is_empty()
            && wait_for_space(
                control,
                output,
                pcm::CAPACITY - samples.len().div_ceil(FRAMES) + 1,
            )?
            && seed.fresh(&job.entry)
        {
            let mut q = queue.lock().unwrap();
            let state = control.state.lock().unwrap();
            if state.action == Action::Run
                && state.pending_seek.is_none()
                && !state.paused
                && q.accepting
                && q.list.repeat != Repeat::One
                && q.list
                    .upcoming
                    .front()
                    .is_some_and(|i| i.entry == job.entry)
                && (!media::local_only() || matches!(job.entry, Entry::File(_)))
                && control.clock.arm(state.epoch)
            {
                let id = control.clock.reserve();
                q.boundary = Some(Boundary {
                    trace: Trace::current(),
                    old: state.epoch,
                    next: id,
                    cancel: job.stop.clone(),
                });
                let time = |n: usize| n as u64 * span / samples.len() as u64;
                startup::measure("boundary_queued", output.depth() as u64);
                for (i, frames) in samples.chunks(FRAMES).enumerate() {
                    let mut b = Block::new(id, time(i * FRAMES));
                    b.len = frames.len();
                    b.end_us = time(i * FRAMES + b.len);
                    b.data[..b.len].copy_from_slice(frames);
                    output.push(b);
                }
                drop(state);
                drop(q);
                while control.clock.armed() {
                    output.check()?;
                    let s = control.state.lock().unwrap();
                    if s.paused && control.clock.armed() {
                        drop(control.changed.wait(s).unwrap());
                    } else {
                        drop(
                            control
                                .changed
                                .wait_timeout(s, Duration::from_millis(2))
                                .unwrap(),
                        );
                    }
                }
                if control.clock.epoch.load(Acquire) == id {
                    let Input::Ready(_, lead) = &mut seed.input else {
                        unreachable!()
                    };
                    *lead = Some(Box::new(resume));
                    startup::mark("boundary_consumed");
                    return Ok(());
                }
                startup::mark("boundary_revoked");
            }
        }
        // Never promote a partially consumed, abandoned decoder.
        lookahead.native = None;
    }
    wait_for_space(control, output, 1)?;
    control.clock.running.store(false, Release);
    startup::measure("underruns", control.clock.underruns.load(Relaxed));
    Ok(())
}
