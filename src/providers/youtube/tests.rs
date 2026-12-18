use super::protocol::{append, check_status, find_client_version, retry_once};
use super::resolver::check_playability;
use super::*;
use serde_json::{Value, json};

fn item(id: &str) -> Value {
    json!({"musicResponsiveListItemRenderer":{
        "playlistItemData":{"videoId":id},
        "flexColumns":[
            {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Title"}]}}},
            {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Artist"}]}}}
        ]
    }})
}

#[test]
fn bounded_catalog_deduplicates_and_limits() {
    let mut items = vec![item("AAAAAAAAAAA"), item("AAAAAAAAAAA"), item("bad")];
    for index in 0..30 {
        items.push(item(&format!("{index:011}")));
    }
    let results = parse_search(&json!({"contents":{"items":items}})).unwrap();
    assert_eq!(results.len(), MAX_TRACKS);
    assert_eq!(results[0].title, "Title");
    assert_eq!(results[0].artist, "Artist");
    assert_eq!(
        results
            .iter()
            .filter(|track| track.id == "AAAAAAAAAAA")
            .count(),
        1
    );
}

#[test]
fn songs_mode_excludes_videos_and_untyped_results() {
    let typed = |id, kind| {
        let mut v = item(id);
        v["musicResponsiveListItemRenderer"]["overlay"] = json!({
            "musicItemThumbnailOverlayRenderer":{"content":{"musicPlayButtonRenderer":{
                "playNavigationEndpoint":{"watchEndpoint":{"watchEndpointMusicSupportedConfigs":{
                    "watchEndpointMusicConfig":{"musicVideoType":kind}
                }}}
            }}}
        });
        v
    };
    let data = json!({"contents":{"items":[
        typed("AAAAAAAAAAA", "MUSIC_VIDEO_TYPE_ATV"),
        typed("BBBBBBBBBBB", "MUSIC_VIDEO_TYPE_OMV"),
        typed("CCCCCCCCCCC", "MUSIC_VIDEO_TYPE_UGC"),
        item("DDDDDDDDDDD"),
        typed("AAAAAAAAAAA", "MUSIC_VIDEO_TYPE_ATV")
    ]}});
    let songs = parse_songs(&data).unwrap();
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0].id, "AAAAAAAAAAA");
}

