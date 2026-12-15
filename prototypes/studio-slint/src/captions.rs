use super::{Lookup, Timeline, client, read};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use veloce::providers::external::caption_manifest;

const MISSING: &str = "No matching lyrics or captions";
const OFFLINE: &str = "Captions unavailable. Try again later.";

// Never expose or persist the signed caption URL, including on request errors.
fn select(manifest: &Value, id: &str, ms: u64) -> Option<(reqwest::Url, bool)> {
    select_track(manifest, id, ms, false)
}

fn select_track(
    manifest: &Value,
    id: &str,
    ms: u64,
    english: bool,
) -> Option<(reqwest::Url, bool)> {
    if manifest["id"].as_str()? != id {
        return None;
    }
    let seconds = manifest["duration"].as_f64()?;
    if !(0.0..=86400.0).contains(&seconds)
        || seconds == 0.0
        || (ms != 0 && (seconds * 1000.0 - ms as f64).abs() > 2000.0)
    {
        return None;
    }
    let language = manifest["language"].as_str().unwrap_or_default();
    let candidates = manifest["requested_subtitles"].as_object()?;
    candidates
        .iter()
        .filter_map(|(key, item)| {
            if key == "live_chat" || item["ext"] != "json3" {
                return None;
            }
            let raw = item["url"].as_str()?;
            if raw.len() > 8192 {
                return None;
            }
            let url = reqwest::Url::parse(raw).ok()?;
            if url.scheme() != "https"
                || !matches!(
                    url.host_str()?,
                    "www.youtube.com" | "youtube.com" | "music.youtube.com"
                )
                || url.path() != "/api/timedtext"
                || url.port().is_some()
                || url.fragment().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            let mut video = false;
            let mut auto = key.ends_with("-orig");
            let mut json3 = false;
            let mut lang = None;
            for (k, v) in url.query_pairs() {
                match k.as_ref() {
                    "v" if video || v != id => return None,
                    "v" => video = true,
                    "tlang" => return None, // exclude machine translations
                    "kind" if v == "asr" => auto = true,
                    "fmt" if v == "json3" => json3 = true,
                    "lang" => lang = Some(v.into_owned()),
                    _ => {}
                }
            }
            if !video || !json3 {
                return None;
            }
            let lang = lang?;
            if english && (auto || lang.split('-').next() != Some("en")) {
                return None;
            }
            let same = !language.is_empty() && lang.split('-').next() == language.split('-').next();
            // Prefer the recording language, then authored over automatic text.
            let rank = (!same, auto, lang != "en");
            Some((rank, url, auto))
        })
        .min_by_key(|row| row.0)
        .map(|(_, url, auto)| (url, auto))
}

fn parse(json: &str, ms: u64) -> Option<Timeline> {
    let body: Value = serde_json::from_str(json).ok()?;
    let mut cues = Vec::new();
    for event in body["events"].as_array()?.iter().take(4096) {
        let (Some(start), Some(segments)) = (event["tStartMs"].as_u64(), event["segs"].as_array())
        else {
            continue;
        };
        if start > 86_400_000 || (ms > 0 && start > ms.saturating_add(2000)) {
            continue;
        }
        let text: String = segments
            .iter()
            .filter_map(|s| s["utf8"].as_str())
            .flat_map(str::chars)
            .take(512)
            .collect();
        let cleaned = text
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if cleaned.is_empty()
            || matches!(
                cleaned.to_ascii_lowercase().as_str(),
                "[music]" | "[applause]" | "♪" | "♫"
            )
        {
            continue;
        }
        cues.push((start as i64, cleaned));
        if cues.len() >= 2048 {
            break;
        }
    }
    (!cues.is_empty()).then(|| Timeline::from_cues(cues, 0))
}

