use super::{CollectionRef, Song, catalog};
use serde_json::{Value, json};
use veloce::providers::{ProviderError, Result};

fn safe_id(s: &str) -> bool {
    s.starts_with("MPSP")
        && (5..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
fn label(v: &Value) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect::<String>()
        .trim()
        .into()
}

fn parse(value: &Value, shows: bool) -> (Vec<CollectionRef>, Vec<Song>) {
    let mut stack = vec![value];
    let mut series = Vec::new();
    let mut episodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while let Some(v) = stack.pop() {
        if series.len() >= 20 || episodes.len() >= 80 {
            break;
        }
        let row = &v["musicResponsiveListItemRenderer"];
        let card = &v["musicMultiRowListItemRenderer"];
        if row.is_null() && card.is_null() {
            if let Some(a) = v.as_array() {
                stack.extend(a.iter().rev());
            }
            if let Some(o) = v.as_object() {
                stack.extend(o.values().rev());
            }
            continue;
        }
        let column = |i: usize| {
            &row["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"][0]
        };
        let (name, sub, endpoint, image) = if !row.is_null() {
            let nav = if row["navigationEndpoint"].is_object() {
                &row["navigationEndpoint"]
            } else {
                &column(0)["navigationEndpoint"]
            };
            (
                &column(0)["text"],
                &column(1)["text"],
                nav,
                &row["thumbnail"],
            )
        } else {
            (
                &card["title"]["runs"][0]["text"],
                &card["subtitle"]["runs"][0]["text"],
                &card["onTap"],
                &card["thumbnail"],
            )
        };
        let title = label(name);
        if title.is_empty() {
            continue;
        }
        let artist = label(sub);
        let artwork = image["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]
            .as_array()
            .and_then(|list| {
                list.iter()
                    .rev()
                    .find_map(|t| catalog::artwork_url(t["url"].as_str()?))
            });
        if shows {
            let id = endpoint["browseEndpoint"]["browseId"]
                .as_str()
                .unwrap_or_default();
            if safe_id(id) && seen.insert(id.to_owned()) {
                series.push(CollectionRef {
                    id: id.into(),
                    album: false,
                    title,
                    artist,
                    artwork,
                });
            }
        } else {
            let watch = &endpoint["watchEndpoint"];
            let id = watch["videoId"]
                .as_str()
                .or_else(|| {
                    card["title"]["runs"][0]["navigationEndpoint"]["watchEndpoint"]["videoId"]
                        .as_str()
                })
                .or_else(|| row["playlistItemData"]["videoId"].as_str())
                .unwrap_or_default();
            let ty = &watch["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"];
            if (!ty.is_null() && ty != "MUSIC_VIDEO_TYPE_PODCAST_EPISODE")
                || !catalog::valid_id(id)
                || !seen.insert(id.to_owned())
            {
                continue;
            }
            episodes.push(Song {
                id: id.into(),
                title,
                artist,
                album: None,
                artwork,
                duration_ms: None,
            });
        }
    }
    (series, episodes)
}
pub(super) fn read(
    value: &str,
    shows: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Vec<CollectionRef>, Vec<Song>)> {
    if !(if shows {
        catalog::valid_query(value)
    } else {
        safe_id(value)
    }) {
        return Err(ProviderError::InvalidInput);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| ProviderError::Network)?;
    let request = async {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ProviderError::Network)?;
        let mut body = json!({"context":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.20241216.01.00","hl":"en"}}});
        let method = if shows {
            body["query"] = json!(value);
            body["params"] = json!("EgWKAQJQAWoMEA4QChADEAQQCRAF");
            "search"
        } else {
            body["browseId"] = json!(value);
            "browse"
        };
        let mut response = client
            .post(format!(
                "https://music.youtube.com/youtubei/v1/{method}?prettyPrint=false"
            ))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| ProviderError::Network)?;
        match response.status().as_u16() {
            200 => (),
            401 => return Err(ProviderError::HttpUnauthorized),
            403 => return Err(ProviderError::HttpForbidden),
            429 => return Err(ProviderError::RateLimited),
            _ => return Err(ProviderError::InvalidResponse),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ProviderError::Network)? {
            if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
                return Err(ProviderError::OversizedResponse);
            }
            bytes.extend_from_slice(&chunk);
        }
        let json: Value =
            serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
        if !json["contents"].is_object() {
            return Err(ProviderError::InvalidResponse);
        }
        Ok(parse(&json["contents"], shows))
    };
    runtime.block_on(catalog::interruptible(request, cancel, 9))
}

#[test]
fn shows_and_episodes_are_distinct() {
    let a = json!({"musicMultiRowListItemRenderer":{"title":{"runs":[{"text":"Talk"}]},"onTap":{"watchEndpoint":{"videoId":"aBCDEF12345"}}}});
    let b = json!({"musicResponsiveListItemRenderer":{"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Show"}]}}}],"navigationEndpoint":{"browseEndpoint":{"browseId":"MPSPabcdef"}}}});
    let data = json!([a, b, a]);
    assert_eq!(parse(&data, true).0.len(), 1);
    assert_eq!(parse(&data, false).1.len(), 1);
    assert!(!safe_id("MPSP../something"));
}
