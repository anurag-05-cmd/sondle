//! rustc --edition 2024 -O ci/resample_probe.rs
include!("../src/audio_engine/resampler.rs");

fn main() {
    for hz in [1000., 10000., 18000.] {
        for hq in [false, true] {
            let wave = |t: f64| (t * hz * std::f64::consts::TAU).sin() * 0.7;
            let src: Vec<_> = (0..44100)
                .flat_map(|i| [wave(i as f64 / 44100.) as f32; 2])
                .collect();
            let mut out = Vec::with_capacity(48064);
            let mut tail = Vec::with_capacity(16);
            let start = std::time::Instant::now();
            for _ in 0..120 {
                let mut r = Resampler {
                    gain: 1.,
                    ..Default::default()
                };
                out.clear();
                if hq {
                    r.convert(std::hint::black_box(&src), 2, 147. / 160., 1., &mut out);
                    r.convert(&[], 2, 147. / 160., 1., &mut tail);
                    out.extend_from_slice(&tail);
                } else {
                    r.linear(std::hint::black_box(&src), 2, 147. / 160., 1., &mut out);
                }
                std::hint::black_box(&out);
            }
            let elapsed = start.elapsed().as_secs_f64() * 1000. / 120.;
            let mse = (32..47968)
                .map(|i| (wave(i as f64 / 48000.) - out[i][0] as f64).powi(2))
                .sum::<f64>()
                / 47936.;
            println!(
                "hz={hz} sinc={hq} ms_per_s={elapsed:.3} snr_db={:.2} frames={}",
                10. * (0.245 / mse).log10(),
                out.len()
            );
        }
    }
}
