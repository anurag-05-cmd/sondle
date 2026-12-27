//! Streaming transport probe. No audio output, decode, profile or disk cache.
#![allow(dead_code)]
#[path = "../../../src/diagnostics.rs"]
mod diagnostics;
mod lab;
#[path = "../../../src/providers/mod.rs"]
mod providers;
mod speech;
#[path = "../../../src/startup.rs"]
mod startup;
#[allow(unused_imports)]
#[path = "../../../src/transport.rs"]
mod transport;

use providers::{ProviderError, youtube::LeanProvider};
use serde_json::json;
use std::{
    io::{Read, Seek, SeekFrom},
    process::ExitCode,
    time::{Duration, Instant},
};
use transport::{Cancellation, ResumableReader};

fn report(stage: &str, r: &ResumableReader, offset: u64, start: Instant) {
    let m = r.metrics();
    println!(
        "{}",
        json!({"step":stage,"offset":offset,"elapsed_us":start.elapsed().as_micros(),
        "bytes":m.received_bytes,"requests":m.requests,"verified":m.verified_blocks,
        "hits":m.cache_hits,"retries":m.retries,"denial":r.denial().map(|e|e.to_string())})
    );
}

fn transfer(provider: &mut LeanProvider, id: &str, mode: &str) -> Result<(), ProviderError> {
    let token = Cancellation::default();
    let open = Instant::now();
    let before = provider.metrics();
    let record = provider.recording(id, token.clone())?;
    record.ticket.ensure_fresh()?;
    let elapsed = open.elapsed().as_micros();
    println!(
        "{}",
        json!({"step":"resolved","us":elapsed,"requests":provider.metrics().0-before.0,
        "format":if record.webm {"opus"}else{"aac"},"bitrate":record.ticket.bitrate,
        "remaining_s":record.ticket.expires_at.map(|v|v.saturating_sub(std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs()))})
    );
    let mut r = record.open_playback(token.clone()).map_err(|e| {
        println!(
            "{}",
            json!({"step":"prefix_error","kind":format!("{:?}",e.kind())})
        );
        record
            .denial
            .get()
            .copied()
            .unwrap_or(ProviderError::InvalidResponse)
    })?;
    r.index_range = record.index;
    r.set_bitrate(record.ticket.bitrate);
    let len = r.byte_len();
    println!(
        "{}",
        json!({"step":"prefix","length":len,"us":open.elapsed().as_micros(),"bytes":r.metrics().received_bytes})
    );
    let mut buf = [0u8; 16384];
    let mut pos = 0;
    let mut read = |r: &mut ResumableReader, at: u64, amount: usize| {
        let t = Instant::now();
        match r.read_exact(&mut buf[..amount]) {
            Ok(()) => Ok(()),
            Err(e) => {
                report("read_error", r, at, t);
                println!("{}", json!({"kind":format!("{:?}", e.kind())}));
                Err(r.denial().unwrap_or(ProviderError::InvalidResponse))
            }
        }
    };
    if mode == "jump" {
        if len <= 1_064_960 + 16384 {
            return Err(ProviderError::InvalidInput);
        }
        for at in [1_064_960, 0, 1_064_960, 278528] {
            let t = Instant::now();
            token.begin_seek();
            r.start_seek();
            r.seek(SeekFrom::Start(at))
                .map_err(|_| ProviderError::InvalidResponse)?;
            read(&mut r, at, 16384)?;
            token.end_seek();
            r.resume_after_seek();
            report("jump", &r, at, t);
        }
        return Ok(());
    }
    r.stream();
    let t = Instant::now();
    let mut blocks = 0;
    while pos < len {
        let n = (len - pos).min(16384) as usize;
        read(&mut r, pos, n)?;
        pos += n as u64;
        if r.metrics().verified_blocks != blocks {
            blocks = r.metrics().verified_blocks;
            report("progress", &r, pos, t);
        }
        if mode == "paced" {
            let due = Duration::from_secs_f64(pos as f64 * 8.0 / record.ticket.bitrate as f64);
            std::thread::sleep(due.saturating_sub(t.elapsed()));
        } else {
            // Limit even the diagnostic drain to about 256 KiB/s.
            std::thread::sleep(Duration::from_millis(64));
        }
    }
    if !r.at_end() || r.read(&mut [0]).ok() != Some(0) || r.denial().is_some() {
        return Err(ProviderError::InvalidResponse);
    }
    report("eof", &r, pos, t);
    Ok(())
}

