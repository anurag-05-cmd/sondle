use super::protocol::{append, check_status, retry_once};
use super::{ProviderError, Result};
use crate::transport::Cancellation;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_BOOTSTRAP: usize = 128 * 1024;
const CONFIG: &str = "https://music.youtube.com/sw.js";
// One anonymous InnerTube player profile, separate from the Music catalogue.
// Versioned together. Never cycle profiles after a player or CDN refusal.
const VISITOR: &str = "https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false";
const PLAYER: &str = "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";
pub(super) const PLAYER_AGENT: &str =
    "com.google.visionos.youtube/1.04(RealityDevice17,1; U; CPU visionOS 26_6_0 like Mac OS X; US)";

fn nonce<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| ProviderError::ResolverFailed)?;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    Ok(bytes
        .into_iter()
        .map(|b| alphabet[(b & 63) as usize] as char)
        .collect())
}

fn player_context() -> Value {
    json!({"client":{
        "clientName":"VISIONOS","clientVersion":"1.04","clientScreen":"WATCH",
        "platform":"MOBILE","deviceMake":"Apple","deviceModel":"RealityDevice17,1",
        "osName":"visionOS","osVersion":"26.6.0.23O770","hl":"en"
    }})
}

fn visitor_data(reply: &Value) -> Result<String> {
    reply
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .filter(|s| (1..=2048).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned)
        .ok_or(ProviderError::InvalidResponse)
}

const HOME: &str = "https://music.youtube.com/";

pub(super) struct Session {
    generation: u64,
    runtime: &'static tokio::runtime::Runtime,
    client: Client,
    pub requests: u64,
    pub bytes: u64,
    pub stop: Cancellation,
    visitor: Option<(String, Instant)>,
    version: Option<(String, Instant)>,
}

