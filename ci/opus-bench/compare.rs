//! Generate one deterministic VBR corpus, then measure each release binary separately.
use std::{io::Write, time::Instant};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};
fn cpu() -> f64 {
    let [mut a, mut b, mut k, mut u] = [FILETIME::default(); 4];
    unsafe {
        assert_ne!(
            GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u),
            0
        )
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) + t.dwLowDateTime as u64;
    (ticks(k) + ticks(u)) as f64 / 10000.
}
#[cfg(feature = "native")]
fn generate() {
    let mut enc =
        opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::Audio).unwrap();
    let mut seed = 42u32;
    let mut out = std::fs::File::create("packets.bin").unwrap();
    for i in 0..1500 {
        let pcm: [f32; 1920] = std::array::from_fn(|j| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let t = (i * 960 + j / 2) as f64 / 48000.;
            let f = if j % 2 == 0 { 440. } else { 391. };
            (0.4 * (std::f64::consts::TAU * f * t + 3. * (11. * t).sin()).sin()) as f32
                + 0.1 * ((seed as i32) as f32 / 2147483648.)
        });
        let mut data = [0; 4096];
        let n = enc.encode_float(&pcm, &mut data).unwrap();
        out.write_all(&(n as u16).to_le_bytes()).unwrap();
        out.write_all(&data[..n]).unwrap();
    }
}
fn main() {
    #[cfg(feature = "native")]
    if std::env::args().nth(1).as_deref() == Some("generate") {
        return generate();
    }
    let bytes = std::fs::read("packets.bin").unwrap();
    let mut data = &bytes[..];
    let mut packets = Vec::new();
    while !data.is_empty() {
        let n = u16::from_le_bytes([data[0], data[1]]) as usize;
        packets.push(&data[2..2 + n]);
        data = &data[2 + n..];
    }
    assert_eq!(packets.len(), 1500);
    #[cfg(feature = "native")]
    let make = || opus::Decoder::new(48000, opus::Channels::Stereo).unwrap();
    #[cfg(feature = "rust")]
    let make = || opus_decoder::OpusDecoder::new(48000, 2).unwrap();
    let mut d = make();
    let mut pcm = [0.; 11520];
    let mut peak = 0f32;
    let before = cpu();
    for packet in packets.iter().cycle().take(9000) {
        let n = d.decode_float(packet, &mut pcm, false).unwrap();
        assert_eq!(n, 960);
        for &x in &pcm[..1920] {
            assert!(x.is_finite());
            peak = peak.max(x.abs());
        }
    }
    let ms = (cpu() - before) / 180.;
    let mut times = vec![];
    for i in 0..200 {
        let start = Instant::now();
        #[cfg(feature = "native")]
        d.reset_state().unwrap();
        #[cfg(feature = "rust")]
        d.reset();
        for packet in &packets[i * 7..i * 7 + 5] {
            assert_eq!(d.decode_float(packet, &mut pcm, false).unwrap(), 960);
        }
        times.push(start.elapsed().as_micros());
    }
    times.sort();
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        assert_ne!(
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut m).cast(),
                std::mem::size_of_val(&m) as u32
            ),
            0
        )
    }
    let size = std::env::current_exe().unwrap().metadata().unwrap().len();
    println!(
        "cpu_ms_s={ms:.4} core_pct={:.4} private={} peak_ws={} binary={} seek_us={}/{}/{} peak={peak}",
        ms / 10.,
        m.PrivateUsage,
        m.PeakWorkingSetSize,
        size,
        times[99],
        times[189],
        times[197]
    );
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(std::env::args().nth(1).unwrap()).unwrap());
    let mut d = make();
    for packet in packets {
        d.decode_float(packet, &mut pcm, false).unwrap();
        for &x in &pcm[..1920] {
            out.write_all(&x.to_le_bytes()).unwrap()
        }
    }
}