pub(super) fn lookup(id: &str, ms: u64, cancelled: &AtomicBool, english: bool) -> Lookup {
    let reference = || -> Result<std::sync::Arc<Value>, &'static str> {
        let manifest = caption_manifest(id, cancelled).map_err(|_| OFFLINE)?;
        serde_json::from_slice(&manifest)
            .map(std::sync::Arc::new)
            .map_err(|_| MISSING)
    };
    #[cfg(feature = "lean-provider")]
    let metadata = if crate::media::native_enabled().map_err(|_| OFFLINE)? {
        crate::media::cached_captions(id).ok_or(MISSING)?
    } else {
        reference()?
    };
    #[cfg(not(feature = "lean-provider"))]
    let metadata = reference()?;
    let (url, auto) = if english {
        select_track(&metadata, id, ms, true).ok_or("No English captions for this recording")?
    } else {
        select(&metadata, id, ms).ok_or(MISSING)?
    };
    if cancelled.load(Ordering::Acquire) {
        return Err(OFFLINE);
    }
    let response = client()
        .ok_or(OFFLINE)?
        .get(url)
        .timeout(Duration::from_secs(6))
        .send()
        .map_err(|_| OFFLINE)?;
    if !response.status().is_success() || cancelled.load(Ordering::Acquire) {
        return Err(OFFLINE);
    }
    let timeline = parse(&read(response)?, ms).ok_or(MISSING)?;
    Ok((
        timeline,
        if english {
            "English • YouTube captions"
        } else if auto {
            "YouTube auto-captions"
        } else {
            "YouTube captions"
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn original_only_matched_by_recording_and_language() {
        let url = "https://www.youtube.com/api/timedtext?v=aaaaaaaaaaa&lang=hi&fmt=json3";
        let mut data = json!({"id":"aaaaaaaaaaa","language":"hi","duration":200,
        "requested_subtitles":{
           "en":{"ext":"json3","url":url.replace("lang=hi","lang=en")},
           "hi-orig":{"ext":"json3","url":format!("{url}&kind=asr")},
           "hi":{"ext":"json3","url":url}
        }});
        let (found, auto) = select(&data, "aaaaaaaaaaa", 200000).unwrap();
        assert_eq!(found.as_str(), url);
        assert!(!auto);
        let (en, _) = select_track(&data, "aaaaaaaaaaa", 200000, true).unwrap();
        assert!(en.as_str().contains("lang=en"));
        data["requested_subtitles"]["en"] = Value::Null;
        assert!(select_track(&data, "aaaaaaaaaaa", 200000, true).is_none());
        assert!(select(&data, "bbbbbbbbbbb", 200000).is_none());
        assert!(select(&data, "aaaaaaaaaaa", 204000).is_none());
        data["requested_subtitles"]["hi"] = Value::Null;
        assert!(select(&data, "aaaaaaaaaaa", 0).unwrap().1);
        for invalid in [
            url.replace("youtube.com", "youtube.com.invalid"),
            url.replace("https", "http"),
            url.replace("aaaaaaaaaaa", "bbbbbbbbbbb"),
            format!("{url}&v=bbbbbbbbbbb"),
            format!("{url}&tlang=fr"),
            url.replace("timedtext", "redirect"),
        ] {
            data["requested_subtitles"] = json!({"en":{"ext":"json3","url":invalid}});
            assert!(select(&data, "aaaaaaaaaaa", 0).is_none());
        }
    }

    #[test]
    fn json3_follows_the_mixer_and_ignores_empty_events() {
        let data = json!({"events":[{"tStartMs":0,"segs":[{"utf8":"[Music]"}]},
            {"tStartMs":1000,"segs":[{"utf8":"আলো "},{"utf8":"আসে"}]},
            {"tStartMs":3100,"segs":[{"utf8":"प्रकाश"}]},
            {"tStartMs":8000,"segs":[{"utf8":"outside"}]}]});
        let t = parse(&data.to_string(), 5000).unwrap();
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].1, "আলো আসে");
        assert_eq!(t.active(3099, 0), 0);
        assert_eq!(t.active(3000, 100), 1);
        assert_eq!(t.seek(1, 100), Some(3000));
        assert_eq!(t.active(0, 0), -1);
        assert!(parse("{}", 0).is_none());
        assert!(parse("not json", 0).is_none());
    }
}
