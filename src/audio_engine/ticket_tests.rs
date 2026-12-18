//! Loopback only. Exercise pinned Last-Modified rather than the generic
//! direct HTTP ETag path, including actual 16 KiB and 256 KiB requests.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::Instant,
};

const STAMP: &str = "Thu, 06 Nov 2025 08:01:39 GMT";
const SIZE: u64 = 1_192_138;
const FRESH: &str = "private, max-age=3600, must-revalidate";
type Span = (u64, u64);

fn origin(
    policy: &'static str,
    fault: &'static str,
    requests: usize,
) -> (ResumableReader, thread::JoinHandle<Vec<Span>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/videoplayback", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let server = thread::spawn(move || {
        let mut spans = Vec::new();
        let start = Instant::now();
        while spans.len() < requests {
            let Ok((mut stream, _)) = listener.accept() else {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "missing transfer after {spans:?}"
                );
                thread::sleep(Duration::from_millis(2));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let lines = BufReader::new(&stream)
                .lines()
                .map(Result::unwrap)
                .take_while(|v| !v.is_empty())
                .map(|v| v.to_ascii_lowercase())
                .collect::<Vec<_>>();
            let (a, b) = lines
                .iter()
                .find_map(|v| v.strip_prefix("range: bytes="))
                .unwrap()
                .split_once('-')
                .unwrap();
            let (a, b) = (
                a.parse::<u64>().unwrap(),
                b.parse::<u64>().unwrap().min(SIZE - 1),
            );
            if spans.is_empty() {
                assert_eq!((a, b), (0, 16383));
            } else {
                assert!(lines.contains(&format!("if-range: {STAMP}").to_lowercase()));
            }
            spans.push((a, b));
            if spans.len() == 2 && matches!(fault, "403" | "429") {
                write!(
                    stream,
                    "HTTP/1.1 {fault} Refused\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                continue;
            }
            let stamp = if spans.len() == 2 && fault == "revision" {
                "Thu, 06 Nov 2025 08:01:40 GMT"
            } else {
                STAMP
            };
            let range = if spans.len() == 2 && fault == "malformed" {
                "invalid".to_owned()
            } else {
                format!("bytes {a}-{b}/{SIZE}")
            };
            let count = (b - a + 1) as usize;
            write!(stream,"HTTP/1.1 206 Partial Content\r\nLast-Modified: {stamp}\r\nCache-Control: {policy}\r\nContent-Range: {range}\r\nContent-Length: {count}\r\nConnection: close\r\n\r\n").unwrap();
            let _ = stream.write_all(&vec![(a % 251) as u8; count]);
        }
        spans
    });
    let reader = ResumableReader::open_with_headers(
        &url,
        Default::default(),
        Default::default(),
        Some((SIZE, STAMP.to_owned())),
        Default::default(),
    )
    .unwrap();
    (reader, server)
}