// Public-domain speech, not the private provider and not a playback test.
// Use a fixed, public reference so tickets cannot enter argv or a report.
fn public_reference() -> std::io::Result<()> {
    let _scope = startup::Trace::start("commons").enter();
    let start = Instant::now();
    let mut r = ResumableReader::open(
        "https://upload.wikimedia.org/wikipedia/commons/9/90/Eisenhower_farewell_address.ogg",
        Cancellation::default(),
    )?;
    report("prefix", &r, 0, start);
    let mut data = [0u8; 16384];
    let mut pos = 0;
    loop {
        let n = r.read(&mut data)?;
        if n == 0 {
            break;
        }
        if pos == 0 && !data[..n].starts_with(b"OggS") {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        pos += n as u64;
    }
    if pos != r.byte_len() || !r.at_end() || r.denial().is_some() {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    report("eof", &r, pos, start);
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    println!(
        "{}",
        json!({"revision":option_env!("GITHUB_SHA").unwrap_or("local"),"build":option_env!("GITHUB_RUN_ID").unwrap_or("local"),"mode":"compressed_only"})
    );
    let ids: Vec<_> = args.take(21).collect();
    if matches!(mode.as_str(), "commons" | "speech") && ids.is_empty() {
        let trial = if mode == "commons" {
            public_reference()
        } else {
            speech::run()
        };
        return match trial {
            Ok(()) => {
                println!(
                    "{}",
                    json!({"scope":"public_speech_transport_only","status":"PASS"})
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                let provider = e
                    .get_ref()
                    .and_then(|v| v.downcast_ref::<ProviderError>())
                    .map(|v| v.to_string());
                println!(
                    "{}",
                    json!({"scope":"public_speech_transport_only","status":"INCOMPLETE","kind":format!("{:?}",e.kind()),"provider":provider})
                );
                ExitCode::FAILURE
            }
        };
    }
    if mode == "matrix" && ids.is_empty() {
        lab::run("matrix", 0, 0);
        return ExitCode::SUCCESS;
    }
    if mode == "soak" && ids.len() == 2 {
        if let (Ok(count @ 1..=10000), Ok(seconds @ 0..=86400)) =
            (ids[0].parse::<u64>(), ids[1].parse::<u64>())
        {
            lab::run("soak", count, seconds);
            return ExitCode::SUCCESS;
        }
        return ExitCode::from(2);
    }
    if !matches!(mode.as_str(), "drain" | "paced" | "jump")
        || ids.is_empty()
        || ids.len() > 20
        || !ids.iter().all(|s| providers::catalog::valid_id(s))
    {
        eprintln!(
            "UNVERIFIED. Usage: sondle-native-probe matrix | commons | speech | soak <count> <seconds> | <paced|drain|jump> <authorized-video-id> [up to 19 more]"
        );
        return ExitCode::from(2);
    }
    let Ok(mut p) = LeanProvider::new() else {
        eprintln!("UNVERIFIED: runtime");
        return ExitCode::from(2);
    };
    for (i, id) in ids.iter().enumerate() {
        if i != 0 {
            std::thread::sleep(Duration::from_secs(2))
        }
        let _scope = startup::Trace::start("probe").enter();
        println!(
            "{}",
            json!({"slot":i+1,"mode":mode,"variant":option_env!("SONDLE_VARIANT").unwrap_or("current")})
        );
        if let Err(e) = transfer(&mut p, id, &mode) {
            println!("{}", json!({"status":"INCOMPLETE","error":e.to_string()}));
            return ExitCode::from(1);
        }
        println!(
            "{}",
            json!({"status":"PASS","scope":"compressed_reads_only"})
        );
    }
    ExitCode::SUCCESS
}
