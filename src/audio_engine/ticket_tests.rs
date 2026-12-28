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
    origin_for(policy, fault, requests, None)
}

fn origin_for(
    policy: &'static str,
    fault: &'static str,
    requests: usize,
    rate: Option<u64>,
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
                assert_eq!((a, b), (0, if rate.is_some() { 40959 } else { 16383 }));
            } else {
                assert!(lines.contains(&format!("if-range: {STAMP}").to_lowercase()));
            }
            spans.push((a, b));
            if (spans.len() == 2 && matches!(fault, "403" | "429"))
                || (a == 1_064_960 && fault == "deny-jump")
                || (a == 892_928 && fault == "deny-ahead")
            {
                let fault = if matches!(fault, "deny-jump" | "deny-ahead") {
                    "403"
                } else {
                    fault
                };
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
            let range = if spans.len() == 2 && fault == "duplicate" {
                format!("bytes {a}-{b}/{SIZE}\r\nContent-Range: bytes 0-9/10")
            } else if spans.len() == 2 && fault == "malformed" {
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
    let reader = ResumableReader::open_ticket(
        &url,
        Default::default(),
        Default::default(),
        Some((SIZE, STAMP.to_owned())),
        Default::default(),
        rate,
    )
    .unwrap();
    (reader, server)
}

#[test]
fn conflicting_range_headers_must_not_publish_a_block() {
    let (mut reader, server) = origin(FRESH, "duplicate", 2);
    reader.seek(SeekFrom::Start(100_000)).unwrap();
    let mut data = [42u8; 8];
    let response = reader.read(&mut data);
    assert_eq!(server.join().unwrap().len(), 2);
    assert_eq!(response.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(reader.metrics().verified_blocks, 1);
    assert_eq!(data, [42; 8]);
}

#[test]
fn validated_ticket_combines_fragment_and_sample_then_serves_the_gap() {
    let (mut r, server) = origin_for(FRESH, "", 2, Some(131072));
    r.read_exact(&mut [0; 128]).unwrap();
    r.cancel.begin_seek();
    let fragment = 324438;
    r.stage_fragment(fragment, 163840 + 32768).unwrap();
    for offset in [fragment, 460044, 401334, fragment] {
        r.seek(SeekFrom::Start(offset)).unwrap();
        let mut data = [0; 48];
        r.read_exact(&mut data).unwrap();
        assert_eq!(data, [(fragment % 251) as u8; 48]);
    }
    assert_eq!(r.seek_span, BLOCK);
    assert_eq!(
        server.join().unwrap(),
        [(0, 40959), (fragment, fragment + 196607)]
    );
    assert_eq!(r.metrics().requests, 2);
}

#[test]
fn signed_low_lead_uses_short_verified_steps_even_without_history() {
    for (used, step) in [(7000, BLOCK), (31752, BLOCK / 2)] {
        let (mut r, server) = origin_for("no-store", "", 2, Some(131072));
        r.read_exact(&mut vec![0; used]).unwrap();
        r.stream();
        wait(r.ahead.as_ref().unwrap());
        assert_eq!(
            server.join().unwrap(),
            [(0, 40959), (40960, 40960 + step - 1)]
        );
        assert!(!r.retain);
    }
}

#[test]
fn healthy_forward_transfer_escapes_the_small_range_loop() {
    let (mut r, server) = origin_for(FRESH, "", 3, Some(131072));
    r.read_exact(&mut vec![0; 7168]).unwrap();
    r.stream();
    wait(r.ahead.as_ref().unwrap());
    // Consume the remaining prefix, then one decoder read. Model
    // the measured 2,981 ms of lead with a fast first reply.
    r.read_exact(&mut vec![0; 40960 - 7168]).unwrap();
    r.streaming = false;
    r.set_bitrate(131892);
    r.read_exact(&mut vec![0; 16384]).unwrap();
    r.throughput = 1_000_000;
    r.stream();
    wait(r.ahead.as_ref().unwrap());
    assert_eq!(
        server.join().unwrap(),
        [(0, 40959), (40960, 106495), (106496, 368639)]
    );
}

#[test]
fn same_forward_span_distinguishes_denial_from_success_and_eof() {
    // Reproduce the last two ranges of the sequential Windows failure.
    // Both origins get the same If-Range and byte coordinates.
    for fault in ["deny-ahead", ""] {
        let (mut r, server) = origin_for(FRESH, fault, 3, Some(131072));
        r.seek(SeekFrom::Start(630_784)).unwrap();
        r.read_exact(&mut vec![0; 200_000]).unwrap();
        r.throughput = 1_000_000;
        r.stream();
        wait(r.ahead.as_ref().unwrap());
        assert_eq!(
            server.join().unwrap(),
            [(0, 40959), (630_784, 892_927), (892_928, 1_155_071)]
        );
        // Finish the verified block regardless of the next HTTP status.
        let mut tail = vec![0; 62_144];
        r.read_exact(&mut tail).unwrap();
        assert!(tail.iter().all(|v| *v == (630_784 % 251) as u8));
        assert_eq!(r.stream_position().unwrap(), 892_928);
        let mut sample = [0];
        if fault.is_empty() {
            assert_eq!(r.read(&mut sample).unwrap(), 1);
            assert_eq!(sample[0], (892_928 % 251) as u8);
            assert!(r.denial().is_none());
        } else {
            assert_eq!(r.denial(), Some(ProviderError::MediaForbidden));
            for _ in 0..2 {
                assert_eq!(
                    r.read(&mut sample).unwrap_err().kind(),
                    io::ErrorKind::PermissionDenied
                );
            }
            assert_eq!(r.metrics().requests, 3);
            assert_eq!(r.metrics().retries, 0);
            assert!(!r.at_end());
        }
    }
}

fn wait(job: &scheduler::Flight) {
    let now = Instant::now();
    while !job.ready() {
        assert!(now.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn refused_fragment_preserves_sequential_pcm_input_without_retrying() {
    for policy in [FRESH, "no-store"] {
        let (mut r, server) = origin(policy, "deny-jump", 3);
        r.read_exact(&mut [0; 67]).unwrap();
        r.stream();
        wait(r.ahead.as_ref().unwrap());
        r.cancel.begin_seek();
        assert_eq!(
            r.stage_fragment(1_064_960, BLOCK).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(r.stream_position().unwrap(), 67);
        assert_eq!(r.denial(), Some(ProviderError::MediaForbidden));
        assert!(r.failure.get().is_none());
        r.cancel.end_seek();
        let mut data = vec![0xff; 278528 - 67];
        r.read_exact(&mut data).unwrap();
        assert!(data[..16384 - 67].iter().all(|&b| b == 0));
        assert!(data[16384 - 67..].iter().all(|&b| b == (16384 % 251) as u8));
        assert_eq!(
            r.read(&mut [0]).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(r.metrics().requests, 3);
        assert_eq!(
            server.join().unwrap(),
            [(0, 16383), (16384, 278527), (1064960, 1130495)]
        );
    }
}

#[test]
fn rejected_probe_is_transactional_but_revision_change_is_terminal() {
    for fault in ["malformed", "revision", "429"] {
        let (mut r, server) = origin(FRESH, fault, 2);
        r.read_exact(&mut [0; 91]).unwrap();
        r.cancel.begin_seek();
        assert!(r.stage_fragment(1_064_960, BLOCK).is_err());
        r.cancel.end_seek();
        assert_eq!(r.stream_position().unwrap(), 91);
        assert_eq!(r.read_exact(&mut [0; 512]).is_err(), fault == "revision");
        assert_eq!(r.denial().is_some(), fault == "429");
        assert_eq!(server.join().unwrap().len(), 2);
    }
}

#[test]
fn staged_seek_reads_the_verified_reply_once_even_for_no_store() {
    for policy in [FRESH, "no-store"] {
        let (mut r, server) = origin(policy, "", 2);
        r.read_exact(&mut [0; 83]).unwrap();
        r.cancel.begin_seek();
        r.stage_fragment(1_064_960, BLOCK).unwrap();
        assert_eq!(r.stream_position().unwrap(), 83);
        r.seek(SeekFrom::Start(1_064_960)).unwrap();
        let mut data = [0; 64];
        r.read_exact(&mut data).unwrap();
        assert_eq!(data, [(1_064_960 % 251) as u8; 64]);
        assert_eq!(r.metrics().requests, 2);
        assert_eq!(server.join().unwrap().len(), 2);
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
fn transient_renewal_failure_is_not_a_shared_access_refusal() {
    for reason in [
        ProviderError::TransientNetwork,
        ProviderError::ResolverFailed,
        ProviderError::Upstream(503),
        ProviderError::HttpForbidden,
        ProviderError::RateLimited,
    ] {
        let (mut reader, server) = origin(FRESH, "", 1);
        let shared = reader.denial.clone();
        reader.renew_ticket(1, move |_| Err(io::Error::other(reason)));
        let error = reader.fetch().unwrap_err();
        assert_eq!(
            error.get_ref().unwrap().downcast_ref::<ProviderError>(),
            Some(&reason)
        );
        let refused = matches!(
            reason,
            ProviderError::HttpForbidden | ProviderError::RateLimited
        );
        assert_eq!(shared.get().copied(), refused.then_some(reason));
        assert_eq!(
            error.kind(),
            match reason {
                ProviderError::ResolverFailed => io::ErrorKind::Other,
                ProviderError::TransientNetwork | ProviderError::Upstream(503) => {
                    io::ErrorKind::TimedOut
                }
                _ => io::ErrorKind::PermissionDenied,
            }
        );
        assert_eq!(reader.metrics().requests, 1);
        assert_eq!(server.join().unwrap(), [(0, 16383)]);
    }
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