#[test]
fn bootstrap_and_body_limits() {
    assert_eq!(
        find_client_version(r#"ytcfg.set({"INNERTUBE_CONTEXT":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.20261212.01.00"}},"other":true});"#).as_deref(),
        Some("1.20261212.01.00")
    );
    assert_eq!(
        find_client_version(r#"{"INNERTUBE_CLIENT_VERSION":"1.20261211.01.00"}"#).as_deref(),
        Some("1.20261211.01.00")
    );
    assert_eq!(
        find_client_version(r#"{"INNERTUBE_CONTEXT_CLIENT_VERSION":"1.20261212.01.00"}"#)
            .as_deref(),
        Some("1.20261212.01.00")
    );
    assert!(find_client_version(r#"{"INNERTUBE_CLIENT_VERSION":"bad"}"#).is_none());
    let mut bytes = vec![];
    append(&mut bytes, &[1; 32], 32).unwrap();
    assert_eq!(
        append(&mut bytes, &[2], 32),
        Err(ProviderError::OversizedResponse)
    );
    assert_eq!(bytes.len(), 32);
}

#[test]
fn prefers_direct_aac_and_retains_compatible_opus() {
    let payload = json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
        {"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":128000,"url":"https://r1.googlevideo.com/a"},
        {"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":256000,"url":"https://r1.googlevideo.com/b"},
        {"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":300000,"url":"https://googlevideo.com.evil.test/c"},
        {"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","bitrate":350000,"signatureCipher":"not-supported"},
        {"mimeType":"audio/webm; codecs=\"opus\"","bitrate":400000,"url":"https://r1.googlevideo.com/d"}
    ]}});
    let (choice, alt) = select_direct_audio(&payload).unwrap();
    assert!(alt.unwrap().webm);
    let ticket = choice.ticket;
    assert_eq!(ticket.bitrate, 256000);
    assert_eq!(ticket.url, "https://r1.googlevideo.com/b");
}

#[test]
fn reports_denied_or_missing_formats_without_retry() {
    assert!(matches!(
        select_direct_audio(&json!({"playabilityStatus":{"status":"LOGIN_REQUIRED"}})),
        Err(ProviderError::LoginRequired)
    ));
    assert!(matches!(
        select_direct_audio(&json!({"playabilityStatus":{"status":"OK"}})),
        Err(ProviderError::NoDirectAudio)
    ));
    assert_eq!(check_status(401), Err(ProviderError::HttpUnauthorized));
    assert_eq!(check_status(403), Err(ProviderError::HttpForbidden));
    assert_eq!(check_status(429), Err(ProviderError::RateLimited));
    assert_eq!(check_status(503), Err(ProviderError::Upstream(503)));
}

#[test]
fn reports_actual_player_status_without_echoing_provider_text() {
    for (status, reason, expected) in [
        (
            "LOGIN_REQUIRED",
            "Sign in to confirm you're not a bot",
            ProviderError::BotVerificationRequired,
        ),
        (
            "LOGIN_REQUIRED",
            "Sign in to confirm your age",
            ProviderError::AgeVerificationRequired,
        ),
        ("UNPLAYABLE", "Video unavailable", ProviderError::Unplayable),
        (
            "ERROR",
            "private upstream error",
            ProviderError::PlayerError,
        ),
        ("LIVE_STREAM_OFFLINE", "", ProviderError::LiveStreamOffline),
        ("NEW_STATUS", "", ProviderError::UnsupportedPlayerStatus),
    ] {
        let result =
            check_playability(&json!({"playabilityStatus":{"status":status,"reason":reason}}));
        assert_eq!(result, Err(expected));
        assert!(!expected.to_string().contains("private upstream error"));
    }
    assert_eq!(
        check_playability(&json!({})),
        Err(ProviderError::InvalidResponse)
    );
}

#[test]
fn protected_or_ciphered_audio_is_explicitly_unsupported() {
    for (field, expected) in [
        ("drmFamilies", ProviderError::ProtectedAudio),
        ("licenseInfos", ProviderError::ProtectedAudio),
        ("signatureCipher", ProviderError::CipheredAudio),
        ("cipher", ProviderError::CipheredAudio),
    ] {
        let mut format = json!({
            "mimeType":"audio/mp4; codecs=\"mp4a.40.2\"",
            "bitrate":128000,
            "url":"https://r1.googlevideo.com/a"
        });
        format[field] = json!("present");
        assert!(matches!(
            select_direct_audio(&json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[format]}})),
            Err(error) if error == expected
        ));
    }
}

#[test]
fn retries_temporary_failure_only_once_and_never_retries_denials() {
    let mut calls = 0;
    let result = retry_once(
        || {
            calls += 1;
            if calls == 1 {
                Err(ProviderError::Upstream(503))
            } else {
                Ok(42)
            }
        },
        || {},
    );
    assert_eq!(result, Ok(42));
    assert_eq!(calls, 2);

    calls = 0;
    let result = retry_once::<()>(
        || {
            calls += 1;
            Err(ProviderError::TransientNetwork)
        },
        || {},
    );
    assert_eq!(result, Err(ProviderError::TransientNetwork));
    assert_eq!(calls, 2);

    for error in [
        ProviderError::HttpUnauthorized,
        ProviderError::HttpForbidden,
        ProviderError::RateLimited,
        ProviderError::BotVerificationRequired,
        ProviderError::LoginRequired,
        ProviderError::AgeVerificationRequired,
        ProviderError::Unplayable,
        ProviderError::ProtectedAudio,
        ProviderError::CipheredAudio,
        ProviderError::InvalidResponse,
    ] {
        calls = 0;
        let result = retry_once::<()>(
            || {
                calls += 1;
                Err(error)
            },
            || panic!("must not retry permanent failures"),
        );
        assert_eq!(result, Err(error));
        assert_eq!(calls, 1);
    }
}

