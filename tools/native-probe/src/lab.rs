//! No external connections. A deterministic, keep-alive HTTP/1.1 origin for
//! the production recording parser, playback opener, scheduler and reader.
use super::*;
use std::{
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread,
};
const SIZE: u64 = 1_192_138;
const DATE: &str = "Thu, 01 Jan 1970 00:00:01 GMT";

#[derive(Default)]
struct Stats {
    stop: AtomicBool,
    release: AtomicBool,
    connections: AtomicUsize,
    requests: AtomicUsize,
    small: AtomicUsize,
    large: AtomicUsize,
}
fn direct() -> bool {
    std::env::var_os("SONDLE_PROBE_DIRECT").is_some()
}
fn expected_prefix() -> u64 {
    if direct() { 65536 } else { 40960 }
}

struct Origin {
    url: String,
    stats: Arc<Stats>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Origin {
    fn drop(&mut self) {
        self.stats.stop.store(true, Relaxed);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn serve(socket: TcpStream, stats: &Stats, case: &str) -> io::Result<()> {
    // Windows accepted sockets inherit FIONBIO from the listening socket.
    // An idle keep-alive connection must sleep on the read, never spin.
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.set_nodelay(true)?;
    let mut input = BufReader::new(socket);
    let mut head = Vec::with_capacity(1024);
    while !stats.stop.load(Relaxed) {
        head.clear();
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8192 {
                return Ok(());
            }
            match input.by_ref().take(8192).read_until(b'\n', &mut head) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) && head.is_empty()
                        && !stats.stop.load(Relaxed) =>
                {
                    continue;
                }
                Ok(n) if n > 0 => (),
                _ => return Ok(()),
            }
        }
        let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
        let Some((a, b)) = text
            .lines()
            .find_map(|x| x.strip_prefix("range: bytes="))
            .and_then(|s| s.split_once('-'))
        else {
            return Ok(());
        };
        let (Ok(a), Ok(b)) = (a.parse::<u64>(), b.parse::<u64>()) else {
            return Ok(());
        };
        let b = b.min(SIZE - 1);
        if b < a || b - a >= 262144 {
            return Ok(());
        }
        let validator = if direct() { r#""fixture""# } else { DATE };
        if a > 0 && !text.contains(&format!("if-range: {validator}").to_ascii_lowercase()) {
            return Ok(());
        }
        let n = stats.requests.fetch_add(1, Relaxed);
        let out = input.get_mut();
        if n == 1 && matches!(case, "403" | "429" | "503") {
            write!(out, "HTTP/1.1 {case} Error\r\nContent-Length: 0\r\n\r\n")?;
            continue;
        }
        if n == 1 && case == "reset" {
            return Ok(());
        }
        let len = (b - a + 1) as usize;
        if len == 32768 {
            stats.small.fetch_add(1, Relaxed);
        }
        if len == 262144 {
            stats.large.fetch_add(1, Relaxed);
        }
        if case == "hold" {
            let start = Instant::now();
            while !stats.release.load(Relaxed) && start.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let delay = match case {
            "rtt" => 190,
            "jitter" => [5, 160, 20, 80][n % 4],
            "feedback" if n > 0 => 2200,
            "cancel" if n == 1 => 500,
            _ => 0,
        };
        thread::sleep(Duration::from_millis(delay));
        let returned = if n == 1 && case == "range" { a + 1 } else { a };
        let date = if n == 1 && case == "changed" {
            "Thu, 01 Jan 1970 00:00:02 GMT"
        } else {
            DATE
        };
        let etag = if !direct() {
            ""
        } else if n == 1 && case == "changed" {
            "ETag: \"changed\"\r\n"
        } else {
            "ETag: \"fixture\"\r\n"
        };
        let policy = if case == "feedback" {
            "no-store"
        } else {
            "private, max-age=120"
        };
        write!(
            out,
            "HTTP/1.1 206 Partial Content\r\nLast-Modified: {date}\r\n{etag}Cache-Control: {policy}\r\nContent-Range: bytes {returned}-{b}/{SIZE}\r\nContent-Length: {len}\r\n\r\n"
        )?;
        for start in (a..=b).step_by(8192) {
            if case == "bandwidth" {
                thread::sleep(Duration::from_millis(45))
            }
            let mut data = [0u8; 8192];
            let count = (b - start + 1).min(8192) as usize;
            for (j, v) in data[..count].iter_mut().enumerate() {
                *v = ((start + j as u64) % 251) as u8
            }
            out.write_all(&data[..count])?;
            if n == 1 && case == "short" {
                return Ok(());
            }
        }
    }
    Ok(())
}
impl Origin {
    fn new(case: &'static str) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let url = format!("http://{}/fixture", server.local_addr().unwrap());
        let stats = Arc::new(Stats::default());
        let s = stats.clone();
        let worker = thread::spawn(move || {
            while !s.stop.load(Relaxed) {
                if let Ok((socket, _)) = server.accept() {
                    s.connections.fetch_add(1, Relaxed);
                    let _ = serve(socket, &s, case);
                } else {
                    thread::sleep(Duration::from_millis(2))
                }
            }
        });
        Self {
            url,
            stats,
            worker: Some(worker),
        }
    }
    fn reader(&self, token: Cancellation, bitrate: u64) -> ResumableReader {
        if direct() {
            return ResumableReader::open(&self.url, token).expect("loopback public prefix");
        }
        let id = "AAAAAAAAAAA";
        let reply = json!({"playabilityStatus":{"status":"OK"},
        "videoDetails":{"videoId":id,"lengthSeconds":"75","title":"Fixture","author":"Fixture"},
        "streamingData":{"adaptiveFormats":[{"itag":140,"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":bitrate,
            "url":format!("https://fixture.googlevideo.com/videoplayback?itag=140&clen={SIZE}&lmt=1000000&expire=4102444800"),
            "contentLength":SIZE,"lastModified":1000000}]}});
        let mut recording = providers::youtube::parse_recording(id, &reply).unwrap();
        // Only the probe can substitute the in-process fixture listener.
        recording.ticket.url = self.url.clone();
        recording.ticket.ensure_fresh().unwrap();
        recording.open_playback(token).expect("loopback prefix")
    }
}
fn verify(r: &mut ResumableReader, at: u64, buf: &mut [u8]) -> io::Result<()> {
    r.read_exact(buf)?;
    assert!(
        buf.iter()
            .enumerate()
            .all(|(i, &b)| b == ((at + i as u64) % 251) as u8)
    );
    Ok(())
}
fn quiescent() {
    for _ in 0..100 {
        if transport::resource_counts() == (0, 0, 0) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(transport::resource_counts(), (0, 0, 0));
}
fn fault(case: &'static str) {
    let server = Origin::new(case);
    let token = Cancellation::default();
    let mut r = server.reader(token.clone(), 131072);
    assert_eq!(r.metrics().received_bytes, expected_prefix());
    let mut prefix = vec![0; expected_prefix() as usize];
    verify(&mut r, 0, &mut prefix).unwrap();
    let timer = Instant::now();
    let cancel = (case == "cancel").then(|| {
        token.set_background(true);
        let stats = server.stats.clone();
        thread::spawn(move || {
            let start = Instant::now();
            while stats.requests.load(Relaxed) < 2 && start.elapsed() < Duration::from_secs(2) {
                thread::sleep(Duration::from_millis(1))
            }
            token.cancel();
        })
    });
    let mut data = [254; 4096];
    let result = verify(&mut r, prefix.len() as u64, &mut data);
    let elapsed = timer.elapsed().as_micros();
    if let Some(task) = cancel {
        task.join().unwrap()
    }
    match case {
        "403" | "429" => {
            assert!(result.is_err());
            assert_eq!(
                r.denial(),
                Some(if case == "403" {
                    ProviderError::MediaForbidden
                } else {
                    ProviderError::RateLimited
                })
            );
            assert!(r.read(&mut data).is_err());
            assert!(!r.at_end());
            assert_eq!(server.stats.requests.load(Relaxed), 2);
        }
        "range" | "changed" => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData),
        "cancel" => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted),
        _ => {
            result.unwrap();
            assert_eq!(r.metrics().retries, 1);
            assert_eq!(r.metrics().verified_blocks, 2);
        }
    }
    if r.metrics().verified_blocks == 1 {
        assert_eq!(data, [254; 4096]);
    }
    println!(
        "{}",
        json!({"fixture":case,"us":elapsed,"requests":server.stats.requests.load(Relaxed),
        "retries":r.metrics().retries,"discarded":r.metrics().discarded_bytes,"verified":r.metrics().verified_blocks})
    );
    drop(r);
    quiescent();
}
fn drain(origin: &Origin, case: &str, iteration: u64) {
    let _scope = startup::Trace::start("fixture").enter();
    let t = Instant::now();
    let token = Cancellation::default();
    let mut r = origin.reader(token.clone(), 131072);
    let prefix = t.elapsed().as_micros();
    assert_eq!(r.metrics().received_bytes, expected_prefix());
    let mut buf = [0; 16384];
    verify(&mut r, 0, &mut buf[..8192]).unwrap();
    r.stream();
    let mut pos = 8192;
    let mut slowest = 0;
    while pos < SIZE {
        let count = (SIZE - pos).min(buf.len() as u64) as usize;
        let start = Instant::now();
        verify(&mut r, pos, &mut buf[..count]).unwrap();
        slowest = slowest.max(start.elapsed().as_micros());
        pos += count as u64;
    }
    assert!(r.at_end() && r.read(&mut buf).unwrap() == 0 && r.denial().is_none());
    assert_eq!(r.metrics().received_bytes, SIZE);
    let drain = t.elapsed().as_micros();
    let mut seeks = [0u128; 4];
    for (i, at) in [1064960, 0, 1064960, 278528].into_iter().enumerate() {
        let start = Instant::now();
        token.begin_seek();
        r.start_seek();
        r.seek(SeekFrom::Start(at)).unwrap();
        verify(&mut r, at, &mut buf).unwrap();
        seeks[i] = start.elapsed().as_micros();
        token.end_seek();
    }
    let metrics = r.metrics();
    assert!(metrics.cache_hits > 0);
    drop(r);
    quiescent();
    println!(
        "{}",
        json!({"fixture":case,"iteration":iteration,"prefix_us":prefix,"drain_us":drain,
        "max_read_us":slowest,"seek_us":seeks,"requests":metrics.requests,"bytes":metrics.received_bytes,
        "connections_total":origin.stats.connections.load(Relaxed),"resources":diagnostics::process_sample(),
        "queued_active_pages":transport::resource_counts(),"tasks":transport::runtime().unwrap().metrics().num_alive_tasks()})
    );
}
// Only the amount of prefix left when streaming starts changes. Pace at
// 16 KiB/s. Account for blocking at the input, without modelling any PCM.
fn feedback(initial: usize) {
    let server = Origin::new("feedback");
    let mut r = server.reader(Default::default(), 131072);
    let mut prefix = [0; 40960];
    verify(&mut r, 0, &mut prefix[..initial]).unwrap();
    let started = Instant::now();
    r.stream();
    verify(&mut r, initial as u64, &mut prefix[initial..]).unwrap();
    let mut pos = 40960;
    let mut waits = Vec::new();
    let mut due = Duration::from_secs_f64((40960 - initial) as f64 / 16384.0);
    for _ in 0..7 {
        thread::sleep(due.saturating_sub(started.elapsed()));
        let t = Instant::now();
        verify(&mut r, pos, &mut prefix[..16384]).unwrap();
        waits.push(t.elapsed().as_millis());
        due = started.elapsed() + Duration::from_secs(1);
        pos += 16384;
    }
    let small = server.stats.small.load(Relaxed);
    println!(
        "{}",
        json!({"fixture":"feedback","initial_headroom_ms":(40960-initial)*1000/16384,
        "delay_ms":2200,"read_wait_ms":waits,"small_requests":small,
        "requests":server.stats.requests.load(Relaxed),"verified":r.metrics().verified_blocks})
    );
    assert!(r.denial().is_none());
    assert_eq!(
        small,
        usize::from(initial == 31752),
        "late 32 KiB responses should not repeat"
    );
    drop(r);
    quiescent();
}

// Two background transfers occupy both background permits. Another must
// queue while a foreground open can still complete. No timing race with a
// fixed sleep: hold the responses until the foreground result is verified.
fn priority() {
    let a = Origin::new("hold");
    let b = Origin::new("hold");
    let c = Origin::new("hold");
    let fg = Origin::new("normal");
    thread::scope(|scope| {
        let start = Instant::now();
        for (i, server) in [&a, &b, &c].into_iter().enumerate() {
            scope.spawn(move || {
                let token = Cancellation::default();
                token.set_background(true);
                let r = server.reader(token, 131072);
                assert_eq!(
                    r.metrics().received_bytes,
                    if direct() { 65536 } else { 16384 }
                );
            });
            while if i < 2 {
                server.stats.requests.load(Relaxed) == 0
            } else {
                transport::resource_counts().0 == 0
            } {
                assert!(start.elapsed() < Duration::from_secs(4));
                thread::sleep(Duration::from_millis(1));
            }
        }
        let r = fg.reader(Default::default(), 131072);
        assert_eq!(r.metrics().received_bytes, expected_prefix());
        assert_eq!(c.stats.requests.load(Relaxed), 0);
        for s in [&a, &b, &c] {
            s.stats.release.store(true, Relaxed);
        }
    });
    quiescent();
    println!(
        "{}",
        json!({"fixture":"priority","foreground_before_queued_background":true})
    );
}

pub fn run(case: &str, count: u64, seconds: u64) {
    if direct() {
        println!(
            "{}",
            json!({"scope":"public_ranges","backend":transport::direct_backend()})
        );
    }
    if case == "matrix" {
        priority();
        if !direct() {
            for initial in [31752, 4096] {
                feedback(initial);
            }
        }
        for name in [
            "403", "429", "range", "changed", "short", "reset", "503", "cancel",
        ] {
            fault(name)
        }
        for name in ["normal", "rtt", "bandwidth", "jitter"] {
            drain(&Origin::new(name), name, 1)
        }
    } else {
        let origin = Origin::new("normal");
        let start = Instant::now();
        for i in 1..=count {
            drain(&origin, "normal", i);
            if seconds > 0 {
                thread::sleep(
                    Duration::from_secs_f64((seconds * i) as f64 / count as f64)
                        .saturating_sub(start.elapsed()),
                )
            }
        }
    }
    println!(
        "{}",
        json!({"scope":"synthetic_transport_only","status":"PASS"})
    );
}
