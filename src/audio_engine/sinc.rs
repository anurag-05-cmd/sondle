// 44.1 -> 48 kHz at 1x. Rational phase prevents cumulative rounding.
// Mirror the delay line to keep each convolution contiguous.
const HALF: usize = 12;
const TAPS: usize = 2 * HALF;
const PHASES: usize = 160;
type Bank = [[f32; TAPS]; PHASES];
fn window() -> &'static Bank {
    static BANK: std::sync::OnceLock<Bank> = std::sync::OnceLock::new();
    BANK.get_or_init(|| {
        let sinc = |x: f64| if x == 0. { 1. } else { x.sin() / x };
        std::array::from_fn(|p| {
            let taps: [f64; TAPS] = std::array::from_fn(|i| {
                let x = (i as f64 - (HALF - 1) as f64 - p as f64 / PHASES as f64)
                    * std::f64::consts::PI;
                sinc(x) * sinc(x / HALF as f64)
            });
            let norm: f64 = taps.iter().sum();
            taps.map(|w| (w / norm) as f32)
        })
    })
}
pub struct Sinc {
    history: [[f32; 2]; 2 * TAPS],
    cursor: usize,
    actual: u64,
    phase: u64,
}
impl Sinc {
    pub fn new(first: [f32; 2]) -> Self {
        Self {
            history: [first; 2 * TAPS],
            cursor: 0,
            actual: 0,
            phase: 0,
        }
    }
    pub fn delay(&self) -> u64 {
        self.actual.min(HALF as u64)
    }
    fn push(&mut self, frame: [f32; 2], limit: u64, out: &mut Vec<[f32; 2]>) {
        self.history[self.cursor] = frame;
        self.history[self.cursor + TAPS] = frame;
        self.cursor = (self.cursor + 1) % TAPS;
        while self.phase < limit {
            let taps = &window()[(self.phase % PHASES as u64) as usize];
            let mut sum = [0.; 2];
            for (f, &w) in self.history[self.cursor..self.cursor + TAPS]
                .iter()
                .zip(taps)
            {
                sum[0] += f[0] * w;
                sum[1] += f[1] * w;
            }
            out.push(sum);
            self.phase += 147;
        }
    }
    pub fn feed(&mut self, frame: [f32; 2], out: &mut Vec<[f32; 2]>) {
        self.actual += 1;
        self.push(
            frame,
            self.actual.saturating_sub(HALF as u64) * PHASES as u64,
            out,
        )
    }
    pub fn finish(mut self, out: &mut Vec<[f32; 2]>) {
        let last = self.history[self.cursor + TAPS - 1];
        for i in 1..=HALF {
            let ready = (self.actual + i as u64).saturating_sub(HALF as u64);
            let mut limit = ready * PHASES as u64;
            // Round the final duration to the nearest output sample.
            if i == HALF {
                limit = limit.saturating_sub(73)
            }
            self.push(last, limit, out);
        }
    }
}
