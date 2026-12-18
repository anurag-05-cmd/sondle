#[path = "sinc.rs"]
mod sinc;
/// Continuous fractional source phase across block boundaries. Reset on seek.
#[derive(Default)]
pub struct Resampler {
    filter: Option<sinc::Sinc>,
    previous: Option<[f32; 2]>,
    next: f64,
    pub gain: f32,
}
impl Resampler {
    pub fn delay(&self) -> u64 {
        self.filter.as_ref().map_or(0, sinc::Sinc::delay)
    }
    pub fn convert(
        &mut self,
        src: &[f32],
        ch: usize,
        step: f64,
        gain: f32,
        out: &mut Vec<[f32; 2]>,
    ) {
        out.clear();
        let hq = ch <= 2 && step == 147. / 160.;
        if hq && !src.is_empty() {
            for s in src.chunks_exact(ch) {
                let frame = [s[0], s[ch - 1]];
                self.filter
                    .get_or_insert_with(|| sinc::Sinc::new(frame))
                    .feed(frame, out);
                self.previous = Some(frame);
            }
        } else if let Some(filter) = self.filter.take() {
            filter.finish(out);
            self.next = 0.;
        }
        for frame in out.iter_mut() {
            self.gain += (gain - self.gain) * 0.01;
            if (gain - self.gain).abs() < 1e-5 {
                self.gain = gain
            }
            for x in frame {
                *x = (*x * self.gain).clamp(-1., 1.)
            }
        }
        if !hq {
            self.linear(src, ch, step, gain, out);
        }
    }
    fn linear(&mut self, src: &[f32], ch: usize, step: f64, gain: f32, out: &mut Vec<[f32; 2]>) {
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

#[test]
fn rational_phase_is_continuous_and_flushes_once() {
    fn render(chunk: usize) -> Vec<[f32; 2]> {
        let mut r = Resampler {
            gain: 1.,
            ..Default::default()
        };
        let wave: Vec<_> = (0..44100).map(|i| (i as f32 * 0.3).sin()).collect();
        let mut buf = Vec::with_capacity(1200);
        let mut out = vec![];
        for input in wave.chunks(chunk).chain([&[][..]]) {
            r.convert(input, 1, 147. / 160., 1., &mut buf);
            assert_eq!(buf.capacity(), 1200);
            out.extend_from_slice(&buf);
        }
        assert_eq!(r.delay(), 0);
        r.convert(&[], 1, 147. / 160., 1., &mut buf);
        assert!(buf.is_empty());
        out
    }
    let a = render(512);
    assert_eq!(a.len(), 48000);
    assert!(a.iter().all(|v| v[0] == v[1] && v[0].abs() <= 1.));
    assert_eq!(a, render(37));
}
