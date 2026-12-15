use super::protocol::{append, check_status, find_client_version, retry_once, valid_version};
use super::{ProviderError, Result};
use crate::transport::Cancellation;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::time::Duration;

const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_BOOTSTRAP: usize = 2 * 1024 * 1024;
const HOME: &str = "https://music.youtube.com/";

pub(super) struct Session {
    runtime: tokio::runtime::Runtime,
    client: Client,
    pub requests: u64,
    pub bytes: u64,
    pub stop: Cancellation,
    version: Option<String>,
}

impl Session {
    /// No network request or JS runtime until the first search/resolve.
    pub(super) fn new() -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .pool_max_idle_per_host(1)
            .redirect(reqwest::redirect::Policy::none())
            .pool_idle_timeout(Duration::from_secs(45))
            .retry(reqwest::retry::never())
            .https_only(true)
            .user_agent("Sondle/0.1 (native provider experiment)")
            .build()
            .map_err(|_| ProviderError::Network)?;
        Ok(Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| ProviderError::Network)?,
            requests: 0,
            bytes: 0,
            stop: Cancellation::default(),
            client,
            version: None,
        })
    }

    fn fetch(&mut self, req: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
        retry_once(
            || {
                self.stop
                    .check()
                    .map_err(|_| ProviderError::ResolverFailed)?;
                let request = req.try_clone().ok_or(ProviderError::InvalidInput)?;
                self.requests += 1;
                let received = &mut self.bytes;
                let response = async {
                    let mut r = request.send().await.map_err(|e| {
                        if e.is_timeout() || e.is_connect() {
                            ProviderError::TransientNetwork
                        } else {
                            ProviderError::Network
                        }
                    })?;
                    check_status(r.status().as_u16())?;
                    if r.content_length().is_some_and(|n| n > limit as u64) {
                        return Err(ProviderError::OversizedResponse);
                    }
                    let mut bytes = Vec::new();
                    while let Some(chunk) = r.chunk().await.map_err(|_| ProviderError::Network)? {
                        *received += chunk.len() as u64;
                        append(&mut bytes, &chunk, limit)?;
                    }
                    Ok(bytes)
                };
                self.runtime
                    .block_on(self.stop.run(async { Ok(response.await) }))
                    .map_err(|_| ProviderError::ResolverFailed)?
            },
            || std::thread::sleep(Duration::from_millis(150)),
        )
    }

    fn version(&mut self) -> Result<&str> {
        if self.version.is_none() {
            let bytes = self.fetch(
                self.client.get(HOME).header("Accept", "text/html"),
                MAX_BOOTSTRAP,
            )?;
            let page = std::str::from_utf8(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
            // A pinned public client version is an explicit test configuration,
            // not an automatic fallback across identities or access controls.
            // Do not use it after an HTTP denial or a rate limit.
            let fallback = std::env::var("VELOCE_MUSIC_CLIENT_VERSION").ok();
            self.version = Some(
                find_client_version(page)
                    .or_else(|| fallback.filter(|version| valid_version(version)))
                    .ok_or(ProviderError::BootstrapMissing)?,
            );
        }
        self.version
            .as_deref()
            .ok_or(ProviderError::InvalidResponse)
    }

    pub(super) fn request(&mut self, endpoint: &str, mut body: Value) -> Result<Value> {
        let version = self.version()?.to_owned();
        body["context"] = json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": version.as_str(),
                "hl": "en"
            }
        });
        let body = body.to_string();
        let request = self
            .client
            .post(format!("{HOME}youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("Content-Type", "application/json")
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", version.as_str())
            .header("Origin", "https://music.youtube.com")
            .body(body);
        let bytes = self.fetch(request, MAX_RESPONSE)?;
        serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)
    }
}
