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

// YouTube supplies a microsecond revision per audio representation. Keep the
// full value for renewal even though HTTP dates have only second precision.
#[derive(Clone, Copy, PartialEq, Eq)]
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
fn aac_lc(mime: &str) -> bool {
    let mut parts = mime.split(';').map(str::trim);
    if !parts
        .next()
        .is_some_and(|m| m.eq_ignore_ascii_case("audio/mp4"))
    {
        return false;
    }
    parts.filter_map(|p| p.split_once('=')).any(|(key, value)| {
        let value = value.trim();
        let codec = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        key.trim().eq_ignore_ascii_case("codecs") && codec.eq_ignore_ascii_case("mp4a.40.2")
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

// Only accept already-direct, non-DRM AAC URLs. If access is denied or the
// response contains ciphered-only formats, return a typed failure; do not
// retry with another identity, forge tokens, or bypass the restriction.
pub(super) fn select_direct_audio(value: &Value) -> Result<(StreamTicket, Option<AudioVersion>)> {
    check_playability(value)?;
    let formats = value["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or(ProviderError::NoDirectAudio)?;
    let mut selected: Option<(StreamTicket, Option<AudioVersion>)> = None;
    let mut preferred = false;
    let mut expired = false;
    let mut protected = false;
    let mut ciphered = false;
    let mut malformed = false;
    for item in formats {
        if !item["mimeType"].as_str().is_some_and(aac_lc) {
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
        if selected
            .as_ref()
            .is_none_or(|(prev, _)| (primary, bitrate) > (preferred, prev.bitrate))
        {
            preferred = primary;
            selected = Some((ticket, AudioVersion::parse(item, &parsed)));
        }
    }
    selected.ok_or(if protected {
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
