//! Select a source once per operation. There is deliberately no failover
//! across providers or client identities. Sondle owns cache, seeks and PCM.
use crate::media::{self, Cancel, Prepared};
use veloce::podcast::enclosure;
use veloce::{providers::ProviderError, startup, transport::ResumableReader};

pub(crate) enum StreamingBackend<'a> {
    NativeYouTube(&'a str),
    Direct(&'a str),
    Podcast { path: &'a str, episode: usize },
}

impl<'a> StreamingBackend<'a> {
    pub(crate) fn remote(input: &'a str) -> Result<Self, ProviderError> {
        if let Some(rest) = input.strip_prefix("rss:") {
            let (slot, path) = rest.split_once(':').ok_or(ProviderError::InvalidInput)?;
            let episode = slot
                .parse()
                .ok()
                .filter(|n| (1..=512).contains(n))
                .ok_or(ProviderError::InvalidInput)?;
            if path.is_empty()
                || path.len() > 4096
                || path.contains("://")
                || path.starts_with(r"\\")
                || path.starts_with("//")
            {
                return Err(ProviderError::InvalidInput);
            }
            Ok(Self::Podcast { path, episode })
        } else {
            Ok(Self::Direct(input))
        }
    }

    pub(crate) fn open(self, token: Cancel) -> crate::Result<Prepared> {
        token.check()?;
        match self {
            Self::NativeYouTube(id) => {
                startup::mark("source_native_youtube");
                media::native_open(id, token)
            }
            Self::Direct(url) => {
                startup::mark("source_direct");
                Ok(media::http(ResumableReader::open(url, token)?))
            }
            Self::Podcast { path, episode } => {
                startup::mark("source_rss");
                let started = std::time::Instant::now();
                let file = std::fs::File::open(path).map_err(|_| ProviderError::CatalogIo)?;
                if !file.metadata()?.is_file() {
                    return Err(ProviderError::InvalidInput.into());
                }
                let item = enclosure(file, episode)?;
                startup::measure("rss_resolve_us", started.elapsed().as_micros() as u64);
                token.check()?;
                let stream = ResumableReader::open(&item.url, token)?;
                if stream.byte_len() != item.length {
                    return Err(ProviderError::InvalidResponse.into());
                }
                Ok(media::http(stream))
            }
        }
    }
}

#[test]
fn only_explicit_local_feed_selectors_are_accepted() {
    assert!(StreamingBackend::remote("rss:0:file").is_err());
    assert!(StreamingBackend::remote("rss:1:https://example.org/").is_err());
    assert!(matches!(
        StreamingBackend::remote("rss:2:C:/feeds/x.xml"),
        Ok(StreamingBackend::Podcast { episode: 2, .. })
    ));
}
