use crate::providers::ProviderError;
use std::io::Read;
pub struct Episode {
    pub url: String,
    pub length: u64,
}

// A local, explicitly supplied feed is metadata. Opening it must not follow
// arbitrary links, read a DTD, parse unbounded nesting or fetch other items.
pub fn enclosure(reader: impl Read, episode: usize) -> Result<Episode, ProviderError> {
    use ProviderError::*;
    use quick_xml::events::Event;
    let mut data = Vec::new();
    const CAP: u64 = 512 * 1024;
    reader
        .take(CAP + 1)
        .read_to_end(&mut data)
        .map_err(|_| CatalogIo)?;
    if data.len() as u64 > CAP {
        return Err(OversizedResponse);
    }
    let text = std::str::from_utf8(&data).map_err(|_| InvalidResponse)?;
    let mut xml = quick_xml::Reader::from_str(text);
    let mut depth = 0usize;
    let mut elements = 0usize;
    loop {
        match xml.read_event().map_err(|_| InvalidResponse)? {
            Event::Start(_) => {
                depth += 1;
                elements += 1;
            }
            Event::Empty(_) => elements += 1,
            Event::End(_) => depth = depth.checked_sub(1).ok_or(InvalidResponse)?,
            Event::DocType(_) => return Err(InvalidResponse),
            Event::Decl(decl)
                if decl
                    .encoding()
                    .is_some_and(|v| !v.is_ok_and(|s| s.eq_ignore_ascii_case(b"utf-8"))) =>
            {
                return Err(InvalidResponse);
            }
            Event::Eof if depth == 0 => break,
            Event::Eof => return Err(InvalidResponse),
            _ => (),
        }
        if depth > 32 || elements > 8192 {
            return Err(OversizedResponse);
        }
    }
    let channel = rss::Channel::read_from(&data[..]).map_err(|_| InvalidResponse)?;
    let item = channel
        .items()
        .get(episode.checked_sub(1).ok_or(InvalidInput)?)
        .ok_or(UnknownTrack)?;
    let enc = item.enclosure().ok_or(NoDirectAudio)?;
    if !matches!(
        enc.mime_type(),
        "audio/wav"
            | "audio/x-wav"
            | "audio/mp4"
            | "audio/aac"
            | "audio/x-m4a"
            | "audio/webm"
            | "audio/flac"
            | "audio/x-flac"
    ) {
        return Err(NoDirectAudio);
    }
    let length = enc
        .length()
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(InvalidResponse)?;
    let raw = enc.url();
    let url = reqwest::Url::parse(raw).map_err(|_| InvalidResponse)?;
    if raw.len() > 8192
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.as_str() != raw
        || url.host_str().is_none()
    {
        return Err(InvalidResponse);
    }
    Ok(Episode {
        url: raw.to_owned(),
        length,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_enclosure_only_and_no_credentials() {
        let xml = r#"<rss version="2.0"><channel><title>Test</title><link>https://example.org/</link><description>Test</description>
            <item><title>One</title></item><item><title>Two</title><enclosure url="https://example.org/b.wav" length="1234" type="audio/wav"/></item></channel></rss>"#;
        assert!(matches!(
            enclosure(xml.as_bytes(), 1),
            Err(ProviderError::NoDirectAudio)
        ));
        let item = enclosure(xml.as_bytes(), 2).unwrap();
        assert_eq!(
            (item.url.as_str(), item.length),
            ("https://example.org/b.wav", 1234)
        );
        for wrong in [
            "http://example.org/",
            "https://user@example.org/",
            "file:///",
        ] {
            assert!(enclosure(xml.replace("https://example.org/", wrong).as_bytes(), 2).is_err())
        }
        assert!(matches!(
            enclosure(&vec![0; 524289][..], 1),
            Err(ProviderError::OversizedResponse)
        ));
        assert!(matches!(
            enclosure("<nested>".repeat(33).as_bytes(), 1),
            Err(ProviderError::OversizedResponse)
        ));
    }
}