fn metadata(id: &str, seconds: &str) -> Value {
    json!({"videoDetails":{"videoId":id,"title":"Test song","author":"Fixture","lengthSeconds":seconds},
    "playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
        {"mimeType":"audio/mp4; codecs=mp4a.40.2","url":"https://r1.googlevideo.com/audio?expire=4102444800","bitrate":96000,"itag":140},
        {"mimeType":"audio/mp4; codecs=mp4a.40.2","url":"https://r1.googlevideo.com/high","bitrate":160000,"itag":141}
    ]}})
}
#[test]
fn direct_audio_metadata_and_expiry() {
    let id = "AAAAAAAAAAA";
    let mut data = metadata(id, "21600");
    let item = parse_recording(id, &data).unwrap();
    assert_eq!(item.song.duration_ms, Some(21_600_000));
    assert_eq!(item.ticket.bitrate, 96000);
    assert!(parse_recording("BBBBBBBBBBB", &data).is_err());
    let formats = data["streamingData"]["adaptiveFormats"]
        .as_array_mut()
        .unwrap();
    formats.truncate(1);
    formats[0]["url"] = json!("https://r1.googlevideo.com/a?expire=1");
    assert!(matches!(
        parse_recording(id, &data),
        Err(ProviderError::ExpiredTicket)
    ));
}
#[test]
fn malformed_alternatives_do_not_hide_playable_aac() {
    let id = "AAAAAAAAAAA";
    for malformed in ["expire=invalid", "expire=42&expire=43"] {
        let mut data = metadata(id, "180");
        data["videoDetails"]["lengthSeconds"] = json!(180);
        let formats = data["streamingData"]["adaptiveFormats"]
            .as_array_mut()
            .unwrap();
        formats[0]["url"] = json!(format!("https://r1.googlevideo.com/a?{malformed}"));
        formats[1]["mimeType"] = json!("Audio/MP4; codecs = \"MP4A.40.2\"");
        formats[1]["bitrate"] = Value::Null;
        formats[1]["averageBitrate"] = json!(128000);
        let good = formats[1].clone();
        for unsupported in [
            "audio/mp4; codecs=mp4a.40.29",
            "audio/mp4x; codecs=mp4a.40.2",
        ] {
            let mut bad = good.clone();
            bad["mimeType"] = json!(unsupported);
            bad["bitrate"] = json!(256000);
            formats.push(bad);
        }
        for _ in 0..2 {
            let item = parse_recording(id, &data).unwrap();
            assert_eq!(item.ticket.bitrate, 128000);
            assert_eq!(item.song.duration_ms, Some(180000));
            data["streamingData"]["adaptiveFormats"]
                .as_array_mut()
                .unwrap()
                .reverse();
        }
    }
}

#[test]
fn cancelled_request_never_contacts_network() {
    let mut p = LeanProvider::new().unwrap();
    let stop = Cancellation::default();
    stop.cancel();
    assert!(p.recording("AAAAAAAAAAA", stop).is_err());
    assert_eq!(p.metrics(), (0, 0));
}
#[test]
fn fresh_hit_and_stale_ticket_rules() {
    let id = "AAAAAAAAAAA";
    let mut provider = LeanProvider::new().unwrap();
    let recording = parse_recording(id, &metadata(id, "320")).unwrap();
    provider.session.fixture_visitor();
    provider.cache.push_back(Cached {
        created: Instant::now(),
        recording,
    });
    assert!(provider.recording(id, Cancellation::default()).is_ok());
    assert_eq!(provider.metrics(), (0, 0));
    provider.cache[0].recording.ticket.expires_at = Some(1);
    assert!(!provider.cache[0].fresh());
}

