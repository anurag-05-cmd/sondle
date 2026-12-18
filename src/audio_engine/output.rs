use super::pcm::{self, Block, Clock};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::*},
};

pub struct Output {
    _stream: Option<cpal::Stream>,
    soft: Option<pcm::Reader>,
    proof: Option<(u64, u64)>,
    tx: rtrb::Producer<Block>,
    pub clock: Arc<Clock>,
    pub rate: u32,
    lost: Arc<AtomicBool>,
}

impl Output {
    pub fn new(
        clock: Arc<Clock>,
        headless: bool,
        name: &str,
        lost: Arc<AtomicBool>,
    ) -> crate::Result<Self> {
        if headless {
            let (tx, rx) = pcm::ring(clock.clone());
            return Ok(Self {
                _stream: None,
                soft: Some(rx),
                proof: std::env::var_os("SONDLE_PCM_PROOF").map(|_| (0, 0xcbf29ce484222325)),
                tx,
                clock,
                rate: 48000,
                lost,
            });
        }
        let host = cpal::default_host();
        let preferred = if name.is_empty() {
            None
        } else {
            host.output_devices()
                .ok()
                .and_then(|mut ds| ds.find(|d| d.name().is_ok_and(|n| n == name)))
        };
        for device in preferred.into_iter().chain(host.default_output_device()) {
            let Ok(format) = device.default_output_config() else {
                continue;
            };
            let config = format.config();
            if !(8000..=384000).contains(&config.sample_rate.0) || config.channels == 0 {
                continue;
            }
            let (tx, rx) = pcm::ring(clock.clone());
            let result = match format.sample_format() {
                cpal::SampleFormat::F32 => stream::<f32>(&device, &config, rx, lost.clone()),
                cpal::SampleFormat::I16 => stream::<i16>(&device, &config, rx, lost.clone()),
                cpal::SampleFormat::U16 => stream::<u16>(&device, &config, rx, lost.clone()),
                cpal::SampleFormat::I32 => stream::<i32>(&device, &config, rx, lost.clone()),
                _ => continue,
            };
            if let Ok(s) = result
                && s.play().is_ok()
            {
                return Ok(Self {
                    _stream: Some(s),
                    soft: None,
                    proof: None,
                    tx,
                    clock,
                    rate: config.sample_rate.0,
                    lost,
                });
            }
        }
        Err(cpal::DefaultStreamConfigError::DeviceNotAvailable.into())
    }
    pub fn headless(&self) -> bool {
        self.soft.is_some()
    }
    pub fn check(&self) -> crate::Result<()> {
        if self.lost.load(Acquire) {
            veloce::startup::mark("device_invalidated");
            return Err(cpal::DefaultStreamConfigError::DeviceNotAvailable.into());
        }
        Ok(())
    }
    pub fn depth(&self) -> usize {
        self.clock.queued.load(Acquire) as usize
    }
    pub fn push(&mut self, b: Block) {
        let n = b.len;
        self.clock.queued.fetch_add(1, Release);
        // Capacity checked before producing. The consumer can only free space.
        assert!(self.tx.push(b).is_ok());
        self.clock.running.store(true, Release);
        if let Some(reader) = &mut self.soft {
            let got = if let Some((frames, hash)) = &mut self.proof {
                reader.render(n, |_, samples| {
                    *frames += 1;
                    for x in samples {
                        *hash = (*hash ^ u64::from(x.to_bits())).wrapping_mul(0x100000001b3);
                    }
                })
            } else {
                reader.render(n, |_, _| {})
            };
            debug_assert_eq!(got, n);
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if let Some((frames, hash)) = self.proof {
            veloce::startup::stderr_line(format_args!("consumer_proof={frames},{hash}"));
        }
    }
}
fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut rx: pcm::Reader,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let channels = config.channels as usize;
    device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            out.fill(T::EQUILIBRIUM);
            rx.render(out.len() / channels, |i, [l, r]| {
                let p = i * channels;
                if channels == 1 {
                    out[p] = T::from_sample((l + r) * 0.5)
                } else {
                    out[p] = T::from_sample(l);
                    out[p + 1] = T::from_sample(r);
                }
            });
        },
        move |_| lost.store(true, Release),
        None,
    )
}

/// Continuous fractional source phase across block boundaries. Reset on seek.
#[derive(Default)]
pub struct Resampler {
    previous: Option<[f32; 2]>,
    next: f64,
    pub gain: f32,
}
impl Resampler {
    pub fn convert(
        &mut self,
        src: &[f32],
        ch: usize,
        step: f64,
        gain: f32,
        out: &mut Vec<[f32; 2]>,
    ) {
        out.clear();
        for s in src.chunks_exact(ch) {
            let mut curr = [s[0], s[1.min(ch - 1)]];
            if ch > 2 {
                for (i, &sample) in s.iter().enumerate().skip(2) {
                    if i == 2 {
                        curr[0] += sample * 0.707;
                        curr[1] += sample * 0.707
                    } else if i != 3 {
                        curr[i % 2] += sample * 0.5
                    }
                }
            }
            let prev = self.previous.replace(curr).unwrap_or(curr);
            while self.next <= 0. {
                let a = (1. + self.next) as f32;
                self.gain += (gain - self.gain) * 0.01;
                if (gain - self.gain).abs() < 1e-5 {
                    self.gain = gain
                }
                out.push(std::array::from_fn(|i| {
                    ((prev[i] + (curr[i] - prev[i]) * a) * self.gain).clamp(-1., 1.)
                }));
                self.next += step;
            }
            self.next -= 1.;
        }
    }
}
