// Independent public metadata. Only send the canonical public URL. A playlist
// never goes here, and ambiguous, missing or truncated releases stay previews.
use super::{Row, Source, SpotifyLink, Track, Value, clean, client, request};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn lookup(req: reqwest::blocking::RequestBuilder, stop: &AtomicBool) -> super::Outcome<Value> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST
        .try_lock()
        .map_err(|_| "MusicBrainz is busy. Please retry.")?;
    while last.is_some_and(|t| t.elapsed() < Duration::from_millis(1100)) {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled.");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if stop.load(Ordering::Relaxed) {
        return Err("Cancelled.");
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
}

fn get(req: reqwest::blocking::RequestBuilder, stop: &AtomicBool) -> Option<Value> {
    lookup(req, stop).ok()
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

// MusicBrainz accepts repeated resource parameters. Limit query size and never
// infer ordering from the response, which can omit URLs or reorder them.
fn page(data: &Value, urls: &[String]) -> Option<Vec<Row>> {
    let rows = match data.get("urls") {
        Some(v) => v.as_array()?.as_slice(),
        None if data["resource"].is_string() => std::slice::from_ref(data),
        None => return None,
    };
    Some(
        urls.iter()
            .map(|url| {
                let mut entries = rows.iter().filter(|r| r["resource"] == url.as_str());
                let found = entries
                    .next()
                    .filter(|_| entries.next().is_none())
                    .and_then(|r| {
                        let id = unique_id(r, "recording", url)?;
                        let record = r["relations"]
                            .as_array()?
                            .iter()
                            .find(|rel| rel["ended"] == false && rel["recording"]["id"] == id)?;
                        row(&record["recording"], None)
                    });
                found.unwrap_or(Row {
                    video: None,
                    track: None,
                })
            })
            .collect(),
    )
}

pub(in super::super) fn batch(
    ids: &[String],
    stop: &AtomicBool,
    progress: &std::sync::atomic::AtomicUsize,
) -> super::Outcome<Vec<Row>> {
    let http = client()?;
    let mut items = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(25) {
        let urls: Vec<_> = chunk
            .iter()
            .map(|id| format!("https://open.spotify.com/track/{id}"))
            .collect();
        let mut req = http
            .get("https://musicbrainz.org/ws/2/url")
            .query(&[("inc", "recording-rels artist-credits"), ("fmt", "json")]);
        for (i, url) in urls.iter().enumerate() {
            if !urls[..i].contains(url) {
                req = req.query(&[("resource", url)]);
            }
        }
        let data = match lookup(req, stop) {
            Ok(data) => data,
            Err(super::NOT_FOUND) => serde_json::json!({"urls":[]}),
            Err(_) => {
                return Err(
                    "MusicBrainz lookup failed. Paste the songs again or use Artist - Title lines.",
                );
            }
        };
        items.extend(page(&data, &urls).ok_or("Invalid MusicBrainz response. No playlist saved.")?);
        progress.store(items.len(), Ordering::Relaxed);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn ordered_batch_marks_missing_and_ambiguous_rows() {
        let id = "30702389-5c67-4438-9ea0-2351c8de0f1d";
        let valid = serde_json::json!({"resource":"b","relations":[{"ended":false,"target-type":"recording","recording":{"id":id, "title":"Second","artist-credit":[{"name":"Artist"}],"length":188000}}]});
        let mut duplicate = valid.clone();
        duplicate["resource"] = "a".into();
        let data = serde_json::json!({"urls":[valid,duplicate,duplicate]});
        let out = page(
            &data,
            &["a".into(), "b".into(), "absent".into(), "b".into()],
        )
        .unwrap();
        assert_eq!(out.len(), 4);
        assert!(out[0].track.is_none() && out[2].track.is_none());
        assert_eq!(out[1].track.as_ref().unwrap().duration_ms, Some(188000));
        assert_eq!(out[3].track.as_ref().unwrap().artist_name, "Artist");
        assert_eq!(page(&valid, &["b".into()]).unwrap().len(), 1);
        assert!(page(&Value::Null, &[]).is_none());
    }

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
