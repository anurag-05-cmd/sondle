//! Optional positive control for the generic HTTPS path only. These public,
//! immutable speech samples are unrelated to the signed YouTube transport.
//! FSDD (Z. Jackson et al., CC BY-SA 4.0), openai/whisper (MIT). See report.
use super::*;
use std::io;

fn check(slot: u32, url: &str, magic: &[u8]) -> io::Result<()> {
    let _scope = startup::Trace::start("public_speech").enter();
    let timer = Instant::now();
    let mut reader = ResumableReader::open(url, Default::default())?;
    let prefix = timer.elapsed().as_micros();
    let size = reader.byte_len();
    if !(1024..=4_194_304).contains(&size) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut head = [0; 4];
    reader.read_exact(&mut head)?;
    if head != magic {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut chunk = [0; 8192];
    let mut total = 4;
    while total < size {
        let len = chunk.len().min((size - total) as usize);
        reader.read_exact(&mut chunk[..len])?;
        total += len as u64;
    }
    if !reader.at_end() || reader.read(&mut head)? != 0 || reader.denial().is_some() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let elapsed = timer.elapsed().as_micros();
    let metrics = reader.metrics();
    println!(
        "{}",
        json!({"slot":slot,"prefix_us":prefix,"total_us":elapsed,"bytes":size,
        "received":metrics.received_bytes,"requests":metrics.requests,"blocks":metrics.verified_blocks,"retries":metrics.retries})
    );
    Ok(())
}
pub fn run() -> io::Result<()> {
    check(
        0,
        "https://raw.githubusercontent.com/openai/whisper/86098128c0b4f24f0e2aa2994de830614b474227/tests/jfk.flac",
        b"fLaC",
    )?;
    for i in 0..20 {
        std::thread::sleep(Duration::from_secs(1));
        let url = format!(
            "https://raw.githubusercontent.com/Jakobovski/free-spoken-digit-dataset/26eb9aaf76e81b692f806f9140c2d2777410d7a1/recordings/{}_jackson_{}.wav",
            i % 10,
            i / 10
        );
        check(i + 1, &url, b"RIFF")?;
    }
    Ok(())
}
