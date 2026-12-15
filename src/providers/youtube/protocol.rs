use super::{ProviderError, Result};

pub(super) fn check_status(status: u16) -> Result<()> {
    match status {
        200 => Ok(()),
        401 => Err(ProviderError::HttpUnauthorized),
        403 => Err(ProviderError::HttpForbidden),
        429 => Err(ProviderError::RateLimited),
        code => Err(ProviderError::Upstream(code)),
    }
}

// Both catalog operations are read-only. Retry at most once on a transient
// connection failure or a narrowly defined temporary HTTP response. Never
// retry authentication, forbidden, rate limits or player-level denials.
fn transient(error: ProviderError) -> bool {
    matches!(
        error,
        ProviderError::TransientNetwork | ProviderError::Upstream(408 | 500 | 502 | 503 | 504)
    )
}

pub(super) fn retry_once<T>(
    mut attempt: impl FnMut() -> Result<T>,
    pause: impl FnOnce(),
) -> Result<T> {
    match attempt() {
        Err(error) if transient(error) => {
            pause();
            attempt()
        }
        result => result,
    }
}

pub(super) fn append(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if chunk.len() > limit.saturating_sub(bytes.len()) {
        return Err(ProviderError::OversizedResponse);
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

pub(super) fn find_client_version(page: &str) -> Option<String> {
    // Prefer the structured configuration when the page exposes it.
    if let Some((_, tail)) = page.split_once("\"INNERTUBE_CONTEXT\"")
        && let Some(tail) = tail.trim_start().strip_prefix(':')
        && let Some(Ok(context)) = serde_json::Deserializer::from_str(tail.trim_start())
            .into_iter::<serde_json::Value>()
            .next()
        && context
            .pointer("/client/clientName")
            .and_then(serde_json::Value::as_str)
            == Some("WEB_REMIX")
        && let Some(version) = context
            .pointer("/client/clientVersion")
            .and_then(serde_json::Value::as_str)
            .filter(|version| valid_version(version))
    {
        return Some(version.to_owned());
    }
    [
        "\"INNERTUBE_CONTEXT_CLIENT_VERSION\"",
        "\"INNERTUBE_CLIENT_VERSION\"",
    ]
    .into_iter()
    .find_map(|key| {
        let (_, tail) = page.split_once(key)?;
        let tail = tail.trim_start().strip_prefix(':')?.trim_start();
        let tail = tail.strip_prefix('"')?;
        let (version, _) = tail.split_once('"')?;
        valid_version(version).then(|| version.to_owned())
    })
}

pub(super) fn valid_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && value.contains('.')
}

pub(super) fn music_version(script: &str) -> Result<String> {
    // Read the config object as JSON data without evaluating any JavaScript.
    let music = script
        .split_once("\"INNERTUBE_CLIENT_NAME\"")
        .and_then(|(_, tail)| tail.trim_start().strip_prefix(':'))
        .is_some_and(|value| value.trim_start().starts_with("\"WEB_REMIX\""));
    if !music || script.trim_start().starts_with('<') {
        return Err(ProviderError::BootstrapMissing);
    }
    find_client_version(script)
        .filter(|v| v.starts_with("1.20") && v.len() >= 12)
        .ok_or(ProviderError::BootstrapMissing)
}
