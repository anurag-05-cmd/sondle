use super::{MAX_URL, ProviderError, Result, StreamTicket};
use serde_json::Value;

// Log only a finite enum, never arbitrary provider messages or signed URLs.
pub(super) fn check_playability(value: &Value) -> Result<()> {
    let status = value["playabilityStatus"]["status"]
        .as_str()
        .ok_or(ProviderError::InvalidResponse)?;
    let reason = value["playabilityStatus"]["reason"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    match status {
        "OK" => Ok(()),
        "LOGIN_REQUIRED" if reason.contains("not a bot") || reason.contains("robot") => {
            Err(ProviderError::BotVerificationRequired)
        }
        "AGE_CHECK_REQUIRED" | "AGE_VERIFICATION_REQUIRED" => {
            Err(ProviderError::AgeVerificationRequired)
        }
        "LOGIN_REQUIRED" if reason.contains("age") => Err(ProviderError::AgeVerificationRequired),
        "LOGIN_REQUIRED" => Err(ProviderError::LoginRequired),
        "UNPLAYABLE" => Err(ProviderError::Unplayable),
        "ERROR" => Err(ProviderError::PlayerError),
        "LIVE_STREAM_OFFLINE" => Err(ProviderError::LiveStreamOffline),
        _ => Err(ProviderError::UnsupportedPlayerStatus),
    }
}
fn trusted_media_url(value: &str) -> bool {
    if value.len() > MAX_URL {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https"
        && url.port().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && (host == "googlevideo.com" || host.ends_with(".googlevideo.com"))
}

/// A redirect is a routing decision by the signed media origin, never a
/// second resolution. Accept only an absolute, equally restricted ticket
/// for this very resource. Never reconstruct or append signature fields.
pub(crate) fn media_redirect(from: &reqwest::Url, location: &str) -> Option<reqwest::Url> {
    if !trusted_media_url(from.as_str()) || !trusted_media_url(location) {
        return None;
    }
    let to = reqwest::Url::parse(location).ok()?;
    if from == &to || from.path() != "/videoplayback" || to.path() != from.path() {
        return None;
    }
    fn field(url: &reqwest::Url, key: &str) -> Option<String> {
        let mut fields = url.query_pairs().filter(|(k, _)| k == key);
        let first = fields.next()?.1;
        (!first.is_empty() && fields.next().is_none()).then(|| first.into_owned())
    }
    for key in ["id", "itag", "clen", "lmt", "expire"] {
        if field(from, key)? != field(&to, key)? {
            return None;
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    (expiration(&to).ok()?? > now).then_some(to)
}

// YouTube supplies a microsecond revision per audio representation. Keep the
// full value for renewal even though HTTP dates have only second precision.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct AudioVersion {
    itag: u64,
    pub(super) length: u64,
    pub(super) modified_us: u64,
}

impl AudioVersion {
    fn parse(item: &Value, url: &reqwest::Url) -> Option<Self> {
        let number = |field: &str| {
            item[field]
                .as_u64()
                .or_else(|| item[field].as_str()?.parse().ok())
        };
        let version = Self {
            itag: item["itag"].as_u64()?,
            length: number("contentLength")?,
            modified_us: number("lastModified")?,
        };
        if version.length == 0
            || !(1_000_000..253_402_300_800_000_000).contains(&version.modified_us)
        {
            return None;
        }
        for (key, expected) in [
            ("itag", version.itag),
            ("clen", version.length),
            ("lmt", version.modified_us),
        ] {
            let mut fields = url.query_pairs().filter(|(k, _)| k == key);
            if fields.next()?.1.parse::<u64>().ok()? != expected || fields.next().is_some() {
                return None;
            }
        }
        Some(version)
    }
}

// Match the codec parameter, not a substring of another codec or MIME type.
fn codec(mime: &str, container: &str, wanted: &str) -> bool {
    let mut parts = mime.split(';').map(str::trim);
    if !parts
        .next()
        .is_some_and(|m| m.eq_ignore_ascii_case(container))
    {
        return false;
    }
    parts.filter_map(|p| p.split_once('=')).any(|(key, value)| {
        let value = value.trim();
        let codec = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        key.trim().eq_ignore_ascii_case("codecs") && codec.eq_ignore_ascii_case(wanted)
    })
}

fn expiration(url: &reqwest::Url) -> Result<Option<u64>> {
    let mut values = url.query_pairs().filter(|(key, _)| key == "expire");
    let Some((_, first)) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(ProviderError::InvalidResponse);
    }
    first
        .parse()
        .map(Some)
        .map_err(|_| ProviderError::InvalidResponse)
}

#[derive(Clone)]
pub(super) struct Choice {
    pub ticket: StreamTicket,
    pub version: Option<AudioVersion>,
    pub index: Option<(u64, u64)>,
    pub webm: bool,
}

// Only accept already-direct, non-DRM audio URLs. If access is denied or the
// response contains ciphered-only formats, return a typed failure; do not
// retry with another identity, forge tokens, or bypass the restriction.
pub(super) fn select_direct_audio(value: &Value) -> Result<(Choice, Option<Choice>)> {
    check_playability(value)?;
    let formats = value["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or(ProviderError::NoDirectAudio)?;
    let mut selected: Option<Choice> = None;
    let mut opus: Option<Choice> = None;
    let mut other: Option<Choice> = None;
    let mut preferred = false;
    let mut expired = false;
    let mut protected = false;
    let mut ciphered = false;
    let mut malformed = false;
    for item in formats {
        let mime = item["mimeType"].as_str().unwrap_or_default();
        let webm = codec(mime, "audio/webm", "opus");
        if !webm && !codec(mime, "audio/mp4", "mp4a.40.2")
            || item["audioChannels"]
                .as_u64()
                .is_some_and(|n| !(1..=2).contains(&n))
        {
            continue;
        }
        if item["audioTrack"]["audioIsDefault"] == false {
            continue;
        }
        if item.get("drmFamilies").is_some() || item.get("licenseInfos").is_some() {
            protected = true;
            continue;
        }
        if item.get("signatureCipher").is_some() || item.get("cipher").is_some() {
            ciphered = true;
            continue;
        }
        let Some(url) = item["url"].as_str().filter(|url| trusted_media_url(url)) else {
            continue;
        };
        let Some(bitrate) = item["bitrate"]
            .as_u64()
            .or_else(|| item["averageBitrate"].as_u64())
            .filter(|rate| (1..=512_000).contains(rate))
        else {
            continue;
        };
        let Ok(parsed) = reqwest::Url::parse(url) else {
            continue;
        };
        // A malformed alternative cannot invalidate a different valid stream.
        let Ok(expires_at) = expiration(&parsed) else {
            malformed = true;
            continue;
        };
        let ticket = StreamTicket {
            url: url.to_owned(),
            bitrate,
            expires_at,
            headers: [(
                reqwest::header::USER_AGENT,
                reqwest::header::HeaderValue::from_static(super::session::PLAYER_AGENT),
            )]
            .into_iter()
            .collect(),
        };
        if ticket.ensure_fresh().is_err() {
            expired = true;
            continue;
        }
        let primary = item["itag"].as_u64() == Some(140);
        let choice = Choice {
            ticket,
            version: AudioVersion::parse(item, &parsed),
            index: ranges(item),
            webm,
        };
        if webm {
            if opus
                .as_ref()
                .is_none_or(|prev| prev.ticket.bitrate < bitrate)
            {
                opus = Some(choice);
            }
        } else if selected
            .as_ref()
            .is_none_or(|prev| (primary, bitrate) > (preferred, prev.ticket.bitrate))
        {
            preferred = primary;
            other = selected.replace(choice);
        } else if other
            .as_ref()
            .is_none_or(|prev| prev.ticket.bitrate < bitrate)
        {
            other = Some(choice);
        }
    }
    if let Some(first) = selected {
        let alt = opus.or(other).filter(|a| a.ticket.url != first.ticket.url);
        return Ok((first, alt));
    }
    opus.map(|o| (o, None)).ok_or(if protected {
        ProviderError::ProtectedAudio
    } else if expired {
        ProviderError::ExpiredTicket
    } else if malformed {
        ProviderError::InvalidResponse
    } else if ciphered {
        ProviderError::CipheredAudio
    } else {
        ProviderError::NoDirectAudio
    })
}

// Provider metadata is a hint for locating index bytes, never a time map.
// Only handle contiguous initialization and index ranges with a bounded size.
fn ranges(item: &Value) -> Option<(u64, u64)> {
    fn field(item: &Value, k: &str) -> Option<u64> {
        item[k]
            .as_str()
            .and_then(|n| n.parse().ok())
            .or_else(|| item[k].as_u64())
    }
    let init = &item["initRange"];
    let index = &item["indexRange"];
    let start = field(index, "start")?;
    let end = field(index, "end")?.checked_add(1)?;
    (field(init, "start")? == 0
        && field(init, "end")?.checked_add(1)? == start
        && start > 0
        && start < end
        && end <= 128 * 1024
        && end <= field(item, "contentLength")?)
    .then_some((start, end))
}
#[cfg(test)]
#[test]
fn rejects_overlapping_or_oversized_index_hints() {
    let mut v = serde_json::json!({"contentLength":"800000","initRange":{"start":"0","end":"799"},"indexRange":{"start":800,"end":3200}});
    assert_eq!(ranges(&v), Some((800, 3201)));
    v["indexRange"]["start"] = 799.into();
    assert!(ranges(&v).is_none());
    v["indexRange"]["start"] = 800.into();
    v["indexRange"]["end"] = u64::MAX.into();
    assert!(ranges(&v).is_none());
}
