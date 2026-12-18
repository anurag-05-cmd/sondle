//! Observations only. No changes to the signed request, credential handling,
//! redirect policy, retry decision or representation validator.
use reqwest::header::{DATE, HeaderMap, PROXY_AUTHENTICATE, RETRY_AFTER, WWW_AUTHENTICATE};
use std::time::UNIX_EPOCH;

#[derive(Debug, PartialEq)]
struct Evidence {
    remaining_s: Option<u64>,
    challenge: bool,
    retry_after: bool,
    proxy_hint: bool,
}

fn evidence(url: &reqwest::Url, headers: &HeaderMap) -> Evidence {
    // Compare with the response clock, independently of the user's clock.
    // A missing Date is unknown, never equivalent to an expired ticket.
    let remaining_s = (|| {
        let mut dates = headers.get_all(DATE).iter();
        let date = httpdate::parse_http_date(dates.next()?.to_str().ok()?).ok()?;
        let mut fields = url.query_pairs().filter(|(key, _)| key == "expire");
        let expire = fields.next()?.1.parse::<u64>().ok()?;
        if fields.next().is_some() || dates.next().is_some() {
            return None;
        }
        Some(expire.saturating_sub(date.duration_since(UNIX_EPOCH).ok()?.as_secs()))
    })();
    Evidence {
        remaining_s,
        challenge: headers.contains_key(WWW_AUTHENTICATE),
        retry_after: headers.contains_key(RETRY_AFTER),
        proxy_hint: headers.contains_key(PROXY_AUTHENTICATE)
            || headers.contains_key("proxy-status"),
    }
}

pub(super) fn observe(
    response: &reqwest::Response,
    range: (u64, u64),
    validator: Option<&reqwest::header::HeaderValue>,
) {
    use crate::startup::{mark, measure};
    if !crate::startup::active() {
        return;
    }
    let refused = matches!(response.status().as_u16(), 401 | 403 | 429);
    let info = evidence(response.url(), response.headers());
    match info.remaining_s {
        Some(remaining) => measure("ticket_s_at_response_date", remaining),
        None => mark("ticket_clock_unknown"),
    }
    mark(match validator {
        None => "if_range_absent",
        Some(v) if super::strong_etag(v) => "if_range_etag",
        Some(_) => "if_range_date",
    });
    if refused {
        // Associate the refusal with its own request even when foreground
        // and read-ahead events are interleaved. Never serialize header values.
        measure("refused_start", range.0);
        measure("refused_end", range.1);
        measure("refused_auth_challenge", info.challenge.into());
        measure("refused_retry_after", info.retry_after.into());
        measure("refused_proxy_hint", info.proxy_hint.into());
        measure(
            "refused_empty_body",
            u64::from(response.content_length() == Some(0)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_clock_and_challenge_are_classified_without_values() {
        let url =
            reqwest::Url::parse("https://media.invalid/test?expire=21605&sig=secret").unwrap();
        let mut h = HeaderMap::new();
        assert_eq!(evidence(&url, &h).remaining_s, None);
        h.insert(DATE, "Thu, 01 Jan 1970 00:00:05 GMT".parse().unwrap());
        h.insert(WWW_AUTHENTICATE, "Bearer realm=secret".parse().unwrap());
        h.insert("proxy-status", "secret".parse().unwrap());
        h.insert(RETRY_AFTER, "60".parse().unwrap());
        let result = evidence(&url, &h);
        assert_eq!(
            result,
            Evidence {
                remaining_s: Some(21600),
                challenge: true,
                retry_after: true,
                proxy_hint: true
            }
        );
        assert!(!format!("{result:?}").contains("secret"));
        let ambiguous = reqwest::Url::parse("https://media.invalid/?expire=1&expire=2").unwrap();
        assert_eq!(evidence(&ambiguous, &h).remaining_s, None);
        let expired = reqwest::Url::parse("https://media.invalid/?expire=2").unwrap();
        assert_eq!(evidence(&expired, &h).remaining_s, Some(0));
        h.append(DATE, "Thu, 01 Jan 1970 00:00:05 GMT".parse().unwrap());
        assert_eq!(evidence(&url, &h).remaining_s, None);
    }
}
