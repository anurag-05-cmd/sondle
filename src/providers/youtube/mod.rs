//! Native Music integration. Direct unprotected AAC and Opus streams.
mod catalog;
mod protocol;
mod resolver;
pub(crate) use resolver::media_redirect;
mod session;

use super::{MusicProvider, ProviderError, Result, StreamResolver, StreamTicket, Track};
use crate::transport::Cancellation;
use catalog::{parse_search, parse_songs, valid_id};
use resolver::select_direct_audio;
use serde_json::json;
use session::Session;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
#[derive(Clone)]
pub struct Recording {
    created: Instant,
    pub song: super::catalog::Song,
    pub ticket: StreamTicket,
    version: Option<resolver::AudioVersion>,
    pub index: Option<(u64, u64)>,
    pub webm: bool,
    backup: Option<resolver::Choice>,
    pub denial: crate::transport::TicketDenial,
    // Selected by Studio's existing trusted-host, language and ID checks.
    pub captions: std::sync::Arc<serde_json::Value>,
}
impl Recording {
    pub fn alternative(&self) -> Option<Self> {
        if self.denial.get().is_some() {
            return None;
        }
        let alt = self.backup.as_ref()?;
        alt.ticket.ensure_fresh().ok()?;
        Some(Self {
            ticket: alt.ticket.clone(),
            version: alt.version,
            index: alt.index,
            webm: alt.webm,
            backup: None,
            ..self.clone()
        })
    }
    pub fn same_audio(&self, other: &Self) -> bool {
        self.webm == other.webm
            && self.song.id == other.song.id
            && self.song.duration_ms == other.song.duration_ms
            && self.ticket.bitrate == other.ticket.bitrate
            && self.version.is_some()
            && self.ticket.headers == other.ticket.headers
            && self.version == other.version
    }

    pub fn open_audio(
        &self,
        stop: Cancellation,
    ) -> std::io::Result<crate::transport::ResumableReader> {
        self.open_for(stop, None)
    }

    pub fn open_playback(
        &self,
        stop: Cancellation,
    ) -> std::io::Result<crate::transport::ResumableReader> {
        self.open_for(stop, Some(self.ticket.bitrate))
    }

    fn open_for(
        &self,
        stop: Cancellation,
        rate: Option<u64>,
    ) -> std::io::Result<crate::transport::ResumableReader> {
        crate::startup::measure("ticket_age_ms", self.created.elapsed().as_millis() as u64);
        let expected = self.version.map(|v| {
            // Process-local equality only. No reusable identifier, URL, header or visitor.
            use std::hash::{BuildHasher, RandomState};
            static SALT: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
            if crate::startup::active() {
                let key = SALT.get_or_init(RandomState::new).hash_one((
                    self.song.id.as_str(),
                    v,
                    self.ticket.bitrate,
                ));
                crate::startup::measure("representation_local", key);
            }
            let date = std::time::UNIX_EPOCH + Duration::from_micros(v.modified_us);
            (v.length, httpdate::fmt_http_date(date))
        });
        crate::transport::ResumableReader::open_ticket(
            &self.ticket.url,
            stop,
            self.ticket.headers.clone(),
            expected,
            self.denial.clone(),
            rate,
        )
    }
}
struct Cached {
    created: Instant,
    recording: Recording,
}
impl Cached {
    fn fresh(&self) -> bool {
        self.recording.denial.get().is_none()
            && self.created.elapsed() < Duration::from_secs(15 * 60)
            && self.recording.ticket.ensure_fresh().is_ok()
    }
}

pub(crate) fn parse_recording(id: &str, value: &serde_json::Value) -> Result<Recording> {
    let (selected, backup) = select_direct_audio(value)?;
    let meta = &value["videoDetails"];
    if meta["videoId"].as_str() != Some(id) {
        return Err(ProviderError::InvalidResponse);
    }
    if meta["isLive"] == true
        || meta["isLiveContent"] == true
            && (meta["lengthSeconds"] == "0" || meta["lengthSeconds"] == 0)
    {
        return Err(ProviderError::Unplayable);
    }
    let field = |key: &str| -> Result<String> {
        meta[key]
            .as_str()
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control())
                    .take(200)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .ok_or(ProviderError::InvalidResponse)
    };
    let length = &meta["lengthSeconds"];
    let secs = length
        .as_u64()
        .or_else(|| length.as_str()?.parse().ok())
        .filter(|n| (1..=86400).contains(n))
        .ok_or(ProviderError::InvalidResponse)?;
    let artwork = meta["thumbnail"]["thumbnails"].as_array().and_then(|a| {
        a.iter()
            .rev()
            .find_map(|v| super::catalog::artwork_url(v["url"].as_str()?))
    });
    let mut tracks = serde_json::Map::new();
    if let Some(rows) = value
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(serde_json::Value::as_array)
    {
        for row in rows.iter().take(12) {
            let Some(lang) = row["languageCode"].as_str().filter(|l| {
                l.len() <= 20
                    && !l.is_empty()
                    && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }) else {
                continue;
            };
            let Some(raw) = row["baseUrl"].as_str().filter(|s| s.len() <= MAX_URL) else {
                continue;
            };
            // Never rewrite a signed URL or request translations.
            if !reqwest::Url::parse(raw)
                .is_ok_and(|u| u.query_pairs().any(|(k, v)| k == "fmt" && v == "json3"))
            {
                continue;
            }
            let key = if row["kind"] == "asr" {
                format!("{lang}-orig")
            } else {
                lang.to_owned()
            };
            tracks.insert(key, json!({"ext":"json3","url":raw}));
        }
    }
    Ok(Recording {
        created: Instant::now(),
        denial: Default::default(),
        ticket: selected.ticket,
        version: selected.version,
        index: selected.index,
        webm: selected.webm,
        backup,
        captions: std::sync::Arc::new(
            json!({"id":id,"duration":secs,"requested_subtitles":tracks}),
        ),
        song: super::catalog::Song {
            id: id.to_owned(),
            title: field("title")?,
            artist: field("author")?,
            duration_ms: Some(secs * 1000),
            artwork,
            album: None,
        },
    })
}

