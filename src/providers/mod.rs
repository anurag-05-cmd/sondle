//! Provider-neutral contract shared by catalog adapters and the audio engine.
pub mod catalog;
pub mod direct;
#[cfg(windows)]
pub mod external;
pub mod youtube;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    InvalidInput,
    Network,
    TransientNetwork,
    HttpUnauthorized,
    HttpForbidden,
    /// A single media range was refused, distinct from a player API denial.
    MediaForbidden,
    /// The provider removed the signed resource or it no longer exists.
    MediaGone,
    LoginRequired,
    BotVerificationRequired,
    AgeVerificationRequired,
    Unplayable,
    PlayerError,
    LiveStreamOffline,
    UnsupportedPlayerStatus,
    RateLimited,
    Upstream(u16),
    OversizedResponse,
    InvalidResponse,
    BootstrapMissing,
    ProtectedAudio,
    CipheredAudio,
    NoDirectAudio,
    CatalogIo,
    UnsupportedCatalogVersion,
    UnknownTrack,
    ExpiredTicket,
    ResolverMissing,
    ResolverTimeout,
    ResolverFailed,
    ResolverOutputTooLarge,
    ResolverProcessControl,
}

impl ProviderError {
    /// A completed access decision must survive cancellation of the caller
    /// that happened to own a shared lookup. Transport failures are local.
    pub fn is_access_refusal(self) -> bool {
        matches!(
            self,
            Self::HttpUnauthorized
                | Self::HttpForbidden
                | Self::MediaForbidden
                | Self::LoginRequired
                | Self::BotVerificationRequired
                | Self::AgeVerificationRequired
                | Self::RateLimited
                | Self::ProtectedAudio
                | Self::CipheredAudio
        )
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ProviderError {}

pub type Result<T> = std::result::Result<T, ProviderError>;

/// Deliberately no Debug implementation: a URL may contain a signed ticket.
#[derive(Clone)]
pub struct StreamTicket {
    pub url: String,
    pub bitrate: u64,
    pub expires_at: Option<u64>,
    pub headers: reqwest::header::HeaderMap,
}

pub trait MusicProvider {
    fn search(&mut self, query: &str) -> Result<Vec<Track>>;
}

/// Catalog-independent Stage 2. Implementations must not log stream tickets.
pub trait StreamResolver {
    fn resolve(&mut self, id: &str) -> Result<StreamTicket>;
}

impl StreamTicket {
    pub fn ensure_fresh(&self) -> Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| ProviderError::InvalidResponse)?
            .as_secs();
        if self
            .expires_at
            .is_some_and(|expiry| expiry <= now.saturating_add(30))
        {
            return Err(ProviderError::ExpiredTicket);
        }
        Ok(())
    }
}