#[test]
fn audio_denial_retires_only_the_refused_ticket_without_replaying() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    for (status, reason, blocks) in [
        (401, ProviderError::HttpUnauthorized, 0),
        (403, ProviderError::MediaForbidden, 0),
        (403, ProviderError::MediaForbidden, 1),
        (404, ProviderError::MediaGone, 0),
        (410, ProviderError::MediaGone, 1),
        (429, ProviderError::RateLimited, 0),
        (429, ProviderError::RateLimited, 1),
    ] {
        let id = "AAAAAAAAAAA";
        let mut provider = LeanProvider::new().unwrap();
        provider.session.fixture_visitor();
        let mut record = parse_recording(id, &metadata(id, "320")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        record.ticket.url = format!("http://{}/audio", listener.local_addr().unwrap());
        provider.remember(&record);
        let clone = provider.cached(id).unwrap().clone();
        let server = std::thread::spawn(move || {
            for n in 0..=blocks {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut buf = [0; 2048];
                assert!(s.read(&mut buf).unwrap() > 0);
                if n == blocks {
                    write!(
                        s,
                        "HTTP/1.1 {status} Denied\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                } else {
                    write!(s, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-65535/65537\r\nContent-Length: 65536\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n").unwrap();
                    s.write_all(&vec![1; 65536]).unwrap();
                }
            }
        });
        let opened = record.open_audio(Default::default());
        if blocks > 0 {
            let mut reader = opened.unwrap();
            let mut bytes = Vec::new();
            assert!(reader.read_to_end(&mut bytes).is_err());
            assert_eq!(bytes.len(), 65536);
            assert_eq!(reader.denial(), Some(reason));
            assert!(reader.read(&mut [0]).is_err());
            assert_eq!(reader.metrics().requests, 2);
            assert_eq!(reader.metrics().retries, 0);
        } else {
            assert!(opened.is_err());
        }
        server.join().unwrap();
        assert_eq!(clone.denial.get(), Some(&reason));
        assert!(provider.cached(id).is_none());
        assert!(clone.open_audio(Default::default()).is_err());
        provider.remember(&parse_recording(id, &metadata(id, "320")).unwrap());
        assert!(provider.cached(id).is_some());
    }
}

#[test]
fn hundred_synthetic_recordings_bound_cache_and_keep_only_explicit_json3() {
    let mut provider = LeanProvider::new().unwrap();
    provider.session.fixture_visitor();
    for i in 0..100 {
        let id = format!("{i:011}");
        let mut data = metadata(&id, &(1 + i * 600).to_string());
        data["captions"] = json!({"playerCaptionsTracklistRenderer":{"captionTracks":[
            {"languageCode":"bn","baseUrl":format!("https://www.youtube.com/api/timedtext?v={id}&lang=bn&fmt=json3")},
            {"languageCode":"es","baseUrl":"https://www.youtube.com/api/timedtext?lang=es"}
        ]}});
        let item = parse_recording(&id, &data).unwrap();
        assert_eq!(
            item.captions["requested_subtitles"]
                .as_object()
                .unwrap()
                .len(),
            1
        );
        provider.remember(&item);
        assert!(provider.cache.len() <= 4);
        assert!(provider.cached(&id).is_some());
    }
    assert_eq!(provider.cache.len(), 4);
    assert!(provider.cached("00000000000").is_none());
    provider.cache[0].created = Instant::now() - Duration::from_secs(300);
    assert!(provider.cache[0].fresh());
    provider.cache[0].created = Instant::now() - Duration::from_secs(901);
    assert!(!provider.cache[0].fresh());
    provider
        .recording("00000000097", Cancellation::default())
        .unwrap();
    assert_eq!(
        provider.cache.back().unwrap().recording.song.id,
        "00000000097"
    );
    provider.session.fixture_visitor();
    assert!(provider.cached("00000000097").is_none());
    assert_eq!(provider.metrics(), (0, 0));
}

#[test]
fn never_accept_expired_ambiguous_or_protected_media() {
    let mut data = metadata("AAAAAAAAAAA", "180");
    let first = data["streamingData"]["adaptiveFormats"][0].clone();
    for url in [
        "https://evil.googlevideo.com:8443/audio",
        "https://r.googlevideo.com/audio?expire=bad",
        "https://r.googlevideo.com/audio?expire=9&expire=10",
        "https://r.googlevideo.com/audio#fragment",
    ] {
        data["streamingData"]["adaptiveFormats"] = json!([first]);
        data["streamingData"]["adaptiveFormats"][0]["url"] = json!(url);
        assert!(select_direct_audio(&data).is_err());
    }
    data["streamingData"]["adaptiveFormats"] = json!([first]);
    data["streamingData"]["adaptiveFormats"][0]["drmFamilies"] = json!(["x"]);
    assert!(matches!(
        select_direct_audio(&data),
        Err(ProviderError::ProtectedAudio)
    ));
}

#[test]
fn music_worker_config_needs_no_browser_or_script_execution() {
    use super::protocol::music_version;
    let js = r#"self.config={"INNERTUBE_CLIENT_NAME":"WEB_REMIX","INNERTUBE_CLIENT_VERSION":"1.20261213.16.00"};importScripts("/never-execute");"#;
    assert_eq!(music_version(js).as_deref(), Ok("1.20261213.16.00"));
    for invalid in [
        "<title>Your browser is deprecated, please upgrade.</title>".to_owned(),
        js.replace("WEB_REMIX", "WEB"),
        js.replace("1.20261213.16.00", "1.2"),
        format!("<html>{js}"),
    ] {
        assert_eq!(
            music_version(&invalid),
            Err(ProviderError::BootstrapMissing)
        );
    }
}

#[test]
fn native_revision_needs_matching_player_and_url_and_survives_renewal() {
    let id = "AAAAAAAAAAA";
    let parse = |modified: &str, params: &str| {
        let mut data = metadata(id, "120");
        let item = &mut data["streamingData"]["adaptiveFormats"][0];
        item["contentLength"] = json!("4415603");
        item["lastModified"] = json!(modified);
        item["url"] = json!(format!(
            "https://r.googlevideo.com/audio?itag=140&lmt={modified}&{params}"
        ));
        parse_recording(id, &data).unwrap()
    };
    let original = parse("1762416099875790", "clen=4415603");
    let mut numeric = metadata(id, "120");
    let item = &mut numeric["streamingData"]["adaptiveFormats"][0];
    item["contentLength"] = json!(4415603);
    item["lastModified"] = json!(1762416099875790u64);
    item["url"] = json!(original.ticket.url);
    assert!(original.same_audio(&parse_recording(id, &numeric).unwrap()));
    assert!(original.version.is_some());
    assert_eq!(
        original.ticket.headers[reqwest::header::USER_AGENT],
        session::PLAYER_AGENT
    );
    assert!(original.same_audio(&parse("1762416099875790", "clen=4415603&expire=4102444800")));
    assert!(!original.same_audio(&parse("1762416099875791", "clen=4415603")));
    for params in ["", "clen=1", "clen=4415603&clen=1", "clen=4415603&itag=141"] {
        assert!(parse("1762416099875790", params).version.is_none());
    }
    assert!(
        parse("18446744073709551615", "clen=4415603")
            .version
            .is_none()
    );
}

#[test]
#[ignore = "ci/ticket_replay.py supplies the generated loopback recording"]
fn signed_dash_replay() {
    use std::io::{Read, Seek, SeekFrom};
    let port = std::env::var("SONDLE_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let body = std::fs::read(std::env::var_os("SONDLE_TEST_FILE").unwrap()).unwrap();
    let index = body.windows(4).position(|v| v == b"sidx").unwrap() - 4;
    let word = |at| u32::from_be_bytes(body[at..at + 4].try_into().unwrap()) as usize;
    let end = index + word(index);
    let size = body.len();
    let id = "AAAAAAAAAAA";
    let mut data = metadata(id, "360");
    let item = &mut data["streamingData"]["adaptiveFormats"][0];
    item["contentLength"] = json!(size);
    item["lastModified"] = json!(1762416099875790u64);
    item["initRange"] = json!({"start":0,"end":index-1});
    item["indexRange"] = json!({"start":index,"end":end-1});
    item["url"] = json!(format!(
        "https://r.googlevideo.com/videoplayback?itag=140&lmt=1762416099875790&clen={size}&expire=4102444800"
    ));
    let mut record = parse_recording(id, &data).unwrap();
    assert_eq!(record.index, Some((index as u64, end as u64)));
    assert!(record.version.is_some());
    // Only the test swaps origins. Preserve parsed headers, revision and denial state.
    record.ticket.url = format!("http://127.0.0.1:{port}/videoplayback");
    let stop = Cancellation::default();
    let mut reader = record.open_audio(stop.clone()).unwrap();
    reader.index_range = record.index;
    assert!(reader.fragmented_aac());
    reader.renew_ticket(record.ticket.expires_at.unwrap(), |_| {
        panic!("unexpected renewal")
    });
    let mut prefix = [0; 16384];
    reader.read_exact(&mut prefix).unwrap();
    reader.stream();
    let mut buf = [0; 4096];
    reader.read_exact(&mut buf).unwrap();
    assert_eq!(buf, body[16384..20480]);
    for fragment in [90, 36, 162, 90] {
        let at = end
            + (0..fragment)
                .map(|i| word(index + 40 + 12 * i))
                .sum::<usize>();
        assert_eq!(&body[at + 4..at + 8], b"moof");
        reader.prepare_bytes(Some((90000, Some(at as u64))), true);
        stop.begin_seek();
        reader.start_seek();
        reader.seek(SeekFrom::Start(at as u64)).unwrap();
        reader.read_exact(&mut buf).unwrap();
        assert_eq!(buf, body[at..at + buf.len()]);
        stop.end_seek();
    }
    // A cached read may straddle a cache page boundary.
    assert!(reader.metrics().cache_hits >= 1);
    assert_eq!(reader.metrics().requests, 5);
}

#[test]
#[ignore = "requires network access to the Blender Foundation reference"]
fn live_audio_range() {
    use std::io::{Read, Seek, SeekFrom};
    let mut provider = LeanProvider::new().unwrap();
    let id = "wuRe9VnV1js";
    let recording = provider.recording(id, Default::default()).unwrap();
    eprintln!("Resolved native AAC at {} bps", recording.ticket.bitrate);
    let mut reader = recording.open_audio(Default::default()).unwrap();
    let before = provider.metrics();
    assert!(recording.same_audio(&provider.recording(id, Default::default()).unwrap()));
    assert_eq!(provider.metrics(), before);
    let mut bytes = [0; 12];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    reader.seek(SeekFrom::Start(1_048_576)).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    reader.seek(SeekFrom::End(-12)).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    reader.seek(SeekFrom::Start(0)).unwrap();
    let audio = rodio::Decoder::builder()
        .with_byte_len(reader.byte_len())
        .with_data(std::io::BufReader::new(reader))
        .with_hint("m4a")
        .build()
        .unwrap();
    let samples: Vec<_> = audio.take(480_000).collect();
    assert_eq!(samples.len(), 480_000);
    assert!(samples.iter().all(|s| s.is_finite()));
    assert!(samples.iter().any(|s| s.abs() > 0.0001));
}

#[test]
fn webm_only_and_terminal_denial() {
    let id = "AAAAAAAAAAA";
    let mut data = metadata(id, "160");
    let opus = json!({"mimeType":"audio/webm; codecs=opus","url":"https://r1.googlevideo.com/other","bitrate":128000,"audioChannels":2});
    data["streamingData"]["adaptiveFormats"][1] = opus.clone();
    let primary = parse_recording(id, &data).unwrap();
    assert!(primary.alternative().unwrap().webm);
    primary.denial.set(ProviderError::MediaForbidden).unwrap();
    assert!(primary.alternative().is_none());
    data["streamingData"]["adaptiveFormats"] = json!([opus]);
    assert!(parse_recording(id, &data).unwrap().webm);
    data["streamingData"]["adaptiveFormats"][0]["drmFamilies"] = json!(["x"]);
    assert!(matches!(
        parse_recording(id, &data),
        Err(ProviderError::ProtectedAudio)
    ));
}
