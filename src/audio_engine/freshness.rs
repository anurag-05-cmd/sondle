//! Private, in-memory reuse only inside one open, validated representation.
//! RFC 9111 sections 4.2 and 5.2. The earliest response deadline governs
//! the whole reader. We refetch instead of serving stale on error.
use reqwest::header::{CACHE_CONTROL, HeaderMap, VARY};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Policy {
    Fresh(Instant),
    NoStore,
    Validate,
    Stale,
    Invalid,
}
impl Policy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fresh(_) => "policy_fresh",
            Self::NoStore => "policy_no_store",
            Self::Validate => "policy_no_cache",
            Self::Stale => "policy_expired",
            Self::Invalid => "policy_invalid",
        }
    }
}
fn seconds(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}
fn unique<'a>(h: &'a HeaderMap, key: &'static str) -> Result<Option<&'a str>, ()> {
    let mut items = h.get_all(key).iter();
    let first = items
        .next()
        .map(|x| x.to_str().map_err(|_| ()))
        .transpose()?;
    if items.next().is_some() {
        return Err(());
    }
    Ok(first.map(str::trim))
}
fn dates(h: &HeaderMap, key: &'static str) -> Result<Option<SystemTime>, ()> {
    unique(h, key)?
        .map(|s| httpdate::parse_http_date(s).map_err(|_| ()))
        .transpose()
}
pub(super) fn evaluate(h: &HeaderMap, wall: SystemTime, now: Instant, delay: Duration) -> Policy {
    parse(h, wall, now, delay).unwrap_or(Policy::Invalid)
}
fn parse(h: &HeaderMap, wall: SystemTime, now: Instant, delay: Duration) -> Result<Policy, ()> {
    let mut max_age = None;
    let mut validation = false;
    for value in h.get_all(CACHE_CONTROL) {
        let raw = value.to_str().map_err(|_| ())?;
        // Never accidentally promote a quoted extension's contents into
        // an explicit lifetime. Ambiguous comma quoting fails closed.
        for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (name, value) = part
                .split_once('=')
                .map_or((part, None), |(k, v)| (k.trim(), Some(v.trim())));
            if name.is_empty() || name.bytes().any(|c| c.is_ascii_whitespace() || c == b'"') {
                return Err(());
            }
            if let Some(s) = value
                && s.contains('"')
                && !(s.starts_with('"')
                    && s.ends_with('"')
                    && s.len() > 1
                    && !s[1..s.len() - 1].contains('"'))
            {
                return Err(());
            }
            match name.to_ascii_lowercase().as_str() {
                "no-store" => return Ok(Policy::NoStore),
                "no-cache" => validation = true,
                "max-age" => {
                    let s = value.ok_or(())?;
                    let n = seconds(
                        s.strip_prefix('"')
                            .and_then(|x| x.strip_suffix('"'))
                            .unwrap_or(s),
                    )
                    .ok_or(())?;
                    if max_age.replace(n).is_some() {
                        return Err(());
                    }
                }
                "must-revalidate" if value.is_some() => return Err(()),
                // s-maxage and proxy-revalidate only constrain shared caches.
                _ => {}
            }
        }
    }
    if validation
        || h.get_all(VARY).iter().any(|v| {
            v.to_str()
                .map_or(true, |s| s.split(',').any(|n| n.trim() == "*"))
        })
    {
        return Ok(Policy::Validate);
    }
    let date = dates(h, "date")?.unwrap_or(wall);
    let age = unique(h, "age")?
        .map(|s| seconds(s).ok_or(()))
        .transpose()?
        .unwrap_or(0);
    let lifetime = if let Some(n) = max_age {
        Duration::from_secs(n)
    } else if let Some(expiry) = dates(h, "expires")? {
        expiry.duration_since(date).unwrap_or_default()
    } else {
        Duration::from_secs(300)
    }; // bounded heuristic for validated 206
    let current = wall
        .duration_since(date)
        .unwrap_or_default()
        .max(Duration::from_secs(age).saturating_add(delay));
    if current >= lifetime {
        return Ok(Policy::Stale);
    }
    let ttl = (lifetime - current).min(Duration::from_secs(3600));
    Ok(Policy::Fresh(now + ttl))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_freshness_matrix() {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000000);
        let now = Instant::now();
        let check = |cc: &[&str], age: &str, expires: &str| {
            let mut h = HeaderMap::new();
            h.insert(
                "date",
                httpdate::fmt_http_date(wall - Duration::from_secs(7))
                    .parse()
                    .unwrap(),
            );
            h.insert("age", age.parse().unwrap());
            if !expires.is_empty() {
                h.insert("expires", expires.parse().unwrap());
            }
            for x in cc {
                h.append(CACHE_CONTROL, x.parse().unwrap());
            }
            evaluate(&h, wall, now, Duration::from_secs(2))
        };
        let future = httpdate::fmt_http_date(wall + Duration::from_secs(20));
        let past = httpdate::fmt_http_date(wall - Duration::from_secs(4));
        assert_eq!(
            check(&["Private", "MAX-AGE=40, must-revalidate"], "9", &past),
            Policy::Fresh(now + Duration::from_secs(29))
        );
        assert_eq!(
            check(&["s-maxage=0, must-revalidate"], "0", &future),
            Policy::Fresh(now + Duration::from_secs(20))
        );
        assert_eq!(
            check(&["max-age=300", "no-store"], "0", ""),
            Policy::NoStore
        );
        assert_eq!(check(&["private,no-cache"], "0", &future), Policy::Validate);
        for (cc, age, exp) in [
            ("max-age=0", "0", ""),
            ("max-age=9", "7", ""),
            ("", "0", past.as_str()),
        ] {
            assert_eq!(check(&[cc], age, exp), Policy::Stale);
        }
        for cc in [
            "max-age=1,max-age=2",
            "max-age=-1",
            "max-age=bogus",
            "max-age",
            "max-age=+10",
        ] {
            assert_eq!(check(&[cc], "0", ""), Policy::Invalid);
        }
        assert_eq!(check(&["max-age=2"], "xyz", ""), Policy::Invalid);
        assert_eq!(check(&[], "0", "not a date"), Policy::Invalid);
    }
}