const MAX_TRACKS: usize = 20;
const MAX_URL: usize = 8192;

pub struct LeanProvider {
    session: Session,
    cache: VecDeque<Cached>,
}

impl LeanProvider {
    pub fn new() -> Result<Self> {
        Ok(Self {
            session: Session::new()?,
            cache: VecDeque::new(),
        })
    }

    pub fn prime_visitor(stop: Cancellation) -> Result<()> {
        let mut session = Session::new()?;
        session.stop = stop;
        session.ensure_visitor()
    }
    pub fn metrics(&self) -> (u64, u64) {
        (self.session.requests, self.session.bytes)
    }
    pub fn cached(&self, id: &str) -> Option<&Recording> {
        self.cache
            .iter()
            .find(|v| {
                v.recording.song.id == id
                    && v.fresh()
                    && self
                        .session
                        .visitor_start()
                        .is_some_and(|at| at <= v.created)
            })
            .map(|v| &v.recording)
    }
    fn remember(&mut self, recording: &Recording) {
        if recording.ticket.expires_at.is_some() {
            if self.cache.len() >= 4 {
                crate::startup::mark("ticket_eviction");
                self.cache.pop_front();
            }
            crate::startup::measure("ticket_count", self.cache.len() as u64 + 1);
            self.cache.push_back(Cached {
                created: Instant::now(),
                recording: recording.clone(),
            });
        }
    }
    pub fn recording(&mut self, id: &str, stop: Cancellation) -> Result<Recording> {
        if !valid_id(id) {
            return Err(ProviderError::InvalidInput);
        }
        stop.check().map_err(|_| ProviderError::ResolverFailed)?;
        let visitor = self.session.visitor_start();
        self.cache
            .retain(|v| visitor.is_some_and(|at| at <= v.created) && v.fresh());
        if let Some(index) = self.cache.iter().position(|v| v.recording.song.id == id) {
            crate::startup::mark("ticket_hit");
            // Promote without extending either validity window.
            let hit = self.cache.remove(index).expect("index from current cache");
            let result = hit.recording.clone();
            self.cache.push_back(hit);
            return Ok(result);
        }
        crate::startup::mark("ticket_miss");
        self.session.stop = stop;
        let result = self
            .session
            .player(id)
            .and_then(|response| parse_recording(id, &response));
        let previous = std::mem::take(&mut self.session.stop);
        // The caller may cancel just after a player or verification reply.
        // Preserve that decision for listeners without caching cancelled work.
        if let Err(reason) = result
            && reason.is_access_refusal()
        {
            return Err(reason);
        }
        previous
            .check()
            .map_err(|_| ProviderError::ResolverFailed)?;
        let recording = result?;
        self.remember(&recording);
        Ok(recording)
    }
    /// Explicit songs-only catalog; does not resolve media or fall back to video search.
    pub fn search_songs(&mut self, query: &str) -> Result<Vec<Track>> {
        if query.trim().is_empty() || query.len() > 1024 || query.chars().any(char::is_control) {
            return Err(ProviderError::InvalidInput);
        }
        let value = self
            .session
            .search(json!({"query": query, "params": "EgWKAQIIAQ%3D%3D"}))?;
        parse_songs(&value)
    }
}

impl MusicProvider for LeanProvider {
    fn search(&mut self, query: &str) -> Result<Vec<Track>> {
        if query.trim().is_empty() || query.len() > 128 {
            return Err(ProviderError::InvalidInput);
        }
        let value = self
            .session
            .search(json!({"query": query, "params": "EgWKAQIIAQ%3D%3D"}))?;
        parse_search(&value)
    }
}

impl StreamResolver for LeanProvider {
    fn resolve(&mut self, id: &str) -> Result<StreamTicket> {
        if !valid_id(id) {
            return Err(ProviderError::InvalidInput);
        }
        Ok(self.recording(id, Cancellation::default())?.ticket)
    }
}

#[cfg(test)]
mod tests;