fn wait(job: &scheduler::Flight) {
    let now = Instant::now();
    while !job.ready() {
        assert!(now.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn signed_seek_keeps_active_lane_and_resumes_forward_only_after_commit() {
    for policy in [FRESH, "no-store", "no-cache"] {
        let (mut r, server) = origin(policy, "malformed", 4);
        r.read_exact(&mut [0]).unwrap();
        r.stream();
        wait(r.ahead.as_ref().unwrap());
        r.prepare_bytes(Some((57000, Some(809179))), true);
        assert!(r.warm.is_none());
        r.cancel.begin_seek();
        r.start_seek();
        r.seek(SeekFrom::Start(809179)).unwrap();
        let mut data = [0; 8];
        r.read_exact(&mut data).unwrap();
        assert_eq!(data, [(809179 % 251) as u8; 8]);
        assert!(r.ahead.is_none());
        r.cancel.end_seek();
        r.resume_after_seek();
        wait(r.ahead.as_ref().unwrap());
        assert_eq!(r.retain, policy == FRESH);
        assert_eq!(
            server.join().unwrap(),
            [
                (0, 16383),
                (16384, 278527),
                (809179, 874714),
                (874715, 1136858)
            ]
        );
        assert!(r.failure.get().is_none());
    }
}

#[test]
fn foreground_join_of_bad_prediction_fetches_clean_bytes_but_never_retries_refusals() {
    for fault in ["malformed", "revision", "403", "429"] {
        let recover = fault == "malformed";
        let (mut r, server) = origin(FRESH, fault, if recover { 3 } else { 2 });
        // Inject an already in-flight optional transfer even though new
        // native readers have prediction gated off.
        r.warm = Some(r.schedule(809179, false, true).unwrap());
        wait(r.warm.as_ref().unwrap());
        r.seek(SeekFrom::Start(809179)).unwrap();
        let mut data = [0; 4];
        if recover {
            r.read_exact(&mut data).unwrap();
            assert_eq!(data, [(809179 % 251) as u8; 4]);
            assert!(r.prediction_failed && r.failure.get().is_none());
        } else {
            assert!(r.read(&mut data).is_err());
            assert!(r.read(&mut data).is_err());
            assert_eq!(r.denial().is_some(), fault != "revision");
            assert!(r.failure.get().is_some());
        }
        assert_eq!(r.metrics.retries, 0);
        server.join().unwrap();
    }
}

#[test]
fn expiry_drops_old_bytes_and_only_fresh_responses_restart_history() {
    let (mut r, server) = origin(FRESH, "", 2);
    r.deadline = Some(Instant::now());
    r.start_seek();
    assert!(!r.retain && r.pending.get_ref().is_empty());
    r.rewind().unwrap();
    r.read_exact(&mut [0]).unwrap();
    assert!(r.promotable());
    assert_eq!(server.join().unwrap(), [(0, 16383), (0, 65535)]);
    r.disable_history();
    assert!(r.history_disabled && !r.promotable());
}

#[test]
fn renewal_does_not_clear_denial_or_install_a_superseded_ticket() {
    for refused in [false, true] {
        let (mut r, server) = origin(FRESH, "", 1);
        let original = r.url.clone();
        let denial = r.denial.clone();
        r.renew_ticket(1, move |token| {
            if refused {
                denial.set(ProviderError::MediaForbidden).unwrap()
            } else {
                token.interrupt_range();
            }
            Ok((
                reqwest::Url::parse("https://example.invalid/fixture").unwrap(),
                4_102_444_800,
                Default::default(),
            ))
        });
        r.start_seek();
        r.seek(SeekFrom::Start(809179)).unwrap();
        assert!(r.read(&mut [0]).is_err());
        assert_eq!(r.url, original);
        assert_eq!(r.denial().is_some(), refused);
        assert_eq!(r.failure.get().is_some(), refused);
        assert_eq!(r.metrics.requests, 1);
        server.join().unwrap();
    }
}

#[test]
fn signed_redirects_require_matching_identity_and_origin_policy() {
    let from = reqwest::Url::parse("https://a.googlevideo.com/videoplayback?id=fixture&itag=140&clen=1192138&lmt=123&expire=4102444800").unwrap();
    let next = from.as_str().replace("a.googlevideo", "b.googlevideo");
    let redirect = |s: &str| crate::providers::youtube::media_redirect(&from, s);
    assert!(redirect(&next).is_some());
    for bad in [
        from.to_string(),
        next.replace("https", "http"),
        next.replace("b.", "user@b."),
        next.replace(".com/", ".com.invalid/"),
        next.replace(".com/", ".com:8080/"),
        next.replace("123", "124"),
        next.replace("140", "141"),
        next.replace("fixture", "other"),
        next.replace("1192138", "1192139"),
        next.replace("4102444800", "4102444801"),
        format!("{next}&itag=140"),
        format!("{next}#other"),
    ] {
        assert!(redirect(&bad).is_none());
    }
}
