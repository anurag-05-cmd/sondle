//! Studio DSP on decoded, interleaved PCM. Filter state lives on the decode worker.
//! No allocations, locks, or coefficient calculations inside the sample loop.
use serde::{Deserialize, Serialize};

const HZ: [f32; 10] = [
    31., 63., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];
pub const PRESETS: [[i8; 10]; 7] = [
    [0; 10],
    [5, 5, 4, 2, 0, 0, 0, 0, 0, 0],
    [-3, -2, -1, 0, 2, 3, 3, 2, 0, -1],
    [2, 2, 1, 0, -1, -1, 0, 1, 2, 2],
    [3, 3, 2, 0, -1, 0, 2, 3, 3, 2],
    [2, 1, 0, 1, 1, 0, 1, 2, 1, 1],
    [4, 3, 1, -1, -2, 0, 1, 2, 3, 3],
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub bands: [i8; 10],
    pub preamp: i8,
    pub balance: i8,
    pub mono: bool,
    pub limiter: bool,
    pub normalize: bool,
    pub speed: u8,
    pub buffer: u8,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            bands: PRESETS[0],
            preamp: 0,
            balance: 0,
            mono: false,
            limiter: false,
            normalize: false,
            speed: 100,
            buffer: 1,
        }
    }
}
impl Profile {
    pub fn bounded(mut self) -> Self {
        self.bands = self.bands.map(|b| b.clamp(-12, 12));
        self.preamp = self.preamp.clamp(-18, 6);
        self.balance = self.balance.clamp(-100, 100);
        self.speed = self.speed.clamp(50, 200);
        self.buffer = self.buffer.min(2);
        self
    }
    pub fn speed(&self) -> f32 {
        f32::from(self.speed) / 100.
    }
    pub fn blocks(&self) -> usize {
        [2, 4, 8][self.buffer as usize]
    }
}
#[derive(Default, Clone, Copy)]
struct Filter {
    b0: f32,
    b1: f32,
    b2: f32,
    a2: f32,
    z1: [f32; 8],
    z2: [f32; 8],
}
impl Filter {
    // Constant-Q peaking EQ, one octave per band. a1 and b1 are equal.
    fn peak(rate: u32, hz: f32, db: i8) -> Self {
        let omega = std::f32::consts::TAU * hz / rate as f32;
        let a = 10f32.powf(f32::from(db) / 40.);
        let alpha = omega.sin() / (2. * std::f32::consts::SQRT_2);
        let a0 = 1. + alpha / a;
        Self {
            b0: (1. + alpha * a) / a0,
            b1: -2. * omega.cos() / a0,
            b2: (1. - alpha * a) / a0,
            a2: (1. - alpha / a) / a0,
            ..Default::default()
        }
    }
    #[inline]
    fn sample(&mut self, x: f32, c: usize) -> f32 {
        let y = self.b0 * x + self.z1[c];
        self.z1[c] = self.b1 * (x - y) + self.z2[c];
        self.z2[c] = self.b2 * x - self.a2 * y;
        y
    }
}
pub struct Processor {
    previous: Profile,
    filters: [Filter; 10],
    count: usize,
    gain: f32,
    level: f32,
    envelope: f32,
    release: f32,
}
impl Processor {
    pub fn new(rate: u32) -> Self {
        Self {
            previous: Profile::default(),
            filters: [Filter::default(); 10],
            count: 0,
            gain: 1.,
            level: 1.,
            envelope: 1.,
            release: 1. - (-1. / (rate as f32 * 0.15)).exp(),
        }
    }
    pub fn process(&mut self, data: &mut [f32], channels: usize, rate: u32, p: Profile) {
        if p != self.previous {
            if p.bands != self.previous.bands {
                self.count = 0;
                for (hz, db) in HZ.into_iter().zip(p.bands) {
                    if db != 0 && hz < rate as f32 * 0.49 {
                        self.filters[self.count] = Filter::peak(rate, hz, db);
                        self.count += 1;
                    }
                }
            }
            self.gain = 10f32.powf(f32::from(p.preamp) / 20.);
            if !p.normalize {
                self.level = 1.
            }
            if !p.limiter {
                self.envelope = 1.
            }
            self.previous = p;
        }
        if self.count == 0
            && self.gain == 1.
            && !p.mono
            && p.balance == 0
            && !p.limiter
            && !p.normalize
        {
            return;
        }
        // Downward-only RMS levelling. Silence is never amplified. This is
        // not an integrated LUFS measurement or an estimate of ReplayGain.
        let target = if p.normalize && !data.is_empty() {
            let rms = (data.iter().map(|s| s * s).sum::<f32>() / data.len() as f32).sqrt();
            (0.126 / rms.max(0.126)).max(0.1)
        } else {
            1.
        };
        let slope =
            (target - self.level) / (rate as f32 * if target < self.level { 0.25 } else { 2. });
        let balance = f32::from(p.balance) / 100.;
        let left = 1. - balance.max(0.);
        let right = 1. + balance.min(0.);
        for frame in data.chunks_exact_mut(channels) {
            if channels == 2 {
                if p.mono {
                    let mono = 0.5 * (frame[0] + frame[1]);
                    frame.fill(mono);
                }
                frame[0] *= left;
                frame[1] *= right;
            }
            self.level = if slope >= 0. {
                (self.level + slope).min(target)
            } else {
                (self.level + slope).max(target)
            };
            let mut peak = 0.0_f32;
            for (c, x) in frame.iter_mut().enumerate() {
                *x *= self.gain * self.level;
                for filter in &mut self.filters[..self.count] {
                    *x = filter.sample(*x, c);
                }
                peak = peak.max(x.abs());
            }
            if p.limiter {
                // Link channels, instant attack, 150 ms release. No lookahead.
                self.envelope = (self.envelope + (1. - self.envelope) * self.release)
                    .min(0.985 / peak.max(0.985));
            }
            for x in frame {
                *x = (*x * self.envelope).clamp(-1., 1.);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_path_is_bit_exact_and_mono_is_symmetric() {
        let mut dsp = Processor::new(48000);
        let mut data = [0.5, 0.25, -0.8, 0.8];
        let copy = data;
        dsp.process(&mut data, 2, 48000, Profile::default());
        assert_eq!(data, copy);
        dsp.process(
            &mut data,
            2,
            48000,
            Profile {
                mono: true,
                ..Default::default()
            },
        );
        assert_eq!(data, [0.375, 0.375, 0., 0.]);
        dsp.process(
            &mut data,
            2,
            48000,
            Profile {
                balance: -100,
                ..Default::default()
            },
        );
        assert_eq!(data, [0.375, 0., 0., 0.]);
    }
    #[test]
    fn boost_is_tuned_and_never_bleeds_across_channels() {
        let mut data: Vec<_> = (0..4800)
            .flat_map(|n| [0.1 * (std::f32::consts::TAU * n as f32 / 48.).sin(), 0.])
            .collect();
        let mut bands = [0; 10];
        bands[5] = 6;
        Processor::new(48000).process(
            &mut data,
            2,
            48000,
            Profile {
                bands,
                ..Default::default()
            },
        );
        let max = data[4800..].iter().copied().fold(0.0_f32, f32::max);
        assert!((0.198..0.201).contains(&max));
        assert!(data.iter().skip(1).step_by(2).all(|x| *x == 0.));
    }
    #[test]
    fn limiter_and_nyquist_guard() {
        for rate in [8000, 44100, 192000] {
            let mut data = vec![1.; rate as usize];
            let mut dsp = Processor::new(rate);
            dsp.process(
                &mut data,
                1,
                rate,
                Profile {
                    bands: [12; 10],
                    preamp: 6,
                    limiter: true,
                    ..Default::default()
                },
            );
            assert!(data.iter().all(|x| x.is_finite() && x.abs() < 0.986));
        }
    }
}
