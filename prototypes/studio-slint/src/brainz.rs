// Independent public metadata. Only send the canonical public URL. A playlist
// never goes here, and ambiguous, missing or truncated releases stay previews.
use super::{Row, Source, SpotifyLink, Track, Value, clean, client, request};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn get(req: reqwest::blocking::RequestBuilder, stop: &AtomicBool) -> Option<Value> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.try_lock().ok()?;
    while last.is_some_and(|t| t.elapsed() < Duration::from_millis(1100)) {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    *last = Some(Instant::now());
    request(
        req.header(
            reqwest::header::USER_AGENT,
            concat!(
                "Sondle/",
                env!("CARGO_PKG_VERSION"),
                " ( https://github.com/anurag-05-cmd/sondle )"
            ),
        )
        .timeout(Duration::from_secs(8)),
    )
    .ok()
}

fn unique_id<'a>(response: &'a Value, kind: &str, url: &str) -> Option<&'a str> {
    if response["resource"].as_str()? != url {
        return None;
    }
    let mut ids = response["relations"]
        .as_array()?
        .iter()
        .filter(|r| r["target-type"] == kind && r["ended"] == false)
        .map(|r| r[kind]["id"].as_str());
    let id = ids.next()??;
    (ids.all(|i| i == Some(id))
        && id.len() == 36
        && id.bytes().enumerate().all(|(n, c)| {
            if matches!(n, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        }))
    .then_some(id)
}

fn row(v: &Value, album: Option<&str>) -> Option<Row> {
    let name = clean(v["title"].as_str()?, 160);
    let credits = v["artist-credit"]
        .as_array()
        .or_else(|| v["recording"]["artist-credit"].as_array())?;
    let artists = credits
        .iter()
        .map(|a| a["name"].as_str())
        .collect::<Option<Vec<_>>>()?
        .join(", ");
    let artist = clean(&artists, 160);
    if name.is_empty() || artist.is_empty() {
        return None;
    }
    Some(Row {
        video: None,
        track: Some(Track {
            track_name: name,
            artist_name: artist,
            album_name: album.map(|s| clean(s, 160)),
            duration_ms: v["length"]
                .as_u64()
                .or_else(|| v["recording"]["length"].as_u64())
                .filter(|n| *n > 0),
        }),
    })
}

fn parse(v: &Value, album: bool) -> Option<Source> {
    let title = v["title"].as_str()?;
    let name = clean(title, 48);
    if name.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    if album {
        let discs = v["media"].as_array()?;
        for (i, disc) in discs.iter().enumerate() {
            let tracks = disc["tracks"].as_array()?;
            if disc["position"].as_u64()? != i as u64 + 1
                || disc["track-count"].as_u64()? != tracks.len() as u64
                || tracks.is_empty()
                || items.len() + tracks.len() > super::super::MAX_PLAYLIST_TRACKS
            {
                return None;
            }
            for (n, track) in tracks.iter().enumerate() {
                if track["position"].as_u64()? != n as u64 + 1 {
                    return None;
                }
                items.push(row(track, Some(title))?);
            }
        }
    } else {
        items.push(row(v, None)?);
    }
    (!items.is_empty()).then_some(Source { name, items })
}

pub(super) fn resolve(link: &SpotifyLink, stop: &AtomicBool) -> Option<Source> {
    let kind = match link.kind {
        "album" => "release",
        "track" => "recording",
        _ => return None,
    };
    let url = link.url();
    let http = client().ok()?;
    let rel = get(
        http.get("https://musicbrainz.org/ws/2/url").query(&[
            ("resource", url.as_str()),
            ("inc", &format!("{kind}-rels")),
            ("fmt", "json"),
        ]),
        stop,
    )?;
    let id = unique_id(&rel, kind, &url)?;
    let inc = if kind == "release" {
        "recordings artist-credits"
    } else {
        "artist-credits"
    };
    let v = get(
        http.get(format!("https://musicbrainz.org/ws/2/{kind}/{id}"))
            .query(&[("inc", inc), ("fmt", "json")]),
        stop,
    )?;
    if v["id"] != id {
        return None;
    }
    parse(&v, kind == "release")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn reject_ambiguous_relationships() {
        let mut r = json!({"resource":"url","relations":[{"target-type":"release","ended":false,"release":{"id":"30702389-5c67-4438-9ea0-2351c8de0f1d"}}]});
        assert!(unique_id(&r, "release", "url").is_some());
        assert!(unique_id(&r, "release", "different").is_none());
        r["relations"].as_array_mut().unwrap().push(json!({"target-type":"release","ended":false,"release":{"id":"40702389-5c67-4438-9ea0-2351c8de0f1d"}}));
        assert!(unique_id(&r, "release", "url").is_none());
    }
    #[test]
    fn preserves_discs_and_rejects_missing_rows() {
        let mut r = json!({"title":"Album","media":[
            {"position":1,"track-count":1,"tracks":[{"title":"First","position":1,"length":45678,"artist-credit":[{"name":"A"}]}]},
            {"position":2,"track-count":1,"tracks":[{"title":"Second","position":1,"artist-credit":[{"name":"B"}]}]}
        ]});
        let list = parse(&r, true).unwrap();
        assert_eq!(list.items.len(), 2);
        assert_eq!(
            list.items[0].track.as_ref().unwrap().duration_ms,
            Some(45678)
        );
        assert_eq!(list.items[1].track.as_ref().unwrap().track_name, "Second");
        r["media"][1]["track-count"] = json!(2);
        assert!(parse(&r, true).is_none());
    }
}
