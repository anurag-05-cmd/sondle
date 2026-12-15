//! Experimental private Music integration; no verification bypass or helper.
mod catalog;
mod protocol;
mod resolver;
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
    pub song: super::catalog::Song,
    pub ticket: StreamTicket,
}
struct Cached {
    created: Instant,
    recording: Recording,
}
impl Cached {
    fn fresh(&self) -> bool {
        self.created.elapsed() < Duration::from_secs(90)
            && self.recording.ticket.ensure_fresh().is_ok()
    }
}

fn parse_recording(id: &str, value: &serde_json::Value) -> Result<Recording> {
    let ticket = select_direct_audio(value)?;
    let meta = &value["videoDetails"];
    if meta["videoId"].as_str() != Some(id) {
        return Err(ProviderError::InvalidResponse);
    }
    if meta["isLive"] == true || meta["isLiveContent"] == true && meta["lengthSeconds"] == "0" {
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
    let secs = field("lengthSeconds")?
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=86400).contains(n))
        .ok_or(ProviderError::InvalidResponse)?;
    let artwork = meta["thumbnail"]["thumbnails"].as_array().and_then(|a| {
        a.iter()
            .rev()
            .find_map(|v| super::catalog::artwork_url(v["url"].as_str()?))
    });
    Ok(Recording {
        ticket,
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

    pub fn metrics(&self) -> (u64, u64) {
        (self.session.requests, self.session.bytes)
    }
    pub fn forget(&mut self, id: &str) {
        self.cache.retain(|item| item.recording.song.id != id);
    }
    pub fn recording(&mut self, id: &str, stop: Cancellation) -> Result<Recording> {
        if !valid_id(id) {
            return Err(ProviderError::InvalidInput);
        }
        stop.check().map_err(|_| ProviderError::ResolverFailed)?;
        self.cache.retain(Cached::fresh);
        if let Some(hit) = self.cache.iter().find(|v| v.recording.song.id == id) {
            return Ok(hit.recording.clone());
        }
        self.session.stop = stop;
        let response = self.session.request("player", json!({"videoId":id}));
        let previous = std::mem::take(&mut self.session.stop);
        previous
            .check()
            .map_err(|_| ProviderError::ResolverFailed)?;
        let recording = parse_recording(id, &response?)?;
        if recording.ticket.expires_at.is_some() {
            if self.cache.len() >= 4 {
                self.cache.pop_front();
            }
            self.cache.push_back(Cached {
                created: Instant::now(),
                recording: recording.clone(),
            });
        }
        Ok(recording)
    }
    /// Explicit songs-only catalog; does not resolve media or fall back to video search.
    pub fn search_songs(&mut self, query: &str) -> Result<Vec<Track>> {
        if query.trim().is_empty() || query.len() > 1024 || query.chars().any(char::is_control) {
            return Err(ProviderError::InvalidInput);
        }
        let value = self.session.request(
            "search",
            json!({"query": query, "params": "EgWKAQIIAQ%3D%3D"}),
        )?;
        parse_songs(&value)
    }
}

impl MusicProvider for LeanProvider {
    fn search(&mut self, query: &str) -> Result<Vec<Track>> {
        if query.trim().is_empty() || query.len() > 128 {
            return Err(ProviderError::InvalidInput);
        }
        let value = self.session.request(
            "search",
            json!({"query": query, "params": "EgWKAQIIAQ%3D%3D"}),
        )?;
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
