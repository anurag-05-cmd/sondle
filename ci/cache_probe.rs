//! Standalone allocation experiment. Compile with rustc -O --edition 2024.
#![allow(dead_code)]
mod startup {
    pub fn mark(_: &str) {}
    pub fn measure(_: &str, _: u64) {}
}
#[path = "../src/audio_engine/cache.rs"]
mod cache;

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    let mut cache = cache::Cache::default();
    const PAGE: usize = 32768;
    let mut out = [0; PAGE];
    for n in [0, 2, 64, 120, 154] {
        if n == 2 && mode == "hybrid" {
            cache.init(154 * PAGE as u64);
        }
        for i in 0..n {
            let at = i * PAGE as u64;
            cache.put(at, &[i as u8; PAGE], at);
        }
        let now = std::time::Instant::now();
        let mut hits = 0;
        for i in (0..n).cycle().take(4000) {
            if cache.get(i * PAGE as u64, std::hint::black_box(&mut out)) != 0 {
                hits += 1;
                assert_eq!(out[0], i as u8);
            }
        }
        println!("{n} {hits} {}", now.elapsed().as_micros());
        std::io::stdin().read_line(&mut String::new()).unwrap();
    }
}