impl Session {
    /// No network request or JS runtime until the first search/resolve.
    pub(super) fn new() -> Result<Self> {
        // Same anonymous profile, TLS and redirect restrictions in both
        // resolver lanes. No cookie store, login state or catalogue identity.
        static HTTP: OnceLock<Result<Client>> = OnceLock::new();
        let client = HTTP
            .get_or_init(|| {
                Client::builder()
                    .connect_timeout(Duration::from_secs(5))
                    .timeout(Duration::from_secs(15))
                    .pool_max_idle_per_host(2)
                    .redirect(reqwest::redirect::Policy::none())
                    .pool_idle_timeout(Duration::from_secs(90))
                    .retry(reqwest::retry::never())
                    .https_only(true)
                    .user_agent("Sondle (https://github.com/anurag-05-cmd/sondle)")
                    .build()
                    .map_err(|_| ProviderError::Network)
            })
            .clone()?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ok(Self {
            generation: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            runtime: crate::transport::runtime().map_err(|_| ProviderError::Network)?,
            requests: 0,
            bytes: 0,
            stop: Cancellation::default(),
            client,
            version: None,
            visitor: None,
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
                crate::startup::mark("resolver_request");
                let received = &mut self.bytes;
                let response = async {
                    let start = std::time::Instant::now();
                    let mut r = request.send().await.map_err(|e| {
                        if e.is_timeout() || e.is_connect() {
                            ProviderError::TransientNetwork
                        } else {
                            ProviderError::Network
                        }
                    })?;
                    crate::startup::measure(
                        "resolver_headers_us",
                        start.elapsed().as_micros() as u64,
                    );
                    crate::startup::measure("resolver_headers", r.status().as_u16().into());
                    check_status(r.status().as_u16())?;
                    if r.content_length().is_some_and(|n| n > limit as u64) {
                        return Err(ProviderError::OversizedResponse);
                    }
                    let mut bytes = Vec::new();
                    while let Some(chunk) = r.chunk().await.map_err(|e| {
                        if e.is_timeout() || e.is_body() {
                            ProviderError::TransientNetwork
                        } else {
                            ProviderError::Network
                        }
                    })? {
                        *received += chunk.len() as u64;
                        append(&mut bytes, &chunk, limit)?;
                    }
                    crate::startup::measure(
                        "resolver_response_us",
                        start.elapsed().as_micros() as u64,
                    );
                    crate::startup::measure("resolver_body", bytes.len() as u64);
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
        if self
            .version
            .as_ref()
            .is_none_or(|(_, at)| at.elapsed() >= Duration::from_secs(3600))
        {
            // Read only the public WEB_REMIX configuration. Never execute scripts,
            // substitute a different client or retry a refusal with another identity.
            let bytes = self.fetch(self.client.get(CONFIG), MAX_BOOTSTRAP)?;
            let script = std::str::from_utf8(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
            let version = super::protocol::music_version(script)?;
            self.version = Some((version, Instant::now()));
        }
        self.version
            .as_ref()
            .map(|(s, _)| s.as_str())
            .ok_or(ProviderError::InvalidResponse)
    }

    fn player_request(&self, endpoint: &str, body: Value) -> RequestBuilder {
        self.client
            .post(endpoint)
            .header("User-Agent", PLAYER_AGENT)
            .header("X-Goog-Api-Format-Version", "2")
            .header("Content-Type", "application/json")
            .body(body.to_string())
    }

    #[cfg(test)]
    pub(super) fn fixture_visitor(&mut self) {
        self.visitor = Some(("fixture".into(), Instant::now()));
    }

    pub(super) fn visitor_start(&self) -> Option<Instant> {
        self.visitor
            .as_ref()
            .and_then(|(_, at)| (at.elapsed() < Duration::from_secs(1800)).then_some(*at))
    }

    pub(super) fn ensure_visitor(&mut self) -> Result<()> {
        if self.visitor_start().is_some() {
            crate::startup::mark("visitor_hit");
            return Ok(());
        }
        // Only the anonymous playback identity participates. Concurrent
        // clients wait cancellably and share both success and short backoff.
        type Bootstrap = Option<(Result<String>, Instant)>;
        static VISITOR_FLIGHT: Mutex<Bootstrap> = Mutex::new(None);
        let mut slot = loop {
            self.stop
                .check()
                .map_err(|_| ProviderError::ResolverFailed)?;
            match VISITOR_FLIGHT.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(_)) => return Err(ProviderError::ResolverFailed),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(3)),
            }
        };
        if let Some((result, at)) = slot.as_ref() {
            let ttl = match result {
                Ok(_) => 1800,
                Err(ProviderError::TransientNetwork | ProviderError::Network) => 2,
                Err(_) => 60,
            };
            if at.elapsed() < Duration::from_secs(ttl) {
                crate::startup::mark("visitor_shared");
                self.visitor = Some((result.clone()?, *at));
                return Ok(());
            }
        }
        crate::startup::mark("visitor_start");
        let request = self.player_request(VISITOR, json!({"context":player_context()}));
        let response = self.fetch(request, MAX_BOOTSTRAP).and_then(|bytes| {
            let reply =
                serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
            visitor_data(&reply)
        });
        let now = Instant::now();
        // Keep the existing refusal backoff even if the initiating player
        // closes while the completed response is being published.
        if self.stop.check().is_ok()
            || matches!(response, Err(reason) if reason.is_access_refusal())
        {
            *slot = Some((response.clone(), now));
        }
        self.visitor = Some((response?, now));
        crate::startup::mark("visitor_ready");
        Ok(())
    }

    pub(super) fn player(&mut self, id: &str) -> Result<Value> {
        let mut context = player_context();
        crate::startup::measure("resolver_generation", self.generation);
        // HTTP is an immutable singleton even across new resolver sessions.
        crate::startup::measure("resolver_pool_generation", 1);
        self.ensure_visitor()?;
        if let Some(at) = self.visitor_start() {
            crate::startup::measure("visitor_age_ms", at.elapsed().as_millis() as u64);
        }
        let (visitor, _) = self
            .visitor
            .as_ref()
            .ok_or(ProviderError::InvalidResponse)?;
        context["client"]["visitorData"] = json!(visitor);
        let body = json!({"context":context, "videoId":id,"cpn":nonce::<16>()?});
        let request = self
            .player_request(PLAYER, body)
            .query(&[("id", id), ("t", &nonce::<12>()?)]);
        let data = self.fetch(request, MAX_RESPONSE)?;
        serde_json::from_slice(&data).map_err(|_| ProviderError::InvalidResponse)
    }

    pub(super) fn search(&mut self, mut body: Value) -> Result<Value> {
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
            .post(format!("{HOME}youtubei/v1/search?prettyPrint=false"))
            .header("Content-Type", "application/json")
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", version.as_str())
            .header("Origin", "https://music.youtube.com")
            .body(body);
        let bytes = self.fetch(request, MAX_RESPONSE)?;
        serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)
    }
}

#[test]
fn session_age_and_cancel_are_local_to_the_owner() {
    let mut a = Session::new().unwrap();
    let mut b = Session::new().unwrap();
    assert_ne!(a.generation, b.generation);
    a.visitor = Some(("fixture".into(), Instant::now() - Duration::from_secs(1801)));
    b.fixture_visitor();
    a.stop.cancel();
    assert!(a.visitor_start().is_none());
    assert!(a.ensure_visitor().is_err());
    assert!(b.ensure_visitor().is_ok());
    assert_eq!((a.requests, b.requests), (0, 0));
}
