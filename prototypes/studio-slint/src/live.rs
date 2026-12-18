// Production adapter for the exact approved Studio component.
// No second playback engine, no network requests on the UI thread.
mod podcasts {
    include!("podcasts.rs");
}
mod appearance {
    include!("appearance.rs");
}
mod history {
    include!("history.rs");
}
mod presence {
    include!("presence.rs");
}
mod accounts {
    include!("accounts.rs");
}
mod imports {
    include!("imports.rs");
}
mod cloud {
    include!("cloud.rs");
}
mod updates {
    include!("updates.rs");
}
mod ranking {
    include!("ranking.rs");
}
mod mixes {
    include!("mixes.rs");
}
mod timeline {
    include!("timeline.rs");
}
mod lyrics {
    include!("lyrics.rs");
}
mod live_art {
    include!("live_art.rs");
}
mod audio {
    include!("audio.rs");
}
mod desktop {
    include!("desktop.rs");
}
mod discovery {
    include!("discovery.rs");
}
pub(crate) mod downloads {
    include!("downloads.rs");
}
mod storage {
    include!("storage.rs");
}

use storage::Document;

use crate::media::Entry;
use crate::playlist::{Item, Playlist, Repeat};
use crate::session::{GuiPlayback, PlaybackCommand, PlaybackPhase, PlaybackSnapshot};
use sha2::Digest;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use veloce::providers::catalog::{self, CollectionRef, Song};

slint::include_modules!();

fn playback_message(reason: &str) -> &str {
    match reason {
        "ResolverMissing" => "Sondle could not start the catalogue.",
        "BootstrapMissing" => "YouTube Music configuration unavailable. Check for updates.",
        "CipheredAudio" => "This recording requires a signature the native player cannot process.",
        "ProtectedAudio" => "This recording requires protected playback.",
        "ExpiredTicket" => "The audio link expired. Select the track again.",
        "LiveStreamOffline" => "This live stream is offline.",
        "ResolverTimeout" => "Audio provider timed out",
        "MediaGone" => "This audio link is no longer available. Select the song again.",
        "MediaForbidden" => "YouTube refused this audio (403).",
        "HttpForbidden" => "YouTube denied access (403). Try another recording.",
        "HttpUnauthorized" => "YouTube needs authentication (401).",
        "BotVerificationRequired" => "YouTube requires verification",
        "LoginRequired" => "YouTube requires sign-in",
        "AgeVerificationRequired" => "Age verification required",
        "Unplayable" => "YouTube declined playback in Sondle.",
        "PlayerError" | "UnsupportedPlayerStatus" => "YouTube returned a player error.",
        "NoDirectAudio" => "No compatible AAC or Opus stream for this recording.",
        "OversizedResponse" => "The provider response exceeded the player’s size limit.",
        "Media I/O: NotFound" => "Audio file not found. Check its location.",
        "Media I/O: PermissionDenied" => "Access to the audio source was denied.",
        "Media I/O: TimedOut" => "The audio connection timed out. Press Play to resume.",
        "Upstream(408)" | "Upstream(500)" | "Upstream(502)" | "Upstream(503)" | "Upstream(504)" => {
            "YouTube is temporarily unavailable. Try again shortly."
        }
        "Network" => "Cannot reach the audio provider",
        "TransientNetwork" => "Provider temporarily unavailable. Try again shortly.",
        "RateLimited" => "Provider rate limit reached. Try later.",
        "ResolverProcessControl" => "Windows could not start the audio helper",
        "ResolverFailed" | "InvalidResponse" => "Could not resolve this recording",
        _ => reason,
    }
}

const MAX_LIKES: usize = 10_000;
const MAX_PLAYLIST_TRACKS: usize = crate::playlist::QUEUE_LIMIT;
const DRAWER_PAGE: usize = 32;
const MAX_PLAYLISTS: usize = 256;
const MAX_SAVED_COLLECTIONS: usize = 1024;
const LIBRARY_PAGE: usize = 40;
const COLLECTION_PAGE: usize = 16;
const MAX_KNOWN: usize = 128;
const MAX_LIBRARY_BYTES: u64 = 64 * 1024 * 1024;

type CatalogResponse = mpsc::Receiver<Result<Vec<u8>, String>>;
type SearchResult = Result<(Vec<CollectionRef>, Vec<Song>), String>;
type SearchCancel = std::sync::Arc<std::sync::atomic::AtomicBool>;
fn collection_category(mode: i32) -> &'static str {
    match mode {
        1 => "albums",
        2 => "playlists",
        3 => "artists",
        _ => "unknown",
    }
}
type SearchTask = (String, bool, mpsc::Receiver<SearchResult>);

#[derive(Clone)]
struct Record {
    item: Item,
    album: String,
}

#[derive(Clone)]
struct SavedList {
    name: String,
    description: String,
    cover: Option<String>,
    items: Vec<Item>,
}

#[derive(Clone)]
struct Group {
    name: String,
    subtitle: String,
    items: Vec<Item>,
    saved: Option<usize>,
    remote: Option<CollectionRef>,
}

// Keep Slint repeaters and their pointer/focus state alive across cover loads,
// playback ticks and other updates that leave the shape of the list intact.
fn sync_rows<T: Clone + PartialEq + 'static>(
    model: ModelRc<T>,
    rows: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    use slint::Model;
    if model.row_count() != rows.len() {
        replace(ModelRc::new(VecModel::from(rows)));
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

fn same_pick(a: &Item, b: &Item) -> bool {
    a.entry == b.entry
        || (!a.subtitle.is_empty()
            && ranking::family(&a.subtitle, &a.title).0 == ranking::family(&b.subtitle, &b.title).0)
}

impl Group {
    fn badge(&self) -> &'static str {
        match &self.remote {
            Some(r) if r.is_artist() => "ARTIST",
            Some(r) if r.album => "RELEASE",
            Some(_) => "PLAYLIST",
            None if self.saved.is_some() => "PLAYLIST",
            None => "MIX",
        }
    }

    fn summary(&self) -> Self {
        Self {
            name: self.name.clone(),
            subtitle: self.subtitle.clone(),
            items: if self.saved.is_none() && self.remote.is_none() {
                self.items.clone()
            } else {
                Vec::new()
            },
            saved: self.saved,
            remote: self.remote.clone(),
        }
    }
}

fn clock(ms: u64) -> SharedString {
    let sec = ms / 1000;
    format!("{}:{:02}", sec / 60, sec % 60).into()
}

fn repeat_mode(repeat: Repeat) -> i32 {
    match repeat {
        Repeat::Off => 0,
        Repeat::All => 1,
        Repeat::One => 2,
    }
}

fn same_items(a: &VecDeque<Item>, b: &VecDeque<Item>) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.entry == b.entry)
}

fn same_list(a: &Playlist, b: &Playlist) -> bool {
    a.current.as_ref().map(|i| &i.entry) == b.current.as_ref().map(|i| &i.entry)
        && same_items(&a.upcoming, &b.upcoming)
        && same_items(&a.history, &b.history)
        && a.repeat == b.repeat
        && a.shuffle == b.shuffle
}

fn cover_key(item: &Item) -> Option<String> {
    item.artwork
        .as_ref()
        .filter(|url| veloce::providers::catalog::artwork_url(url).is_some())
        .cloned()
        .or_else(|| match &item.entry {
            Entry::External(id) => Some(id.clone()),
            _ => None,
        })
}

fn to_json(item: &Item) -> Option<serde_json::Value> {
    // Never persist local private paths or expiring/signed stream URLs.
    let Entry::External(id) = &item.entry else {
        return None;
    };
    Some(serde_json::json!({
        "id": id, "title": item.title, "artist": item.subtitle,
        "artwork": item.artwork, "duration_ms": item.duration_ms
    }))
}

fn from_json(v: &serde_json::Value) -> Option<Item> {
    let id = v["id"].as_str()?;
    if !veloce::providers::catalog::valid_id(id) {
        return None;
    }
    Some(Item {
        entry: Entry::External(id.to_owned()),
        title: v["title"].as_str()?.chars().take(256).collect(),
        subtitle: v["artist"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(256)
            .collect(),
        artwork: v["artwork"]
            .as_str()
            .filter(|url| veloce::providers::catalog::artwork_url(url).is_some())
            .map(str::to_owned),
        duration_ms: v["duration_ms"]
            .as_u64()
            .filter(|ms| (1..=86_400_000).contains(ms)),
    })
}

fn read_items(v: &serde_json::Value, cap: usize) -> Vec<Item> {
    v.as_array()
        .into_iter()
        .flatten()
        .take(cap)
        .filter_map(from_json)
        .collect()
}

struct ViewContext {
    scroll: f32,
    query: SharedString,
    category: i32,
    show: Option<String>,
}
type Visit = (i32, Option<Group>, usize, i32, String, ViewContext);

#[derive(Default)]
struct Marks {
    rows: Vec<Entry>,
    chosen: std::collections::BTreeSet<usize>,
    anchor: Option<usize>,
}
impl Marks {
    fn click(&mut self, index: usize, range: bool, add: bool) {
        if index >= self.rows.len() {
            return;
        }
        if range {
            let start = self.anchor.unwrap_or(index);
            if !add {
                self.chosen.clear()
            }
            self.chosen.extend(start.min(index)..=start.max(index));
        } else {
            if !self.chosen.insert(index) {
                self.chosen.remove(&index);
            }
            self.anchor = Some(index);
        }
    }
}

struct State {
    audio: audio::Audio,
    downloads: downloads::Downloads,
    import: imports::Import,
    cloud: cloud::Cloud,
    updates: updates::Updates,
    taste: mixes::Taste,
    history_log: history::History,
    presence: presence::Presence,
    lyrics: lyrics::Panel,
    list: Playlist,
    playback: Option<GuiPlayback>,
    snapshot: Option<PlaybackSnapshot>,
    resume_ms: u64,
    last_checkpoint: Instant,
    checkpoint_digest: Option<[u8; 32]>,
    checkpoint_pending: bool,
    volume: f32,
    ui_zoom: i32,
    appearance: appearance::Appearance,
    appearance_due: Option<Instant>,
    results: Vec<Record>,
    local_hits: Vec<Item>,
    local_status: String,
    known: VecDeque<Record>,
    likes: Vec<Item>,
    playlists: Vec<SavedList>,
    saved_collections: Vec<CollectionRef>,
    remote_results: Vec<CollectionRef>,
    remote_job: Option<(String, String, CatalogResponse)>,
    remote_pending: Option<(String, String)>,
    remote_cache: VecDeque<(String, String, Instant, Vec<u8>)>,
    detail_status: String,
    library_page: usize,
    library_filter: String,
    sort_mode: i32,
    playlist_item: Option<Item>,
    cover_job: Option<(String, mpsc::Receiver<Option<String>>)>,
    deferred_render: bool,
    autoplay: bool,
    skip_failed: bool,
    autoplay_seen: HashSet<Entry>,
    shelf_groups: Vec<Group>,
    menu_group: Option<Group>,
    cleared: Option<(VecDeque<Item>, bool)>,
    back_pages: Vec<Visit>,
    forward_pages: Vec<Visit>,
    groups: Vec<Group>,
    detail: Option<Group>,
    registry: Vec<Item>,
    marks: Marks,
    radio_seed: Option<Item>,
    artwork: live_art::Art,
    row_pixels: u32,
    grid_pixels: u32,
    search: Option<SearchTask>,
    search_cancel: SearchCancel,
    suggest_cancel: SearchCancel,
    search_mode: i32,
    show_id: Option<String>,
    wanted_query: Option<String>,
    search_expand: bool,
    search_expanded: bool,
    search_cache: VecDeque<(String, bool, Instant, Vec<Song>)>,
    recent_searches: Vec<String>,
    suggest_due: Option<(String, Instant)>,
    suggest_job: Option<(String, CatalogResponse)>,
    search_suggestions: Vec<String>,
    search_status: String,
    notice_until: Option<Instant>,
    seek_pending: Option<u64>,
    seek_started: Instant,
    scrub_commits: u32,
    library_path: Option<PathBuf>,
    library_blocked: bool,
    session_blocked: bool,
    fixture: bool,
}

impl State {
    fn new(entries: Vec<Entry>, fixture: bool) -> Self {
        let library_path = if fixture {
            None
        } else {
            std::env::var_os("LOCALAPPDATA")
                .map(|p| PathBuf::from(p).join("SondleAudioV2").join("library.json"))
        };
        let mut state = Self {
            audio: audio::Audio::default(),
            downloads: downloads::Downloads::default(),
            import: imports::Import::default(),
            cloud: cloud::Cloud::default(),
            updates: updates::Updates::default(),
            taste: mixes::Taste::default(),
            history_log: Default::default(),
            presence: Default::default(),
            lyrics: lyrics::Panel::default(),
            list: Playlist::from_entries(entries),
            playback: None,
            snapshot: None,
            resume_ms: 0,
            last_checkpoint: Instant::now(),
            checkpoint_digest: None,
            checkpoint_pending: false,
            volume: 0.8,
            ui_zoom: 100,
            appearance: Default::default(),
            appearance_due: None,
            results: Vec::new(),
            local_hits: Vec::new(),
            local_status: String::new(),
            known: VecDeque::new(),
            likes: Vec::new(),
            playlists: Vec::new(),
            groups: Vec::new(),
            detail: None,
            registry: Vec::new(),
            marks: Marks::default(),
            radio_seed: None,
            artwork: Default::default(),
            row_pixels: 64,
            grid_pixels: 160,
            saved_collections: Vec::new(),
            remote_results: Vec::new(),
            remote_job: None,
            remote_pending: None,
            remote_cache: VecDeque::new(),
            detail_status: String::new(),
            library_page: 0,
            library_filter: String::new(),
            sort_mode: 0,
            playlist_item: None,
            cover_job: None,
            deferred_render: false,
            autoplay: !fixture,
            skip_failed: false,
            autoplay_seen: HashSet::new(),
            shelf_groups: Vec::new(),
            menu_group: None,
            cleared: None,
            back_pages: Vec::new(),
            forward_pages: Vec::new(),
            search: None,
            search_cancel: Default::default(),
            suggest_cancel: Default::default(),
            search_mode: 0,
            show_id: None,
            wanted_query: None,
            search_expand: false,
            search_expanded: false,
            search_cache: VecDeque::new(),
            recent_searches: Vec::new(),
            suggest_due: None,
            suggest_job: None,
            search_suggestions: Vec::new(),
            search_status: "Search for songs, artists or albums.".into(),
            notice_until: None,
            seek_pending: None,
            seek_started: Instant::now(),
            scrub_commits: 0,
            library_path,
            fixture,
            library_blocked: false,
            session_blocked: false,
        };
        if let Some(root) = state
            .library_path
            .as_deref()
            .and_then(std::path::Path::parent)
        {
            state.downloads.load(root, &serde_json::Value::Null);
        }
        state.load_library();
        state.load_session();
        state
    }

    fn load_library(&mut self) {
        let Some(path) = &self.library_path else {
            return;
        };
        let v = match Document::Library.load(path, !self.fixture) {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(_) => {
                self.library_blocked = true;
                return;
            }
        };
        self.lyrics.load_preferences(&v);
        self.history_log.disabled = v["history_disabled"] == true;
        self.presence.enabled = presence::ready() && v["discord"] == true;
        if !self.fixture
            && let Some(root) = path.parent()
        {
            self.downloads.load(root, &v["downloads"]);
        }
        if let Some(stats) = v["listening"].as_object() {
            for (key, value) in stats.iter().take(2048) {
                if catalog::valid_id(key)
                    && let Ok(row) = serde_json::from_value(value.clone())
                {
                    self.taste.stats.insert(key.clone(), row);
                }
            }
        }
        if let Some(rows) = v["episode_positions"].as_object() {
            for (id, value) in rows.iter().take(2048) {
                if catalog::valid_id(id)
                    && let Some(ms) = value.as_u64().filter(|n| *n <= 86_400_000)
                {
                    self.taste.episodes.insert(id.clone(), ms);
                }
            }
        }
        self.taste.hidden = v["hidden"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .filter(|id| catalog::valid_id(id))
            .take(2048)
            .map(str::to_owned)
            .collect();
        self.updates.mode = v["update_mode"].as_u64().unwrap_or(1).min(2) as u8;
        // Earlier builds persisted a false placeholder even when controls were disabled.
        self.updates.preview = v["preview_channel"]
            .as_bool()
            .unwrap_or(self.updates.preview);
        self.cloud.metadata = v["cloud"].clone();
        self.cloud.personal = v["personal_backup"].clone();
        self.cloud.manual = v["manual_backup"] == true;
        self.cloud.history = v["sync_history"].as_bool().unwrap_or(false);
        self.likes = read_items(&v["likes"], MAX_LIKES);
        self.list.history = read_items(&v["history"], crate::playlist::LIMIT).into();
        if self.history_log.disabled {
            self.history_log.preserved = Some(self.list.history.clone());
        }
        self.saved_collections = v["collections"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_SAVED_COLLECTIONS)
            .filter_map(CollectionRef::from_json)
            .collect();
        self.audio.load(&v["audio"]);
        self.volume = v["volume"]
            .as_f64()
            .map_or(0.8, |n| n.clamp(0.0, 1.0) as f32);
        self.appearance = serde_json::from_value(v["appearance"].clone()).unwrap_or_default();
        if let Some(zoom) = v["ui_zoom"]
            .as_i64()
            .filter(|z| matches!(*z, 90 | 100 | 110 | 120 | 130 | 140 | 150))
        {
            self.ui_zoom = zoom as i32;
        }
        self.skip_failed = v["skip_failed"].as_bool().unwrap_or(false);
        self.autoplay = v["autoplay"].as_bool().unwrap_or(!self.fixture);
        self.taste.hits = read_items(&v["search_matches"], 40);
        // Replay a small validated set at startup. Only look up new albums on a
        // deliberate Home visit, never simply because a profile was loaded.
        let albums: Vec<_> = v["home_albums"]
            .as_array()
            .into_iter()
            .flatten()
            .take(2)
            .filter_map(CollectionRef::from_json)
            .filter(|a| a.album)
            .collect();
        if !albums.is_empty() {
            self.remote_cache.push_back((
                "albums".into(),
                String::new(),
                Instant::now(),
                catalog::encode_collections(Ok(albums)).into_bytes(),
            ));
        }
        self.recent_searches = v["recent_searches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .filter(|x| catalog::valid_query(x))
            .take(20)
            .map(|x| x.chars().take(160).collect())
            .collect();
        self.playlists = v["playlists"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_PLAYLISTS)
            .filter_map(|p| {
                Some(SavedList {
                    name: p["name"].as_str()?.chars().take(64).collect(),
                    description: p["description"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .take(256)
                        .collect(),
                    cover: p["cover"]
                        .as_str()
                        .filter(|x| live_art::valid_cover_key(x))
                        .map(str::to_owned),
                    items: read_items(&p["items"], MAX_PLAYLIST_TRACKS),
                })
            })
            .collect();
    }

    fn save_library(&self) -> crate::Result<()> {
        let Some(path) = &self.library_path else {
            return Ok(());
        };
        if self.library_blocked {
            return Err("Library is read-only".into());
        }
        // Move the large arrays into the document. Passing prebuilt Value trees
        // through json! again duplicates every playlist and track string.
        use serde_json::{Value, json};
        let mut document = json!({
            "version": 2,
            "volume": self.volume,
            "audio":self.audio.document(),
            "ui_zoom": self.ui_zoom,
            "appearance": self.appearance,
            "autoplay": self.autoplay, "skip_failed": self.skip_failed,
            "update_mode":self.updates.mode,"preview_channel":self.updates.preview,
            "history_disabled":self.history_log.disabled,"discord":self.presence.enabled,
            "cloud":self.cloud.metadata,"sync_history":self.cloud.history,
            "personal_backup":self.cloud.personal,"manual_backup":self.cloud.manual,
            "recent_searches": self.recent_searches,
            "listening":self.taste.stats,"hidden":self.taste.hidden,"episode_positions":self.taste.episodes,
        });
        self.lyrics.save_preferences(&mut document);
        document["downloads"] = self.downloads.save();
        document["search_matches"] =
            Value::Array(self.taste.hits.iter().filter_map(to_json).collect());
        document["home_albums"] = Value::Array(
            self.remote_cache
                .iter()
                .rev()
                .filter(|(kind, _, _, _)| kind == "albums" || kind == "song-album")
                .filter_map(|(_, _, _, b)| catalog::decode_collections(b).ok())
                .flatten()
                .filter(|a| a.album)
                .take(2)
                .map(|a| a.to_json())
                .collect(),
        );
        document["likes"] = Value::Array(self.likes.iter().filter_map(to_json).collect());
        document["history"] = Value::Array(
            self.history_log
                .preserved
                .as_ref()
                .unwrap_or(&self.list.history)
                .iter()
                .filter_map(to_json)
                .collect(),
        );
        document["collections"] = Value::Array(
            self.saved_collections
                .iter()
                .map(CollectionRef::to_json)
                .collect(),
        );
        document["playlists"] = Value::Array(
            self.playlists
                .iter()
                .map(|playlist| {
                    let mut value = json!({
                        "name": playlist.name,
                        "description": playlist.description,
                        "cover": playlist.cover,
                    });
                    value["items"] =
                        Value::Array(playlist.items.iter().filter_map(to_json).collect());
                    value
                })
                .collect(),
        );
        let bytes = serde_json::to_vec(&document)?;
        drop(document);
        Document::Library.save(path, &bytes)?;
        Ok(())
    }

    fn session_path(&self) -> Option<PathBuf> {
        self.library_path
            .as_ref()
            .map(|p| p.with_file_name("session.json"))
    }

    fn load_session(&mut self) {
        let Some(path) = self.session_path() else {
            return;
        };
        let v = match Document::Session.load(&path, !self.fixture) {
            Ok(Some(value)) => value,
            Ok(None) => return,
            Err(_) => {
                self.session_blocked = true;
                return;
            }
        };
        if !self.fixture && (self.list.current.is_some() || !self.list.upcoming.is_empty()) {
            return;
        }
        self.list.upcoming = read_items(&v["upcoming"], crate::playlist::QUEUE_LIMIT).into();
        let current = from_json(&v["current"]);
        if let Some(item) = &current {
            self.list.upcoming.retain(|i| i.entry != item.entry);
        }
        self.list
            .restore_current(current, v["enrolled"].as_bool().unwrap_or(false));
        self.list.repeat = match v["repeat"].as_i64() {
            Some(1) => Repeat::All,
            Some(2) => Repeat::One,
            _ => Repeat::Off,
        };
        self.list.shuffle = v["shuffle"].as_bool().unwrap_or(false);
        self.resume_ms = if let Some(item) = &self.list.current {
            v["position_ms"]
                .as_u64()
                .unwrap_or(0)
                .min(item.duration_ms.unwrap_or(86_400_000))
                .min(86_400_000)
        } else {
            0
        };
        self.checkpoint_digest = None;
    }

    fn position_ms(&self) -> u64 {
        if self.list.current.is_none() {
            return 0;
        }
        if let Some(target) = self.seek_pending {
            return target;
        }
        self.snapshot
            .as_ref()
            .filter(|s| {
                self.list.current.is_some()
                    && s.list.current.as_ref().map(|i| &i.entry)
                        == self.list.current.as_ref().map(|i| &i.entry)
                    && s.played_ms > 0
            })
            .map_or(self.resume_ms, |s| s.played_ms)
    }

    fn remember_episode(&mut self) {
        if let Some(Item {
            entry: Entry::External(id),
            ..
        }) = &self.list.current
            && self.taste.episodes.contains_key(id)
        {
            let pos = self.position_ms();
            let resume = if self.history_log.disabled
                || self
                    .duration()
                    .is_some_and(|ms| pos.saturating_add(10_000) >= ms)
            {
                0
            } else {
                pos.min(86_400_000)
            };
            self.taste.episodes.insert(id.clone(), resume);
        }
    }
    fn checkpoint(&mut self) -> crate::Result<()> {
        self.remember_episode();
        self.last_checkpoint = Instant::now();
        self.checkpoint_pending = false;
        let Some(path) = self.session_path() else {
            return Ok(());
        };
        if self.session_blocked {
            return Err("Session is read-only".into());
        }
        let mut current = self.list.current.as_ref().and_then(to_json);
        if let Some(v) = &mut current
            && let Some(duration) = self.duration()
        {
            v["duration_ms"] = serde_json::json!(duration);
        }
        let mut document = serde_json::json!({
            "version": 1, "current": current,
            "position_ms": if current.is_some() { self.position_ms() } else { 0 },
            "enrolled": self.list.current_enrolled(), "shuffle": self.list.shuffle,
            "repeat": repeat_mode(self.list.repeat),
        });
        document["upcoming"] =
            serde_json::Value::Array(self.list.upcoming.iter().filter_map(to_json).collect());
        let bytes = serde_json::to_vec(&document)?;
        drop(document);
        let digest: [u8; 32] = sha2::Sha256::digest(&bytes).into();
        if self.checkpoint_digest == Some(digest) {
            return Ok(());
        }
        Document::Session.save(&path, &bytes)?;
        self.checkpoint_digest = Some(digest);
        Ok(())
    }

    fn notice(&mut self, ui: &Studio, text: &str) {
        ui.set_notice(text.into());
        self.notice_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn save(&mut self, ui: &Studio) {
        self.cloud.changed();
        if self.save_library().is_err() {
            self.notice(
                ui,
                "Could not save library; changes remain in this session.",
            );
        }
    }

    fn queue_edit(&mut self, change: impl FnOnce(&mut Playlist) -> bool) {
        let prior =
            (self.list.upcoming.len() <= 256).then(|| (self.list.upcoming.clone(), self.autoplay));
        self.edit(false, change);
        if prior
            .as_ref()
            .is_none_or(|(items, _)| !same_items(items, &self.list.upcoming))
        {
            self.cleared = prior;
        }
    }
    fn edit(&mut self, switch: bool, change: impl FnOnce(&mut Playlist) -> bool) -> bool {
        if switch {
            self.remember_episode();
            self.cleared = None;
        }
        self.checkpoint_pending = true;
        let before = self.list.current.as_ref().map(|i| i.entry.clone());
        let mut change = Some(change);
        if let Some(playback) = &self.playback {
            if let Some(list) = playback.edit(switch, |list| change.take().unwrap()(list)) {
                self.list = list;
                if before.as_ref() != self.list.current.as_ref().map(|i| &i.entry) {
                    self.resume_ms = 0;
                    self.snapshot = None;
                    self.seek_pending = None;
                }
                return true;
            }
            // A click racing the end of a session must not be silently lost.
            self.list = (*playback.snapshot().list).clone();
            self.playback.take();
            self.snapshot = None;
        }
        if let Some(change) = change {
            change(&mut self.list);
        }
        if before.as_ref() != self.list.current.as_ref().map(|i| &i.entry) {
            self.resume_ms = 0;
            self.snapshot = None;
            self.seek_pending = None;
        }
        true
    }

    fn start(&mut self) {
        if self.playback.is_some() {
            return;
        }
        if self.list.current.is_none() {
            self.list.advance(false);
        }
        if self.list.current.is_none() {
            return;
        }
        if let Some(item) = &self.list.current
            && !self.autoplay_seen.contains(&item.entry)
            && self.autoplay_seen.len() < MAX_LIKES
        {
            self.autoplay_seen.insert(item.entry.clone());
        }
        veloce::startup::mark("dispatch");
        self.playback = Some(GuiPlayback::start_configured(
            self.list.clone(),
            self.volume,
            self.fixture,
            self.resume_ms,
            self.audio.profile,
            self.skip_failed,
            self.audio.output.clone(),
        ));
        self.snapshot = None;
        self.seek_pending = None;
    }

    fn play_item(&mut self, mut item: Item) {
        self.downloads.local(&mut item);
        if self.downloads.local_only() && !crate::media::available_offline(&item.entry) {
            return;
        }
        if self.playback.as_ref().is_some_and(|p| {
            matches!(
                p.snapshot().phase,
                PlaybackPhase::Finished | PlaybackPhase::Failed(_)
            )
        }) {
            self.playback.take();
            self.snapshot = None;
        }
        if self
            .list
            .current
            .as_ref()
            .is_some_and(|i| i.entry == item.entry)
        {
            if let Some(playback) = &self.playback {
                playback.command(PlaybackCommand::Resume);
            } else {
                self.start();
            }
            return;
        }
        let resume = if let Entry::External(id) = &item.entry {
            self.taste.episodes.get(id).copied().unwrap_or(0)
        } else {
            0
        };
        if self.edit(true, |list| list.play_now(item)) {
            if !self.history_log.disabled && resume > 0 {
                self.resume_ms = resume;
                if let Some(active) = &self.playback {
                    active.command(PlaybackCommand::Seek(resume));
                }
            }
            self.start();
        }
    }

    fn command(&mut self, command: PlaybackCommand) {
        if command == PlaybackCommand::Next && !self.history_log.disabled {
            self.taste.observe(
                self.list.current.as_ref(),
                self.position_ms(),
                self.duration().unwrap_or(0),
                true,
            );
        }
        if matches!(command, PlaybackCommand::Next | PlaybackCommand::Previous) {
            self.history_log.finish("skip");
            self.resume_ms = 0;
            self.snapshot = None;
            self.seek_pending = None;
        }
        if let Some(playback) = &self.playback {
            playback.command(command);
            self.list = (*playback.snapshot().list).clone();
        } else if command == PlaybackCommand::Previous {
            if self.list.previous() {
                self.start();
            }
        } else if command == PlaybackCommand::Next {
            self.list.advance(false);
            self.start();
        }
    }

    fn toggle_play(&mut self) {
        if self.playback.as_ref().is_some_and(|p| {
            matches!(
                p.snapshot().phase,
                PlaybackPhase::Finished | PlaybackPhase::Failed(_)
            )
        }) {
            self.playback.take();
            self.snapshot = None;
        }
        if let Some(playback) = &self.playback {
            let cmd = if playback.snapshot().phase == PlaybackPhase::Paused {
                PlaybackCommand::Resume
            } else {
                PlaybackCommand::Pause
            };
            playback.command(cmd);
            self.snapshot = Some(playback.snapshot());
        } else {
            self.start();
        }
    }

    fn seek_to(&mut self, target: u64) {
        self.history_log.discontinuity();
        self.checkpoint_pending = true;
        let target = self.duration().map_or(target, |d| target.min(d));
        if let Some(playback) = &self.playback {
            playback.command(PlaybackCommand::Seek(target));
            self.seek_started = Instant::now();
            self.seek_pending = Some(target);
            self.snapshot = Some(playback.snapshot());
        } else if self.list.current.is_some() {
            self.resume_ms = target;
            self.snapshot = None;
            self.seek_pending = None;
        }
    }

    fn duration(&self) -> Option<u64> {
        self.list.current.as_ref()?;
        self.snapshot
            .as_ref()
            .filter(|s| {
                s.list.current.as_ref().map(|i| &i.entry)
                    == self.list.current.as_ref().map(|i| &i.entry)
            })
            .and_then(|s| s.duration_ms)
            .filter(|n| *n > 0)
            .or_else(|| self.list.current.as_ref().and_then(|i| i.duration_ms))
    }

    fn search(&mut self, ui: &Studio, query: String) {
        if self.downloads.offline && ui.get_page() != 13 {
            ui.set_page(13)
        }
        let query: String = query.trim().chars().take(256).collect();
        self.dismiss_search(ui);
        self.cancel_query();
        self.marks = Marks::default();
        if ui.get_page() == 13 {
            self.wanted_query = None;
            self.remote_pending = None;
            self.library_page = 0;
            ui.invoke_scroll_to_top();
            if query.is_empty() {
                self.local_hits.clear();
                match discovery::open_music() {
                    Ok(items) => {
                        self.local_hits = items;
                        self.local_status = "Open music from Wikimedia Commons. Search here to include your library.".into();
                    }
                    Err(_) => self.local_status = "Open music catalog unavailable.".into(),
                }
                return;
            }
            let (hits, limited) = discovery::search(self, &query);
            self.local_status = if limited {
                format!("Showing {} matches within the search limit", hits.len())
            } else {
                format!("{} matches on this device", hits.len())
            };
            self.local_hits = hits;
            return;
        }
        if query.is_empty() {
            self.wanted_query = None;
            self.remote_pending = None;
            self.results.clear();
            self.remote_results.clear();
            self.search_status = "Enter a search to find music.".into();
            return;
        }
        self.recent_searches
            .retain(|q| !q.eq_ignore_ascii_case(&query));
        self.recent_searches.insert(0, query.clone());
        self.recent_searches.truncate(20);
        // Search history is flushed alongside the next library edit or on close.
        self.detail = None;
        self.library_page = 0;
        if matches!(self.search_mode, 1..=3) {
            self.remote_pending = None;
            self.remote_results.clear();
            self.search_expand = false;
            self.search_expanded = false;
            ui.invoke_scroll_to_top();
            let mode = collection_category(self.search_mode);
            if let Some(rows) = self
                .remote_cache
                .iter()
                .rev()
                .find(|(kind, q, at, _)| {
                    kind == mode
                        && q.eq_ignore_ascii_case(&query)
                        && at.elapsed() < Duration::from_secs(300)
                })
                .and_then(|(_, _, _, b)| catalog::decode_collections(b).ok())
            {
                self.remote_results = rows;
                self.search_status = format!("{} collections found", self.remote_results.len());
                return;
            }
            // Paint matching recent rows of the same kind while a new query runs.
            let term = query.to_lowercase();
            for (_, _, _, bytes) in self
                .remote_cache
                .iter()
                .rev()
                .filter(|(kind, _, _, _)| kind == mode)
                .take(3)
            {
                for row in catalog::decode_collections(bytes).unwrap_or_default() {
                    if self.remote_results.len() < 8
                        && row.title.to_lowercase().contains(&term)
                        && !self.remote_results.iter().any(|r| r.id == row.id)
                    {
                        self.remote_results.push(row);
                    }
                }
            }
            self.search_status = "Searching collections…".into();
            self.wanted_query = Some(query);
            self.launch_search(ui);
            return;
        }
        ui.set_page(if self.search_mode == 7 { 10 } else { 1 });
        ui.invoke_scroll_to_top();
        self.remote_pending = None;
        self.results.clear();
        let key = format!(
            "{}:{}",
            self.search_mode,
            self.show_id.as_ref().unwrap_or(&query)
        );
        self.search_expand = false;
        self.search_expanded = false;
        if let Some((_, expanded, _, songs)) = self
            .search_cache
            .iter()
            .rev()
            .find(|(q, _, at, _)| {
                q.eq_ignore_ascii_case(&key) && at.elapsed() < Duration::from_secs(300)
            })
            .cloned()
        {
            self.wanted_query = None;
            self.search_expanded = expanded;
            self.apply_search(songs);
            if self.search_mode == 0 {
                self.remember_results(&query);
            }
            return;
        }
        if self.search_mode == 5 || self.search_mode == 0 {
            let term = query.to_lowercase();
            let mut seen = HashSet::new();
            self.results = self
                .likes
                .iter()
                .chain(&self.list.history)
                .chain(self.playlists.iter().flat_map(|p| &p.items))
                .take(512)
                .filter(|i| {
                    matches!(i.entry, Entry::External(_))
                        && self.taste.music(i)
                        && (i.title.to_lowercase().contains(&term)
                            || i.subtitle.to_lowercase().contains(&term))
                        && seen.insert(&i.entry)
                })
                .take(8)
                .map(|i| Record {
                    item: i.clone(),
                    album: String::new(),
                })
                .collect();
        }
        self.search_status = if self.results.is_empty() {
            "Searching…"
        } else {
            "From your library · searching YouTube Music…"
        }
        .into();
        self.wanted_query = Some(query);
        self.launch_search(ui);
    }

    fn cancel_query(&mut self) {
        self.wanted_query = None;
        self.search_cancel
            .store(true, std::sync::atomic::Ordering::Release);
    }
    fn launch_search(&mut self, ui: &Studio) {
        if self.downloads.offline || self.search.is_some() {
            return;
        }
        let Some(query) = self.wanted_query.clone() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let fixture = self.fixture;
        let request = query.clone();
        if !fixture && !self.downloads.local_only() {
            crate::media::warm_visitor();
        }
        let expand = self.search_expand;
        self.search = Some((query, expand, rx));
        let weak = ui.as_weak();
        let visible = ui.window().is_visible();
        let mode = self.search_mode;
        let show = self.show_id.clone();
        self.search_cancel = Default::default();
        let cancel = self.search_cancel.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let report = if matches!(mode, 1..=3) {
                let album = match mode {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                };
                if fixture {
                    Ok((
                        album.map_or_else(catalog::artist_fixture, catalog::collection_fixture),
                        Vec::new(),
                    ))
                } else {
                    catalog::instant_collections(&request, album, &cancel)
                        .map(|rows| (rows, Vec::new()))
                }
            } else if fixture {
                catalog::fixture().map(|rows| (Vec::new(), rows))
            } else if mode == 7 || mode == 8 {
                podcasts::read(show.as_deref().unwrap_or(&request), mode == 7, &cancel)
            } else {
                let kind = match mode {
                    5 => catalog::SearchKind::All,
                    6 => catalog::SearchKind::Videos,
                    _ => catalog::SearchKind::Songs,
                };
                catalog::instant_search(&request, expand, kind, &cancel)
                    .map(|rows| (Vec::new(), rows))
            };
            let result = report
                .map_err(|e| format!("Search unavailable. {}", playback_message(&e.to_string())));
            eprintln!(
                "studio_search_ms={} expanded={expand}",
                started.elapsed().as_millis()
            );
            if tx.send(result).is_ok() && visible {
                let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_search_ready());
            }
        });
    }

    fn dismiss_search(&mut self, ui: &Studio) {
        self.suggest_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        self.suggest_due = None;
        self.search_suggestions.clear();
        ui.invoke_dismiss_search();
    }

    fn show_suggestions(&self, ui: &Studio, query: &str) {
        let lower = query.to_lowercase();
        let mut rows = Vec::<SharedString>::new();
        for term in self
            .recent_searches
            .iter()
            .filter(|s| s.to_lowercase().contains(&lower))
            .chain(self.search_suggestions.iter())
        {
            if rows.len() >= 6 {
                break;
            }
            if !rows.iter().any(|s| s.as_str().eq_ignore_ascii_case(term)) {
                rows.push(term.as_str().into());
            }
        }
        ui.set_suggestions(ModelRc::new(VecModel::from(rows)));
    }

    fn suggest(&mut self, ui: &Studio, query: String) {
        self.suggest_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        if self
            .wanted_query
            .as_ref()
            .is_some_and(|q| q != query.trim())
        {
            self.cancel_query();
        }
        self.search_suggestions.clear();
        self.show_suggestions(ui, &query);
        ui.set_suggestions_open(true);
        let query: String = query.trim().chars().take(160).collect();
        self.suggest_due =
            (ui.get_page() != 13 && query.chars().count() >= 2 && catalog::valid_query(&query))
                .then(|| (query, Instant::now() + Duration::from_millis(170)));
    }

    fn poll_suggestions(&mut self, ui: &Studio) {
        if let Some((query, result)) =
            self.suggest_job
                .as_ref()
                .and_then(|(query, rx)| match rx.try_recv() {
                    Ok(r) => Some((query.clone(), r)),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some((query.clone(), Err("Suggestion worker stopped".into())))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                })
        {
            self.suggest_job = None;
            if ui.get_page() != 13 && ui.get_suggestions_open() && ui.get_query().trim() == query {
                self.search_suggestions = result
                    .ok()
                    .and_then(|b| catalog::decode_suggestions(&b).ok())
                    .unwrap_or_default();
                self.show_suggestions(ui, &query);
            }
        }
        if self.suggest_job.is_none()
            && ui.get_suggestions_open()
            && ui.get_page() != 13
            && self.search.is_none()
            && self.remote_job.is_none()
            && !matches!(
                self.snapshot.as_ref().map(|s| &s.phase),
                Some(PlaybackPhase::Opening | PlaybackPhase::Seeking | PlaybackPhase::Recovering)
            )
            && self
                .suggest_due
                .as_ref()
                .is_some_and(|(_, due)| Instant::now() >= *due)
        {
            let Some((query, _)) = self.suggest_due.take() else {
                return;
            };
            let request = query.clone();
            let fixture = self.fixture;
            let (tx, rx) = mpsc::sync_channel(1);
            self.suggest_job = Some((query, rx));
            let weak = ui.as_weak();
            self.suggest_cancel = Default::default();
            let cancel = self.suggest_cancel.clone();
            std::thread::spawn(move || {
                let bytes = if fixture {
                    veloce::providers::external::collection_request("suggestions", &request, true)
                        .map_err(|e| e.to_string())
                } else {
                    Ok(
                        catalog::encode_suggestions(catalog::instant_suggestions(
                            &request, &cancel,
                        ))
                        .into_bytes(),
                    )
                };
                if tx.send(bytes).is_ok() && !fixture {
                    let _ = weak.upgrade_in_event_loop(|ui| ui.invoke_search_ready());
                }
            });
        }
    }

    fn request_remote(&mut self, mode: &str, value: &str) {
        if self.downloads.offline {
            self.detail_status = "Offline Mode is on".into();
            return;
        }
        self.remote_pending = Some((mode.to_owned(), value.to_owned()));
        self.launch_remote();
    }

    fn launch_remote(&mut self) {
        if self.remote_job.is_some() {
            return;
        }
        let Some((mode, value)) = self.remote_pending.clone() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let fixture = self.fixture;
        let request = (mode.clone(), value.clone());
        self.remote_job = Some((mode, value, rx));
        if let Some((_, _, _, bytes)) = self.remote_cache.iter().rev().find(|(m, v, at, _)| {
            m == &request.0 && v == &request.1 && at.elapsed() < Duration::from_secs(300)
        }) {
            let _ = tx.send(Ok(bytes.clone()));
            return;
        }
        std::thread::spawn(move || {
            let result =
                veloce::providers::external::collection_request(&request.0, &request.1, fixture)
                    .map_err(|e| format!("Collection unavailable: {e:?}"));
            let _ = tx.send(result);
        });
    }

    fn poll_remote(&mut self, ui: &Studio) -> bool {
        let result = self
            .remote_job
            .as_ref()
            .and_then(|(mode, value, rx)| match rx.try_recv() {
                Ok(r) => Some((mode.clone(), value.clone(), r)),
                Err(mpsc::TryRecvError::Disconnected) => Some((
                    mode.clone(),
                    value.clone(),
                    Err("Collection worker stopped".into()),
                )),
                Err(mpsc::TryRecvError::Empty) => None,
            });
        let Some((mode, value, result)) = result else {
            return false;
        };
        self.remote_job = None;
        if matches!(
            mode.as_str(),
            "albums" | "artists" | "playlists" | "song-album"
        ) && let Ok(bytes) = &result
            && bytes.len() <= 32 * 1024
            && catalog::decode_collections(bytes).is_ok()
        {
            self.remote_cache
                .retain(|(m, v, _, _)| m != &mode || v != &value);
            self.remote_cache.push_back((
                mode.clone(),
                value.clone(),
                Instant::now(),
                bytes.clone(),
            ));
            while self.remote_cache.len() > 8 {
                self.remote_cache.pop_front();
            }
        }
        let latest = self
            .remote_pending
            .as_ref()
            .is_some_and(|p| p.0 == mode && p.1 == value);
        if latest {
            self.remote_pending = None;
            if mode == "station" {
                if let Some(seed) = self.radio_seed.take()
                    && !self.downloads.offline
                {
                    let songs = result
                        .ok()
                        .and_then(|b| catalog::decode_collection_tracks(&b).ok())
                        .map(|r| r.songs)
                        .unwrap_or_default();
                    let mut items = vec![seed.clone()];
                    let mut artists = std::collections::HashMap::new();
                    for song in songs {
                        let item = Item {
                            entry: Entry::External(song.id),
                            title: song.title,
                            subtitle: song.artist,
                            artwork: song.artwork,
                            duration_ms: song.duration_ms,
                        };
                        if !self.taste.allows(&item) || items.iter().any(|i| same_pick(i, &item)) {
                            continue;
                        }
                        if let Entry::External(id) = &item.entry
                            && self.taste.stats.get(id).is_some_and(|v| v[2] > v[1])
                        {
                            continue;
                        }
                        let n = artists
                            .entry(ranking::primary(&item.subtitle).to_lowercase())
                            .or_insert(0);
                        if *n < 3 {
                            *n += 1;
                            items.push(item);
                        }
                    }
                    if items.len() > 1 {
                        self.open_group(
                            ui,
                            Group {
                                name: format!("{} radio", seed.title),
                                subtitle: format!("Related to {}", seed.subtitle),
                                items,
                                saved: None,
                                remote: None,
                            },
                        );
                    } else {
                        self.notice(ui, "Radio unavailable for this recording. Queue unchanged.");
                    }
                }
            } else if matches!(mode.as_str(), "discover" | "radio") {
                if ui.get_page() == 0
                    && !self.downloads.offline
                    && let Ok(bytes) = result
                    && let Ok(report) = catalog::decode_collection_tracks(&bytes)
                {
                    for (pos, song) in report.songs.into_iter().take(24).enumerate() {
                        if song.id == value {
                            continue;
                        }
                        if mode == "radio" {
                            let weight = if self
                                .taste
                                .sources
                                .get(&song.id)
                                .is_some_and(|(src, _)| src != &value)
                            {
                                24
                            } else {
                                16 - pos as u8 / 2
                            };
                            self.taste
                                .sources
                                .insert(song.id.clone(), (value.clone(), weight));
                        }
                        let item = Item {
                            entry: Entry::External(song.id),
                            title: song.title,
                            subtitle: song.artist,
                            artwork: song.artwork,
                            duration_ms: song.duration_ms,
                        };
                        self.taste.fresh.retain(|r| r.item.entry != item.entry);
                        self.taste.fresh.insert(
                            0,
                            Record {
                                item,
                                album: song.album.unwrap_or_default(),
                            },
                        );
                    }
                    self.taste.fresh.truncate(96);
                    let fresh = &self.taste.fresh;
                    self.taste.sources.retain(|key, _| {
                        fresh
                            .iter()
                            .any(|r| matches!(&r.item.entry,Entry::External(id) if id==key))
                    });
                }
            } else if mode == "song-album" {
                match result
                    .and_then(|b| catalog::decode_collections(&b).map_err(|e| e.to_string()))
                {
                    Ok(rows) => {
                        if let Some(r) = rows.first() {
                            self.open_group(ui, Self::remote_group(r));
                        } else {
                            self.notice(ui, "Album unavailable for this song");
                        }
                    }
                    Err(e) => self.notice(ui, &e),
                }
            } else if matches!(mode.as_str(), "albums" | "playlists" | "artists") {
                let page = match mode.as_str() {
                    "albums" => 9,
                    "artists" => 12,
                    _ => 10,
                };
                if ui.get_page() == page {
                    match result
                        .and_then(|b| catalog::decode_collections(&b).map_err(|e| e.to_string()))
                    {
                        Ok(rows) => {
                            self.remote_results = rows;
                            self.search_status =
                                format!("{} collections found", self.remote_results.len());
                        }
                        Err(e) => self.search_status = e,
                    }
                }
            } else if ui.get_page() == 7
                && self
                    .detail
                    .as_ref()
                    .and_then(|g| g.remote.as_ref())
                    .is_some_and(|r| r.id == value)
            {
                match result
                    .and_then(|b| catalog::decode_collection_tracks(&b).map_err(|e| e.to_string()))
                {
                    Ok(report) => {
                        let items: Vec<_> = report
                            .songs
                            .into_iter()
                            .map(|song| {
                                let item = Item {
                                    entry: Entry::External(song.id),
                                    title: song.title,
                                    subtitle: song.artist,
                                    artwork: song.artwork,
                                    duration_ms: song.duration_ms,
                                };
                                let record = Record {
                                    item: item.clone(),
                                    album: song.album.unwrap_or_default(),
                                };
                                self.known.retain(|r| r.item.entry != item.entry);
                                self.known.push_front(record);
                                item
                            })
                            .collect();
                        self.known.truncate(MAX_KNOWN);
                        self.detail_status = format!(
                            "{} available song{}{}",
                            items.len(),
                            if items.len() == 1 { "" } else { "s" },
                            if items.len() >= catalog::MAX_COLLECTION_TRACKS {
                                " · collection safety limit reached"
                            } else {
                                ""
                            }
                        );
                        let fallback = items.iter().find_map(|i| i.artwork.clone());
                        let mut updated = None;
                        if let Some(g) = &mut self.detail {
                            if let Some(r) = &mut g.remote
                                && r.artwork.is_none()
                                && fallback.is_some()
                            {
                                r.artwork = fallback;
                                updated = Some(r.clone());
                            }
                            g.items = items;
                        }
                        if let Some(r) = updated {
                            if let Some(saved) = self
                                .saved_collections
                                .iter_mut()
                                .find(|x| x.id == r.id && x.album == r.album)
                            {
                                saved.artwork = r.artwork.clone();
                                self.save(ui);
                            }
                            if let Some(row) = self
                                .remote_results
                                .iter_mut()
                                .find(|x| x.id == r.id && x.album == r.album)
                            {
                                row.artwork = r.artwork;
                            }
                        }
                    }
                    Err(e) => self.detail_status = e,
                }
            }
        }
        self.launch_remote();
        latest
    }

    fn apply_search(&mut self, tracks: Vec<Song>) {
        self.results.clear();
        for song in tracks.into_iter().take(catalog::MAX_SEARCH_RESULTS) {
            let Ok(id) = crate::youtube_input::video_id(&song.id) else {
                continue;
            };
            let item = Item {
                entry: Entry::External(id),
                title: song.title,
                subtitle: song.artist,
                artwork: song.artwork,
                duration_ms: song.duration_ms,
            };
            let record = Record {
                item,
                album: song.album.unwrap_or_default(),
            };
            self.known.retain(|r| r.item.entry != record.item.entry);
            self.known.push_front(record.clone());
            self.results.push(record);
        }
        self.known.truncate(MAX_KNOWN);
        self.search_status = if self.results.is_empty() {
            "No matches. Try a title or artist.".into()
        } else {
            format!("{} results found", self.results.len())
        };
    }

    fn save_selection(&mut self, ui: &Studio, title: &str, items: Vec<Item>) {
        if self.playlists.len() >= MAX_PLAYLISTS
            || items.is_empty()
            || items.len() > MAX_PLAYLIST_TRACKS
        {
            self.notice(ui, "Check the playlist size or library limit");
            return;
        }
        if items.iter().any(|i| !matches!(i.entry, Entry::External(_))) {
            self.notice(
                ui,
                "Only catalogue songs can be saved. No playlist created.",
            );
            return;
        }
        let stem = title.chars().take(40).collect::<String>();
        let mut name = stem.clone();
        let mut number = 2;
        while self
            .playlists
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&name))
        {
            name = format!("{stem} ({number})");
            number += 1;
        }
        self.playlists.push(SavedList {
            name: name.clone(),
            description: String::new(),
            cover: None,
            items,
        });
        if self.save_library().is_err() {
            self.playlists.pop();
            self.notice(ui, "Could not save this playlist");
            return;
        }
        self.cloud.changed();
        self.notice(ui, &format!("Saved playlist · {name}"));
    }

    fn context_rows(&mut self, ui: &Studio, id: i32, kind: i32) -> Vec<ChoiceRow> {
        let mut rows = Vec::new();
        let mut add = |action, label: &str| {
            rows.push(ChoiceRow {
                action,
                label: label.into(),
            })
        };
        self.menu_group = None;
        if kind >= 3 {
            let groups = if kind == 3 {
                &self.shelf_groups
            } else {
                &self.groups
            };
            if let Some(group) = groups.get(id as usize) {
                add(20, "Open collection");
                if group.remote.is_none() && !group.items.is_empty() {
                    add(21, "Play");
                    add(22, "Shuffle");
                    if !self.downloads.offline {
                        add(24, "Add to queue");
                        if !self.library_blocked
                            && group
                                .items
                                .iter()
                                .any(|i| self.downloads.eligible(&i.entry))
                        {
                            add(26, "Download songs");
                        }
                        if !self.taste.fresh.is_empty() {
                            add(25, "Smart Shuffle");
                        }
                    }
                    add(
                        23,
                        if group.saved.is_some() {
                            "Duplicate playlist"
                        } else {
                            "Save as playlist"
                        },
                    );
                }
                self.menu_group = Some(group.clone());
            }
        } else if let Some(item) = self.item(id) {
            let page = ui.get_page();
            let queued = kind == 1;
            let playlist = kind == 0 && page == 7 && ui.get_playlist_detail();
            add(0, "Play now");
            if self
                .list
                .current
                .as_ref()
                .is_none_or(|i| i.entry != item.entry)
            {
                if !self.downloads.offline {
                    add(1, "Play next");
                }
                if !self.list.contains(&item.entry) {
                    add(2, "Add to queue");
                }
            }
            if !self.library_blocked && self.downloads.eligible(&item.entry) {
                add(14, "Download");
            }
            add(3, "Add to playlist");
            add(
                4,
                if self.likes.iter().any(|i| i.entry == item.entry) {
                    "Unlike"
                } else {
                    "Like song"
                },
            );
            if !item.subtitle.is_empty() {
                add(12, "Search artist");
            }
            if let Entry::External(key) = &item.entry {
                if !self.downloads.offline {
                    add(10, "Open album");
                    add(13, "Smart Radio");
                }
                add(
                    11,
                    if self.taste.hidden.contains(key) {
                        "Restore recommendations"
                    } else {
                        "Not interested"
                    },
                );
            }
            let source = &self.list.upcoming;
            let local = kind == 0
                && (playlist || page == 4)
                && self.sort_mode == 0
                && self.library_filter.is_empty();
            if queued || local {
                let (pos, n) = if queued {
                    (
                        source.iter().position(|i| i.entry == item.entry),
                        source.len(),
                    )
                } else {
                    let items = self.library_items(page);
                    (
                        items.iter().position(|i| i.entry == item.entry),
                        items.len(),
                    )
                };
                if let Some(pos) = pos {
                    if pos > 0 {
                        add(5, "Move up");
                        if pos > 1 {
                            add(8, "Move to start");
                        }
                    }
                    if pos + 1 < n {
                        add(6, "Move down");
                        if pos + 2 < n {
                            add(9, "Move to end");
                        }
                    }
                }
            }
            if queued {
                add(7, "Remove from queue");
            } else if playlist {
                add(7, "Remove from playlist");
            }
        }
        rows
    }

    fn register(&mut self, item: &Item) -> i32 {
        if let Some(i) = self.registry.iter().position(|r| r.entry == item.entry) {
            return i as i32;
        }
        self.registry.push(item.clone());
        self.registry.len() as i32 - 1
    }

    fn row(&mut self, item: &Item, edge: u32) -> Track {
        let id = self.register(item);
        let cover = if self.fixture {
            None
        } else {
            self.artwork.get(cover_key(item), edge)
        };
        let album = self
            .known
            .iter()
            .chain(&self.taste.fresh)
            .find(|r| r.item.entry == item.entry)
            .map_or("", |r| r.album.as_str());
        Track {
            id,
            title: item.title.as_str().into(),
            artist: item.subtitle.as_str().into(),
            album: album.into(),
            duration: item.duration_ms.map_or_else(|| "—".into(), clock),
            seconds: (item.duration_ms.unwrap_or(0) / 1000).min(i32::MAX as u64) as i32,
            art: -1,
            queued: self.list.upcoming.iter().any(|i| i.entry == item.entry),
            liked: self.likes.iter().any(|i| i.entry == item.entry),
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
        }
    }

    fn rows(&mut self, items: Vec<Item>, edge: u32) -> Vec<Track> {
        items.iter().map(|i| self.row(i, edge)).collect()
    }

    fn remote_group(r: &CollectionRef) -> Group {
        Group {
            name: r.title.clone(),
            subtitle: r.artist.clone(),
            items: Vec::new(),
            saved: None,
            remote: Some(r.clone()),
        }
    }

    fn toggle_item_like(&mut self, ui: &Studio, item: Item) {
        if self.likes.iter().any(|i| i.entry == item.entry) {
            self.likes.retain(|i| i.entry != item.entry);
        } else if !matches!(&item.entry, Entry::External(_)) {
            self.notice(ui, "Only catalog songs can be saved permanently");
            return;
        } else if self.likes.len() >= MAX_LIKES {
            self.notice(ui, "Liked-song limit reached");
            return;
        } else {
            self.history_log.action(&item, "like");
            self.likes.insert(0, item);
        }
        if ui.get_page() == 4 {
            self.library_page = self.library_page.min(self.page_count(4) - 1);
        }
        self.save(ui);
    }

    fn add_to_playlist(&mut self, ui: &Studio, index: usize, item: Item) {
        if !matches!(&item.entry, Entry::External(_)) {
            self.notice(ui, "Only catalog songs can be saved permanently");
            return;
        }
        let Some(p) = self.playlists.get_mut(index) else {
            return;
        };
        if p.items.len() >= MAX_PLAYLIST_TRACKS || p.items.iter().any(|i| i.entry == item.entry) {
            self.notice(ui, "Already saved or playlist full");
            return;
        }
        self.history_log.action(&item, "playlist_add");
        p.items.push(item);
        if let Some(g) = &mut self.detail
            && g.saved == Some(index)
        {
            g.items = p.items.clone();
        }
        self.save(ui);
    }

    fn library_items(&self, page: i32) -> &[Item] {
        match page {
            4 => &self.likes,
            7 => self.detail.as_ref().map_or(&[], |g| g.items.as_slice()),
            _ => &[],
        }
    }

    fn matches_filter(&self, item: &Item) -> bool {
        self.library_filter.is_empty()
            || item.title.to_lowercase().contains(&self.library_filter)
            || item.subtitle.to_lowercase().contains(&self.library_filter)
    }

    fn library_view_refs(&self, page: i32) -> Vec<&Item> {
        let mut items: Vec<_> = self
            .library_items(page)
            .iter()
            .filter(|i| self.matches_filter(i))
            .collect();
        match self.sort_mode {
            1 => items.sort_by_cached_key(|i| i.title.to_lowercase()),
            2 => items.sort_by_cached_key(|i| (i.subtitle.to_lowercase(), i.title.to_lowercase())),
            3 => items.sort_by_key(|i| i.duration_ms.unwrap_or(u64::MAX)),
            4 => items.sort_by_cached_key(|i| std::cmp::Reverse(i.title.to_lowercase())),
            5 => items.reverse(),
            _ => {}
        }
        items
    }

    fn library_view(&self, page: i32) -> Vec<Item> {
        self.library_view_refs(page).into_iter().cloned().collect()
    }

    fn reset_view(&mut self, ui: &Studio) {
        self.marks = Marks::default();
        self.library_page = 0;
        self.library_filter.clear();
        self.sort_mode = 0;
        ui.set_library_filter("".into());
        ui.set_sort_mode(0);
    }

    fn filtered_count(&self, page: i32) -> usize {
        let items = self.library_items(page);
        if self.library_filter.is_empty() {
            items.len()
        } else {
            items.iter().filter(|i| self.matches_filter(i)).count()
        }
    }

    fn page_count(&self, page: i32) -> usize {
        match page {
            13 => self.local_hits.len().div_ceil(LIBRARY_PAGE),
            1 => self.results.len().div_ceil(LIBRARY_PAGE),
            2 | 8 => self.list.upcoming.len().div_ceil(LIBRARY_PAGE),
            4 | 7 => self.filtered_count(page).div_ceil(LIBRARY_PAGE),
            5 => self
                .saved_collections
                .iter()
                .filter(|r| r.album)
                .count()
                .div_ceil(COLLECTION_PAGE),
            6 => (self.playlists.len()
                + self.saved_collections.iter().filter(|r| !r.album).count())
            .div_ceil(COLLECTION_PAGE),
            _ => 1,
        }
        .max(1)
    }

    fn group_cover(&self, g: &Group) -> Option<String> {
        g.saved
            .and_then(|i| self.playlists.get(i))
            .and_then(|p| p.cover.as_ref())
            .map(|id| format!("mix:{id}"))
            .or_else(|| g.remote.as_ref().and_then(|r| r.artwork.clone()))
            .or_else(|| g.items.iter().take(6).find_map(cover_key))
    }

    fn import_cover(&mut self, ui: &Studio, path: String) {
        let Some(index) = self.detail.as_ref().and_then(|g| g.saved) else {
            return;
        };
        if self.cover_job.is_some() {
            self.notice(ui, "Cover import already running");
            return;
        }
        let Some(dir) = self
            .library_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.join("covers"))
        else {
            self.notice(ui, "Library storage unavailable");
            return;
        };
        let name = self.playlists[index].name.clone();
        let path = PathBuf::from(path.trim().trim_matches('"'));
        let (tx, rx) = mpsc::sync_channel(1);
        self.cover_job = Some((name, rx));
        std::thread::spawn(move || {
            let _ = tx.send(live_art::import_cover(&path, &dir));
        });
        ui.set_cover_dialog(false);
        self.notice(ui, "Importing playlist artwork…");
    }

    fn remove_cover_file(&self, key: Option<String>) {
        if let Some(key) = key.filter(|key| live_art::valid_cover_key(key))
            && !self
                .playlists
                .iter()
                .any(|p| p.cover.as_ref() == Some(&key))
            && let Some(dir) = self.library_path.as_ref().and_then(|p| p.parent())
        {
            let _ = std::fs::remove_file(dir.join("covers").join(format!("{key}.jpg")));
        }
    }

    fn poll_cover(&mut self, ui: &Studio) -> bool {
        let result = self
            .cover_job
            .as_ref()
            .and_then(|(name, rx)| match rx.try_recv() {
                Ok(r) => Some((name.clone(), r)),
                Err(mpsc::TryRecvError::Disconnected) => Some((name.clone(), None)),
                Err(mpsc::TryRecvError::Empty) => None,
            });
        let Some((name, result)) = result else {
            return false;
        };
        self.cover_job = None;
        if let Some(key) = result {
            if let Some(p) = self.playlists.iter_mut().find(|p| p.name == name) {
                let old = p.cover.replace(key);
                self.save(ui);
                self.remove_cover_file(old);
                self.notice(ui, "Artwork updated");
                return true;
            }
            self.remove_cover_file(Some(key));
        }
        self.notice(ui, "Choose a valid JPEG image, up to 4 MB");
        false
    }

    fn group_image(&mut self, g: &Group, edge: u32) -> Option<slint::Image> {
        let key = self.group_cover(g);
        self.artwork.get(key.clone(), edge).or_else(|| {
            let fallback = g.items.first().and_then(cover_key);
            if fallback != key {
                self.artwork.get(fallback, edge)
            } else {
                None
            }
        })
    }

    fn group_row(&mut self, id: i32, g: &Group) -> Collection {
        let cover = if self.fixture {
            None
        } else {
            self.group_image(g, self.grid_pixels)
        };
        Collection {
            id,
            badge: g.badge().into(),
            title: g.name.as_str().into(),
            subtitle: g.subtitle.as_str().into(),
            art: -1,
            has_cover: cover.is_some(),
            cover: cover.unwrap_or_default(),
        }
    }

    fn open_group(&mut self, ui: &Studio, g: Group) {
        if self.search_mode == 7
            && ui.get_page() == 10
            && let Some(show) = &g.remote
            && show.id.starts_with("MPSP")
        {
            self.show_id = Some(show.id.clone());
            self.search_mode = 8;
            self.search(ui, ui.get_query().to_string());
            return;
        }
        let g = g.saved.and_then(|i| self.local_group(i)).unwrap_or(g);
        self.remember_page(ui);
        self.remote_pending = None;
        self.dismiss_search(ui);
        if let Some(remote) = &g.remote {
            self.detail_status = "Loading collection...".into();
            self.request_remote(
                if remote.is_artist() {
                    "artist-tracks"
                } else if remote.album {
                    "album-tracks"
                } else {
                    "playlist-tracks"
                },
                &remote.id,
            );
        }
        ui.set_detail_name(g.name.as_str().into());
        self.detail = Some(g);
        self.reset_view(ui);
        ui.set_page(7);
        ui.invoke_scroll_to_top();
    }

    fn view_context(&self, ui: &Studio) -> ViewContext {
        ViewContext {
            scroll: ui.get_scroll_offset(),
            query: ui.get_query(),
            category: self.search_mode,
            show: self.show_id.clone(),
        }
    }
    fn remember_page(&mut self, ui: &Studio) {
        let detail = self.detail.as_ref().map(Group::summary);
        self.back_pages.push((
            ui.get_page(),
            detail,
            self.library_page,
            self.sort_mode,
            self.library_filter.clone(),
            self.view_context(ui),
        ));
        if self.back_pages.len() > 24 {
            self.back_pages.remove(0);
        }
        self.forward_pages.clear();
    }

    fn restore_page(&mut self, ui: &Studio, forward: bool) {
        self.dismiss_search(ui);
        let old_detail = self.detail.as_ref().map(Group::summary);
        let current = (
            ui.get_page(),
            old_detail,
            self.library_page,
            self.sort_mode,
            self.library_filter.clone(),
            self.view_context(ui),
        );
        let target = if forward {
            self.forward_pages.pop()
        } else {
            self.back_pages.pop()
        };
        if let Some((mut page, mut detail, offset, sort, filter, context)) = target {
            if let Some(g) = &detail
                && g.saved.is_some()
            {
                // Resolve by the unique name, never by a stale index after delete/reorder.
                detail = self
                    .playlists
                    .iter()
                    .position(|p| p.name == g.name)
                    .and_then(|i| self.local_group(i));
                if detail.is_none() {
                    page = 6;
                }
            }
            if forward {
                self.back_pages.push(current);
            } else {
                self.forward_pages.push(current);
            }
            self.detail = detail;
            self.reset_view(ui);
            self.sort_mode = sort;
            self.library_filter = filter;
            ui.set_sort_mode(sort);
            ui.set_library_filter(self.library_filter.as_str().into());
            self.library_page = offset.min(self.page_count(page).saturating_sub(1));
            self.remote_pending = None;
            if let Some(g) = &self.detail {
                ui.set_detail_name(g.name.as_str().into());
                if let Some(r) = g.remote.clone() {
                    self.detail_status = format!(
                        "{} available song{}",
                        g.items.len(),
                        if g.items.len() == 1 { "" } else { "s" }
                    );
                    if g.items.is_empty() {
                        self.request_remote(
                            if r.is_artist() {
                                "artist-tracks"
                            } else if r.album {
                                "album-tracks"
                            } else {
                                "playlist-tracks"
                            },
                            &r.id,
                        );
                    }
                }
            }
            let refresh = matches!(page, 1 | 9 | 10 | 12 | 13)
                && (ui.get_query() != context.query
                    || self.search_mode != context.category
                    || self.show_id != context.show);
            self.cancel_query();
            ui.set_query(context.query.clone());
            self.search_mode = context.category;
            self.show_id = context.show;
            ui.set_page(page);
            if refresh {
                self.search(ui, context.query.to_string());
            }
            self.render(ui);
            ui.invoke_restore_scroll(context.scroll);
        }
    }

    fn local_group(&self, index: usize) -> Option<Group> {
        let p = self.playlists.get(index)?;
        Some(Group {
            name: p.name.clone(),
            subtitle: format!("{} tracks", p.items.len()),
            items: p.items.clone(),
            saved: Some(index),
            remote: None,
        })
    }

    fn play_items(&mut self, ui: &Studio, mut items: Vec<Item>, shuffle: bool) {
        for item in &mut items {
            self.downloads.local(item)
        }
        if self.downloads.local_only() {
            items.retain(|i| crate::media::available_offline(&i.entry));
            if items.is_empty() {
                self.notice(ui, "No offline tracks available");
                return;
            }
        }
        if items.is_empty() {
            return;
        }
        self.autoplay_seen.clear();
        if self.edit(true, |list| list.play_all(items, shuffle)) {
            if let Some(item) = &self.list.current {
                self.autoplay_seen.insert(item.entry.clone());
            }
            if let Some(playback) = &self.playback {
                playback.command(PlaybackCommand::Resume);
            }
            self.start();
            self.save(ui);
        }
    }

    fn play_context(&mut self, ui: &Studio, mut items: Vec<Item>, mut index: usize, shuffle: bool) {
        for item in &mut items {
            self.downloads.local(item)
        }
        if self.downloads.local_only() && index < items.len() {
            if !crate::media::available_offline(&items[index].entry) {
                self.notice(ui, "This recording is not available offline");
                return;
            }
            index = items[..index]
                .iter()
                .filter(|i| crate::media::available_offline(&i.entry))
                .count();
            items.retain(|i| crate::media::available_offline(&i.entry));
        }
        if index >= items.len() {
            return;
        }
        self.autoplay_seen.clear();
        let same = self
            .list
            .current
            .as_ref()
            .is_some_and(|c| c.entry == items[index].entry);
        if self.edit(true, |list| list.play_context(items, index, shuffle)) {
            if let Some(item) = &self.list.current {
                self.autoplay_seen.insert(item.entry.clone());
            }
            if same && let Some(playback) = &self.playback {
                playback.command(PlaybackCommand::Resume);
            }
            self.start();
            self.save(ui);
        }
    }

    fn select_visible(&mut self, ui: &Studio, item: Item) {
        if self.downloads.local_only() {
            let mut local = item.clone();
            self.downloads.local(&mut local);
            if !crate::media::available_offline(&local.entry) {
                self.notice(ui, "This recording is not available offline");
                return;
            }
        }
        if !self.taste.music(&item) {
            self.play_item(item);
            self.save(ui);
            return;
        }
        let items = self.library_view(ui.get_page());
        if let Some(index) = items.iter().position(|i| i.entry == item.entry) {
            let shuffle = self.list.shuffle;
            self.play_context(ui, items, index, shuffle);
        } else {
            self.autoplay_seen.clear();
            self.play_item(item);
            self.save(ui);
        }
    }

    fn move_saved(items: &mut Vec<Item>, entry: &Entry, delta: i32) -> bool {
        let Some(from) = items.iter().position(|i| &i.entry == entry) else {
            return false;
        };
        let to = (from as i64 + i64::from(delta)).clamp(0, items.len() as i64 - 1) as usize;
        if from == to {
            return false;
        }
        let item = items.remove(from);
        items.insert(to, item);
        true
    }

    fn reorder_visible(&mut self, ui: &Studio, id: i32, delta: i32) {
        let Some(item) = self.item(id) else { return };
        if matches!(ui.get_page(), 4 | 7)
            && (self.sort_mode != 0 || !self.library_filter.is_empty())
        {
            self.notice(
                ui,
                "Choose Manual order and clear the filter to move tracks",
            );
            return;
        }
        match ui.get_page() {
            2 | 8 => {
                self.queue_edit(|list| list.move_upcoming(&item.entry, delta));
            }
            4 => {
                if Self::move_saved(&mut self.likes, &item.entry, delta) {
                    self.save(ui);
                }
            }
            7 => {
                if delta != 0
                    && self.detail.as_ref().is_some_and(|g| {
                        g.remote.as_ref().is_some_and(|r| !r.is_artist()) && !g.items.is_empty()
                    })
                {
                    if !self.copy_remote(ui) {
                        return;
                    }
                    self.notice(ui, "Created editable local mix");
                }
                if let Some(index) = self.detail.as_ref().and_then(|g| g.saved)
                    && Self::move_saved(&mut self.playlists[index].items, &item.entry, delta)
                {
                    if let Some(g) = &mut self.detail {
                        g.items = self.playlists[index].items.clone();
                    }
                    self.save(ui);
                }
            }
            _ => {}
        }
    }

    fn copy_remote(&mut self, ui: &Studio) -> bool {
        let Some(g) = self
            .detail
            .clone()
            .filter(|g| g.remote.is_some() && !g.items.is_empty())
        else {
            self.notice(ui, "Load the collection before making a copy");
            return false;
        };
        if self.playlists.len() >= MAX_PLAYLISTS {
            self.notice(ui, "Playlist storage limit reached");
            return false;
        }
        let stem: String = g.name.chars().take(46).collect();
        let mut name = format!("{stem} · copy");
        let mut n = 2;
        while self.playlists.iter().any(|p| p.name == name) {
            name = format!("{stem} · copy {n}");
            n += 1;
        }
        self.playlists.push(SavedList {
            name,
            description: format!("Local copy of {}", g.name)
                .chars()
                .take(256)
                .collect(),
            cover: None,
            items: g.items,
        });
        let page = self.library_page;
        if let Some(local) = self.local_group(self.playlists.len() - 1) {
            self.open_group(ui, local);
        }
        self.library_page = page;
        self.save(ui);
        true
    }

    // Opt-in/end-of-queue fallback uses actual known library tracks only, never
    // fabricates recommendations and never repeats an item during this run.
    fn continue_from_library(&mut self) {
        if self.autoplay_seen.len() < MAX_LIKES
            && let Some(item) = discovery::next(self)
        {
            self.autoplay_seen.insert(item.entry.clone());
            self.play_item(item);
        }
    }

    fn render(&mut self, ui: &Studio) {
        ui.set_search_mode(self.search_mode);
        if ui.get_reordering() || ui.get_home_pressed() {
            self.deferred_render = true;
            return;
        }
        self.deferred_render = false;
        self.artwork.begin();
        let dpi = ui.window().scale_factor();
        self.row_pixels = live_art::pixels(ui.get_row_edge(), dpi);
        self.grid_pixels = live_art::pixels(ui.get_grid_edge(), dpi).min(320);
        let menu_item = if ui.get_song_menu() {
            self.item(ui.get_menu_track().id)
        } else {
            None
        };
        self.registry.clear();
        let page = ui.get_page();
        self.library_page = self.library_page.min(self.page_count(page) - 1);
        let current_item = self.list.current.clone();
        ui.set_can_download_current(
            !self.library_blocked
                && current_item
                    .as_ref()
                    .is_some_and(|item| self.downloads.eligible(&item.entry)),
        );
        let current = current_item.as_ref().map_or_else(
            || Track {
                id: -1,
                art: -1,
                title: "Nothing playing".into(),
                artist: "Choose a song".into(),
                duration: "0:00".into(),
                ..Default::default()
            },
            |item| self.row(item, live_art::pixels(ui.get_cover_size(), dpi)),
        );
        if page == 0
            && self.taste.album_due.is_none()
            && !self.fixture
            && self.taste.fresh.is_empty()
            && (!self.likes.is_empty()
                || !self.playlists.is_empty()
                || !self.taste.stats.is_empty()
                || !self.saved_collections.is_empty())
        {
            self.taste.album_due = Some(Instant::now() + Duration::from_millis(1200));
        }
        ui.set_history_enabled(!self.history_log.disabled);
        ui.set_discord_ready(presence::ready());
        ui.set_share_discord(self.presence.enabled);
        ui.set_sync_history(self.cloud.history);
        if ui.get_backup_open() {
            self.refresh_backup(ui);
        }
        ui.set_update_mode(i32::from(self.updates.mode));
        ui.set_preview_channel(self.updates.preview);
        ui.set_can_hide(matches!(
            current_item.as_ref().map(|i| &i.entry),
            Some(Entry::External(_))
        ));
        ui.set_hidden_track(current_item.as_ref().is_some_and(|i| !self.taste.allows(i)));
        ui.set_current(current);
        let recent = current_item
            .clone()
            .or_else(|| self.list.history.front().cloned())
            .or_else(|| self.results.first().map(|r| r.item.clone()));
        let hero = recent.as_ref().map_or_else(
            || Track {
                id: -1,
                art: -1,
                title: "Find your music".into(),
                artist: "Search by song, artist or album".into(),
                ..Default::default()
            },
            |item| self.row(item, 160),
        );
        ui.set_hero(hero);
        let next = self.list.upcoming.front().cloned().map_or_else(
            || Track {
                id: -1,
                art: -1,
                ..Default::default()
            },
            |item| self.row(&item, 96),
        );
        ui.set_next_song(next);
        ui.set_can_undo_queue(self.cleared.is_some());
        ui.set_queue_count(self.list.upcoming.len() as i32);
        ui.set_autoplay(self.autoplay);
        ui.set_skip_failed(self.skip_failed);
        ui.set_like_count(self.likes.len() as i32);
        ui.set_can_back(!self.back_pages.is_empty());
        ui.set_can_forward(!self.forward_pages.is_empty());
        let drawer: Vec<_> = if ui.get_history_tab() {
            self.list.history.iter().cloned().collect()
        } else {
            self.list
                .upcoming
                .iter()
                .take(DRAWER_PAGE)
                .cloned()
                .collect()
        };
        // Allocate artwork for the main view before the optional queue.
        let recommendations = if page == 0 {
            mixes::shelf(self)
        } else {
            Vec::new()
        };
        let mut picks = Vec::<Item>::new();
        if page == 0 {
            for i in self.list.history.iter().chain(self.likes.iter()).take(128) {
                if picks.len() == 6 {
                    break;
                }
                if self.taste.allows(i)
                    && !picks.iter().any(|x| same_pick(x, i))
                    && !current_item.as_ref().is_some_and(|c| same_pick(c, i))
                {
                    picks.push(i.clone());
                }
            }
        }
        // A new listener can play the embedded catalogue directly. Reuse
        // the existing group and registry without adding a discovery request.
        let starter = if picks.is_empty() && !self.downloads.offline && recommendations.len() == 1 {
            self.rows(
                recommendations[0].items.iter().take(4).cloned().collect(),
                96,
            )
        } else {
            Vec::new()
        };
        sync_rows(ui.get_starter(), starter, |v| ui.set_starter(v));
        sync_rows(
            ui.get_picks(),
            self.rows(picks, live_art::pixels(ui.get_recent_edge(), dpi).min(320)),
            |v| ui.set_picks(v),
        );
        // Reuse the discovery pool. Album details are resolved only on selection.
        let mut albums = Vec::new();
        let mut artists = Vec::new();
        if page == 0 && !self.downloads.offline {
            let mut titles = std::collections::HashSet::new();
            let mut names = std::collections::HashSet::new();
            for record in self.taste.fresh.iter().chain(&self.known).take(96) {
                let item = &record.item;
                if !self.taste.music(item) || !matches!(item.entry, Entry::External(_)) {
                    continue;
                }
                if albums.len() < 4
                    && !record.album.is_empty()
                    && titles.insert((&record.album, &item.subtitle))
                {
                    albums.push(item.clone());
                }
                if artists.len() < 6 && !item.subtitle.is_empty() && names.insert(&item.subtitle) {
                    artists.push(item.clone());
                }
                if albums.len() == 4 && artists.len() == 6 {
                    break;
                }
            }
        }
        sync_rows(ui.get_album_picks(), self.rows(albums, 96), |v| {
            ui.set_album_picks(v)
        });
        sync_rows(ui.get_artist_picks(), self.rows(artists, 128), |v| {
            ui.set_artist_picks(v)
        });
        let items = match page {
            13 => self
                .local_hits
                .iter()
                .skip(self.library_page * LIBRARY_PAGE)
                .take(LIBRARY_PAGE)
                .cloned()
                .collect(),
            1 => self
                .results
                .iter()
                .skip(self.library_page * LIBRARY_PAGE)
                .take(LIBRARY_PAGE)
                .map(|r| r.item.clone())
                .collect(),
            2 | 8 => self
                .list
                .upcoming
                .iter()
                .skip(self.library_page * LIBRARY_PAGE)
                .take(LIBRARY_PAGE)
                .cloned()
                .collect(),
            3 => self.list.history.iter().cloned().collect(),
            4 | 7 if self.sort_mode == 0 && self.library_filter.is_empty() => self
                .library_items(page)
                .iter()
                .skip(self.library_page * LIBRARY_PAGE)
                .take(LIBRARY_PAGE)
                .cloned()
                .collect(),
            4 | 7 => self
                .library_view_refs(page)
                .into_iter()
                .skip(self.library_page * LIBRARY_PAGE)
                .take(LIBRARY_PAGE)
                .cloned()
                .collect(),
            0 | 5 | 6 | 9 | 10 | 11 | 12 | 14 => Vec::new(),
            _ => self.list.history.iter().cloned().collect(),
        };
        let keys: Vec<_> = items.iter().map(|i| i.entry.clone()).collect();
        if keys != self.marks.rows {
            self.marks = Marks {
                rows: keys,
                ..Default::default()
            };
        }
        sync_rows(
            ui.get_marks(),
            (0..items.len())
                .map(|i| self.marks.chosen.contains(&i))
                .collect::<Vec<_>>(),
            |v| ui.set_marks(v),
        );
        ui.set_mark_count(self.marks.chosen.len() as i32);
        sync_rows(ui.get_songs(), self.rows(items, self.row_pixels), |v| {
            ui.set_songs(v)
        });
        let top = if page == 1 {
            self.results.first().map(|r| r.item.clone())
        } else {
            None
        };
        ui.set_top_result(top.as_ref().map_or_else(
            || Track {
                id: -1,
                ..Default::default()
            },
            |i| self.row(i, 96),
        ));
        self.groups = match page {
            5 => self
                .saved_collections
                .iter()
                .filter(|r| r.album)
                .skip(self.library_page * COLLECTION_PAGE)
                .take(COLLECTION_PAGE)
                .map(Self::remote_group)
                .collect(),
            6 => self
                .playlists
                .iter()
                .enumerate()
                .map(|(i, p)| Group {
                    name: p.name.clone(),
                    subtitle: format!("{} songs", p.items.len()),
                    items: p.items.first().cloned().into_iter().collect(),
                    saved: Some(i),
                    remote: None,
                })
                .chain(
                    self.saved_collections
                        .iter()
                        .filter(|r| !r.album)
                        .map(Self::remote_group),
                )
                .skip(self.library_page * COLLECTION_PAGE)
                .take(COLLECTION_PAGE)
                .collect(),
            9 | 10 | 12 => self
                .remote_results
                .iter()
                .filter(|r| {
                    if page == 12 {
                        r.is_artist()
                    } else {
                        !r.is_artist() && r.album == (page == 9)
                    }
                })
                .map(Self::remote_group)
                .collect(),
            _ => Vec::new(),
        };
        let groups = self.groups.clone();
        let collections: Vec<_> = groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let cover = if self.fixture {
                    None
                } else {
                    self.group_image(g, 160)
                };
                Collection {
                    id: i as i32,
                    badge: g.badge().into(),
                    title: g.name.as_str().into(),
                    subtitle: g.subtitle.as_str().into(),
                    art: -1,
                    has_cover: cover.is_some(),
                    cover: cover.unwrap_or_default(),
                }
            })
            .collect();
        sync_rows(ui.get_collections(), collections, |v| ui.set_collections(v));
        // Sidebar links display names and a fixed glyph, never cover art.
        let shortcut_rows: Vec<_> = self
            .playlists
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, list)| Collection {
                id: i as i32,
                title: list.name.as_str().into(),
                ..Default::default()
            })
            .collect();
        sync_rows(ui.get_shortcuts(), shortcut_rows, |v| ui.set_shortcuts(v));
        self.shelf_groups = recommendations;
        let shelf = self.shelf_groups.clone();
        let shelf_rows: Vec<_> = shelf
            .iter()
            .enumerate()
            .map(|(i, g)| self.group_row(i as i32, g))
            .collect();
        sync_rows(ui.get_shelf(), shelf_rows, |v| ui.set_shelf(v));
        sync_rows(
            ui.get_drawer_songs(),
            self.rows(drawer, self.row_pixels),
            |v| ui.set_drawer_songs(v),
        );
        let detail = self.detail.as_ref();
        let detail_art = if let Some(g) = detail.filter(|_| page == 7) {
            let cover = if self.fixture {
                None
            } else {
                let key = self.group_cover(g);
                let fallback = g.items.first().and_then(cover_key);
                self.artwork.get(key.clone(), 160).or_else(|| {
                    if fallback != key {
                        self.artwork.get(fallback, 160)
                    } else {
                        None
                    }
                })
            };
            Track {
                id: -1,
                art: -1,
                has_cover: cover.is_some(),
                cover: cover.unwrap_or_default(),
                ..Default::default()
            }
        } else {
            Track {
                id: -1,
                art: -1,
                ..Default::default()
            }
        };
        if matches!(page, 7 | 11) && ui.get_dynamic_art() {
            let art = if page == 7 {
                detail_art.cover.clone()
            } else {
                ui.get_current().cover
            };
            ui.set_artwork_tone(appearance::tone(&art));
        } else if page == 4 {
            ui.set_artwork_tone(slint::Color::default());
        }
        ui.set_detail_art(detail_art);
        ui.set_detail_description(
            detail
                .as_ref()
                .and_then(|g| g.saved)
                .and_then(|i| self.playlists.get(i))
                .map_or("", |p| p.description.as_str())
                .into(),
        );
        let detail_items = if page == 4 {
            self.likes.as_slice()
        } else {
            detail.as_ref().map_or(&[][..], |g| g.items.as_slice())
        };
        ui.set_detail_count(detail_items.len() as i32);
        ui.set_detail_minutes(
            (detail_items
                .iter()
                .filter_map(|i| i.duration_ms)
                .sum::<u64>()
                / 60000)
                .min(i32::MAX as u64) as i32,
        );
        ui.set_detail_kind(
            if detail.is_some_and(|g| g.remote.is_none()) {
                "PERSONAL MIX"
            } else if detail
                .as_ref()
                .and_then(|g| g.remote.as_ref())
                .is_some_and(|r| r.is_artist())
            {
                "ARTIST / TOP TRACKS"
            } else if detail
                .as_ref()
                .and_then(|g| g.remote.as_ref())
                .is_some_and(|r| r.album)
            {
                "RELEASE / LINER NOTES"
            } else {
                "PUBLIC PLAYLIST"
            }
            .into(),
        );
        let (heading, desc, title) = match page {
            14 => (
                "Software updates",
                concat!("Installed   ·   Sondle ", env!("CARGO_PKG_VERSION")),
                "",
            ),
            13 => ("Library search", self.local_status.as_str(), "Songs"),
            1 if self.search_mode == 8 => ("Episodes", self.search_status.as_str(), "Episodes"),
            10 if self.search_mode == 7 => ("Podcasts", self.search_status.as_str(), ""),
            1 => ("Explore", self.search_status.as_str(), "Songs"),
            2 => (
                "Queue",
                "Change the order without interrupting the current song.",
                "Up next",
            ),
            3 => ("History", "Recently played songs.", "Recently played"),
            4 => ("Liked songs", "Saved music.", "Songs"),
            5 => ("Albums", "Records worth returning to.", ""),
            6 => (
                "Playlists",
                "Personal mixes and public collections, together.",
                "",
            ),
            9 => ("Search albums", self.search_status.as_str(), ""),
            10 => ("Search playlists", self.search_status.as_str(), ""),
            12 => ("Search artists", self.search_status.as_str(), ""),
            7 => (
                self.detail
                    .as_ref()
                    .map_or("Collection", |g| g.name.as_str()),
                if let Some(p) = self
                    .detail
                    .as_ref()
                    .and_then(|g| g.saved)
                    .and_then(|i| self.playlists.get(i))
                {
                    if p.description.is_empty() {
                        "Your saved playlist."
                    } else {
                        p.description.as_str()
                    }
                } else {
                    self.detail_status.as_str()
                },
                "Tracks",
            ),
            8 => (
                "Open audio",
                "Play a local file or authorized stream.",
                "Queue",
            ),
            _ => (
                "Discover",
                "A little music goes a long way.",
                "Recently played",
            ),
        };
        ui.set_heading(heading.into());
        ui.set_description(desc.into());
        ui.set_list_title(title.into());
        ui.set_playlist_detail(self.detail.as_ref().is_some_and(|g| g.saved.is_some()));
        let remote = self.detail.as_ref().and_then(|g| g.remote.as_ref());
        ui.set_remote_detail(remote.is_some());
        ui.set_artist_detail(remote.is_some_and(|r| r.is_artist()));
        ui.set_collection_saved(remote.is_some_and(|r| {
            self.saved_collections
                .iter()
                .any(|x| x.id == r.id && x.album == r.album)
        }));
        ui.set_library_page(self.library_page as i32);
        ui.set_library_pages(self.page_count(page) as i32);
        ui.set_can_expand_search(
            page == 1
                && self.search_mode != 8
                && !self.search_expanded
                && !self.results.is_empty()
                && self.wanted_query.is_none(),
        );
        ui.set_song_total(match page {
            2 | 8 => self.list.upcoming.len(),
            4 | 7 => self.filtered_count(page),
            1 => self.results.len(),
            13 => self.local_hits.len(),
            3 => self.list.history.len(),
            _ => 0,
        } as i32);
        sync_rows(
            ui.get_playlist_choices(),
            self.playlists
                .iter()
                .map(|p| SharedString::from(p.name.as_str()))
                .collect::<Vec<_>>(),
            |v| ui.set_playlist_choices(v),
        );
        ui.set_liked(
            current_item
                .as_ref()
                .is_some_and(|q| self.likes.iter().any(|i| i.entry == q.entry)),
        );
        ui.set_shuffle(self.list.shuffle);
        ui.set_repeat_mode(repeat_mode(self.list.repeat));
        if let Some(item) = menu_item {
            let track = self.row(&item, 96);
            ui.set_menu_track(track);
        }
        self.transport(ui);
    }

    fn transport(&mut self, ui: &Studio) {
        let phase = self.snapshot.as_ref().map(|s| &s.phase);
        let status = match phase {
            Some(PlaybackPhase::Seeking)
                if self.seek_pending.is_some()
                    && self.seek_started.elapsed() >= Duration::from_millis(600) =>
            {
                "Buffering…"
            }
            Some(PlaybackPhase::Seeking) => "Playing",
            Some(PlaybackPhase::Opening) => "Opening audio",
            Some(PlaybackPhase::Playing) => "Playing",
            Some(PlaybackPhase::Paused) => "Paused",
            Some(PlaybackPhase::Recovering) => "Recovering connection",
            Some(PlaybackPhase::Stopping) => "Stopping",
            Some(PlaybackPhase::Finished) => "Session ended",
            Some(PlaybackPhase::Failed(reason)) => playback_message(reason),
            None if self.playback.is_some() => "Opening audio",
            None if self.list.current.is_some() => "Ready · paused",
            None => "Ready",
        };
        ui.set_status(status.into());
        let failed = matches!(phase, Some(PlaybackPhase::Failed(_)));
        ui.set_playback_failed(failed);
        ui.set_can_open_provider(
            failed
                && !self.downloads.offline
                && matches!(
                    self.list.current.as_ref().map(|i| &i.entry),
                    Some(Entry::External(_))
                ),
        );
        ui.set_playing(
            self.playback.is_some()
                && !matches!(
                    phase,
                    Some(
                        PlaybackPhase::Paused | PlaybackPhase::Failed(_) | PlaybackPhase::Finished
                    )
                ),
        );
        let total = self.duration().unwrap_or(0);
        let ms = if self.list.current.is_some() {
            self.position_ms()
        } else {
            0
        };
        let mut current = ui.get_current();
        let duration = if total > 0 {
            clock(total)
        } else {
            "—".into()
        };
        if current.duration != duration {
            current.duration = duration;
            ui.set_current(current);
        }
        if !ui.get_seeking() && self.seek_pending.is_none() {
            ui.set_elapsed(clock(ms));
            ui.set_position(if total > 0 {
                (ms as f64 / total as f64).clamp(0.0, 1.0) as f32
            } else {
                0.0
            });
        }
    }

    fn poll(&mut self, ui: &Studio) {
        if self
            .appearance_due
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.appearance_due = None;
            if self.save_library().is_err() {
                self.notice(ui, "Appearance could not be saved on this device.");
            }
        }
        self.poll_audio(ui);
        let mut dirty = false;
        if let Some(playback) = &self.playback {
            let snapshot = playback.snapshot();
            let changed = self
                .snapshot
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(&old.list, &snapshot.list));
            dirty |= changed && !same_list(&self.list, &snapshot.list);
            if snapshot.skipped > self.snapshot.as_ref().map_or(0, |s| s.skipped) {
                ui.set_notice("Could not play this recording · trying next".into());
                self.notice_until = Some(Instant::now() + Duration::from_secs(4));
            }
            if self.list.current.as_ref().map(|i| &i.entry)
                != snapshot.list.current.as_ref().map(|i| &i.entry)
            {
                self.seek_pending = None;
                self.resume_ms = 0;
                if let Some(item) = &snapshot.list.current
                    && !self.autoplay_seen.contains(&item.entry)
                    && self.autoplay_seen.len() < MAX_LIKES
                {
                    self.autoplay_seen.insert(item.entry.clone());
                }
            }
            let history_changed =
                changed && !same_items(&self.list.history, &snapshot.list.history);
            if changed {
                self.remember_episode();
                self.list = (*snapshot.list).clone();
            }
            if history_changed {
                self.save(ui);
            }
            if self.seek_pending.is_some() && !snapshot.seek_pending {
                self.seek_pending = None;
                if snapshot.seek_failed {
                    ui.set_notice("Seek failed. Returned to your previous position.".into());
                    self.notice_until = Some(Instant::now() + Duration::from_secs(5));
                }
            }
            let finished = matches!(snapshot.phase, PlaybackPhase::Finished);
            let terminal = finished || matches!(snapshot.phase, PlaybackPhase::Failed(_));
            if let PlaybackPhase::Failed(reason) = &snapshot.phase {
                ui.set_notice(playback_message(reason).into());
                self.notice_until = Some(Instant::now() + Duration::from_secs(7));
                self.seek_pending = None;
                // Keep the audible position, including after a refused seek.
                if snapshot.played_ms != 0 {
                    self.resume_ms = snapshot.played_ms;
                }
            } else if snapshot.decoded_ms > 0 {
                self.resume_ms = 0;
            }
            self.snapshot = Some(snapshot);
            if terminal {
                self.checkpoint_pending = true;
                self.playback.take();
                dirty = true;
                if finished
                    && self.autoplay
                    && self.list.current.is_none()
                    && self.list.upcoming.is_empty()
                {
                    self.continue_from_library();
                }
            }
        }
        let result = self
            .search
            .as_ref()
            .and_then(|(query, expand, rx)| match rx.try_recv() {
                Ok(result) => Some((query.clone(), *expand, result)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some((query.clone(), *expand, Err("Search worker stopped".into())))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            });
        if let Some((query, expand, result)) = result {
            self.search = None;
            if !self
                .search_cancel
                .load(std::sync::atomic::Ordering::Acquire)
                && self.wanted_query.as_ref() == Some(&query)
                && self.search_expand == expand
            {
                self.wanted_query = None;
                if matches!(ui.get_page(), 1 | 9 | 10 | 12) && !self.downloads.offline {
                    self.marks = Marks::default();
                    match result {
                        Ok((rows, _)) if matches!(self.search_mode, 1..=3) => {
                            let kind = collection_category(self.search_mode);
                            let bytes = catalog::encode_collections(Ok(rows.clone())).into_bytes();
                            if bytes.len() <= 32 * 1024 && !rows.is_empty() {
                                self.remote_cache.retain(|(m, q, _, _)| {
                                    m != kind || !q.eq_ignore_ascii_case(&query)
                                });
                                self.remote_cache.push_back((
                                    kind.to_owned(),
                                    query,
                                    Instant::now(),
                                    bytes,
                                ));
                                while self.remote_cache.len() > 8 {
                                    self.remote_cache.pop_front();
                                }
                            }
                            self.remote_results = rows;
                            self.search_status =
                                format!("{} collections found", self.remote_results.len());
                        }
                        Ok((shows, _)) if self.search_mode == 7 => {
                            self.search_status = format!(
                                "{} podcast shows · choose one to see episodes",
                                shows.len()
                            );
                            self.remote_results = shows;
                        }
                        Ok((_, tracks)) => {
                            if self.search_mode == 8 {
                                for t in &tracks {
                                    if self.taste.episodes.len() < 2048 {
                                        self.taste.episodes.entry(t.id.clone()).or_default();
                                    }
                                }
                            } else if !tracks.is_empty() {
                                let key = format!("{}:{}", self.search_mode, query);
                                self.search_cache
                                    .retain(|(q, _, _, _)| !q.eq_ignore_ascii_case(&key));
                                self.search_cache.push_back((
                                    key,
                                    expand,
                                    Instant::now(),
                                    tracks.clone(),
                                ));
                                while self.search_cache.len() > 8 {
                                    self.search_cache.pop_front();
                                }
                            }
                            self.search_expanded = expand;
                            if !tracks.is_empty() || self.results.is_empty() {
                                self.apply_search(tracks);
                            } else {
                                self.search_status = "Library matches only".into();
                            }
                            if self.search_mode == 8 {
                                self.search_status = format!(
                                    "{} available episodes · first page",
                                    self.results.len()
                                );
                            }
                            if self.search_mode == 0 {
                                self.remember_results(&query);
                            }
                        }
                        Err(e) => self.search_status = e,
                    }
                    dirty = true;
                }
            }
            self.launch_search(ui);
        }
        if !self.downloads.offline {
            self.poll_suggestions(ui);
        }
        if self.playback.is_some() && !self.history_log.disabled {
            self.taste.observe(
                self.list.current.as_ref(),
                self.position_ms(),
                self.duration().unwrap_or(0),
                false,
            );
        }
        self.tick_history(ui);
        self.tick_presence();
        self.tick_lyrics(ui);
        self.poll_downloads(ui);
        if !self.downloads.offline {
            self.poll_updates(ui);
        }
        self.poll_cloud(ui);
        self.poll_import(ui);
        if !self.downloads.offline {
            self.poll_albums(ui);
        }
        dirty |= self.poll_cover(ui);
        dirty |= self.poll_remote(ui);
        if !self.fixture && !self.downloads.offline {
            dirty |= self.artwork.poll();
        }
        if dirty || self.deferred_render {
            self.render(ui);
        }
        if (self.playback.is_some() || self.seek_pending.is_some())
            && (self.deferred_render || !dirty)
        {
            self.transport(ui);
        }
        if !self.session_blocked
            && (self.checkpoint_pending || self.playback.is_some())
            && self.last_checkpoint.elapsed() >= Duration::from_secs(10)
            && self.checkpoint().is_err()
        {
            self.notice(ui, "Could not save playback session");
        }
        if self.notice_until.is_some_and(|t| Instant::now() >= t) {
            self.notice_until = None;
            ui.set_notice("".into());
        }
    }

    fn item(&self, id: i32) -> Option<Item> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.registry.get(i))
            .cloned()
    }
}

fn bind(ui: &Studio, state: &Rc<RefCell<State>>) {
    macro_rules! action {
        ($method:ident, |$s:ident, $w:ident $(, $arg:ident)*| $body:block) => {{
            let weak = ui.as_weak();
            let state = state.clone();
            ui.$method(move |$($arg),*| {let _trace=veloce::startup::Trace::start(stringify!($method)).enter();
                if let Some($w) = weak.upgrade() {
                    let mut borrowed = state.borrow_mut();
                    let $s: &mut State = &mut borrowed;
                    $body
                    $s.render(&$w);
                }
            });
        }};
    }
    {
        let weak = ui.as_weak();
        let owner = state.clone();
        ui.on_search_ready(move || {
            if let Some(w) = weak.upgrade()
                && let Ok(mut s) = owner.try_borrow_mut()
            {
                s.poll(&w);
            }
        });
    }
    action!(on_mark_row, |s, w, index, range, add| {
        s.marks.click(index as usize, range, add);
    });
    action!(on_bulk, |s, w, action| {
        let mut items: Vec<_> = s
            .marks
            .chosen
            .iter()
            .filter_map(|i| s.marks.rows.get(*i))
            .filter_map(|key| s.registry.iter().find(|i| &i.entry == key).cloned())
            .collect();
        s.marks = Marks::default();
        if !items.is_empty() {
            match action {
                1 => s.play_items(&w, items, false),
                2 => {
                    for i in &mut items {
                        s.downloads.local(i);
                    }
                    if s.downloads.local_only() {
                        items.retain(|i| crate::media::available_offline(&i.entry))
                    }
                    let mut count = 0;
                    s.queue_edit(|q| {
                        for t in items {
                            count += usize::from(q.add(t));
                        }
                        count > 0
                    });
                    s.notice(&w, &format!("{count} added to queue"));
                }
                3 => s.save_selection(&w, "Selection", items),
                5 => s.download_items(&w, items),
                4 if w.get_page() == 2 => {
                    s.queue_edit(|q| {
                        q.upcoming
                            .retain(|t| !items.iter().any(|i| i.entry == t.entry));
                        true
                    });
                }
                _ => {}
            }
        }
    });
    action!(on_prepare_actions, |s, w, id, kind| {
        let rows = s.context_rows(&w, id, kind);
        w.set_actions(ModelRc::new(VecModel::from(rows)));
    });
    action!(on_extra_action, |s, w, id, action| {
        if action == 14 {
            if let Some(item) = s.item(id) {
                s.download_items(&w, vec![item]);
            }
        } else if action == 13
            && !s.downloads.offline
            && let Some(seed) = s.item(id)
            && s.taste.music(&seed)
            && let Entry::External(key) = &seed.entry
        {
            s.request_remote("station", key);
            s.radio_seed = Some(seed);
            s.notice(&w, "Finding related tracks…");
        } else if action == 11
            && let Some(item) = s.item(id)
            && let Entry::External(key) = item.entry
        {
            let label = if s.taste.hidden.remove(&key) {
                "Restored to recommendations"
            } else if s.taste.hidden.len() < 2048 {
                s.taste.hidden.insert(key);
                "Hidden from recommendations · library unchanged"
            } else {
                "Hidden songs limit reached"
            };
            s.notice(&w, label);
            s.save(&w);
        } else if let Some(group) = s.menu_group.take() {
            let group = if let Some(index) = group.saved {
                let Some(g) = s.local_group(index).filter(|g| g.name == group.name) else {
                    s.notice(&w, "Playlist changed. Open the menu again.");
                    return;
                };
                g
            } else {
                group
            };
            match action {
                20 => s.open_group(&w, group),
                26 => s.download_items(&w, group.items),
                21 | 22 => s.play_items(&w, group.items, action == 22),
                25 if !s.downloads.offline => {
                    let mut extras = mixes::shelf(s)
                        .into_iter()
                        .find(|g| g.name == "New to you")
                        .map(|g| g.items)
                        .unwrap_or_default();
                    extras.retain(|i| !group.items.iter().any(|t| same_pick(i, t)));
                    extras.truncate(group.items.len().div_ceil(4).min(6));
                    if extras.is_empty() {
                        s.notice(&w, "Refresh Home to find new tracks for this playlist");
                    } else {
                        s.play_items(&w, group.items, true);
                        s.edit(false, |list| {
                            for (i, t) in extras.into_iter().enumerate() {
                                if list.upcoming.len() >= crate::playlist::QUEUE_LIMIT {
                                    break;
                                }
                                list.upcoming
                                    .insert((i * 5 + 3).min(list.upcoming.len()), t);
                            }
                            true
                        });
                    }
                }
                23 => s.save_selection(&w, &group.name, group.items),
                24 => {
                    let mut added = 0;
                    let mut seen: HashSet<_> = s
                        .list
                        .upcoming
                        .iter()
                        .chain(&s.list.current)
                        .map(|i| i.entry.clone())
                        .collect();
                    s.queue_edit(|list| {
                        for item in group.items {
                            if list.upcoming.len() == crate::playlist::QUEUE_LIMIT {
                                break;
                            }
                            if seen.insert(item.entry.clone()) {
                                list.upcoming.push_back(item);
                                added += 1;
                            }
                        }
                        added > 0
                    });
                    s.notice(&w, &format!("{added} songs added to queue"));
                }
                _ => {}
            }
        }
    });
    action!(on_transfer, |s, w, action| {
        s.transfer(&w, action);
    });
    {
        let weak = ui.as_weak();
        let state = Rc::downgrade(state);
        ui.on_choose_export(move || {
            let Some(window) = weak.upgrade() else { return };
            if window.get_choosing_audio() {
                return;
            }
            window.set_choosing_audio(true);
            let dialog = rfd::AsyncFileDialog::new()
                .set_parent(&window.window().window_handle())
                .set_title("Playlist exports and song lists")
                .add_filter("Playlist exports", &["json", "csv", "txt", "m3u", "m3u8"]);
            let target = weak.clone();
            let owner = state.clone();
            if slint::spawn_local(async move {
                let selection = dialog.pick_file().await;
                let Some(ui) = target.upgrade() else { return };
                ui.set_choosing_audio(false);
                if let (Some(file), Some(s)) = (selection, owner.upgrade()) {
                    s.borrow_mut().start_export(&ui, file.path().to_owned());
                }
            })
            .is_err()
            {
                window.set_choosing_audio(false);
                window.set_transfer_message("Cannot open file picker.".into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_audio_action(move |action, value| {
            if let Some(w) = weak.upgrade() {
                state.borrow_mut().audio_action(&w, action, value);
            }
        });
    }
    action!(on_download_action, |s, w, action, index| {
        s.downloads_action(&w, action, index);
    });
    action!(on_insights, |s, w, n| {
        s.insights_action(&w, n);
    });
    action!(on_preferences, |s, w, action| {
        if s.downloads.offline && matches!(action, 0 | 1) && !s.updates.ready() {
            w.set_update_status("Offline Mode is on".into());
            return;
        }
        if action >= 10 {
            s.cloud_action(&w, action);
            return;
        }
        match action {
            0 => s.updates.begin(&w, false),
            1 if s.updates.ready() => {
                s.updates.install = true;
                let _ = slint::quit_event_loop();
            }
            1 => s.updates.begin(&w, true),
            2 => {
                s.updates.mode = (s.updates.mode + 1) % 3;
                s.save(&w);
            }
            3 => {
                if s.updates.switch_channel() {
                    s.save(&w);
                    w.set_has_update(false);
                    w.set_release_notes(updates::installed_notes().into());
                    w.set_update_status("Channel changed".into());
                }
            }
            4 => {
                if let Some(Entry::External(id)) = s.list.current.as_ref().map(|i| i.entry.clone())
                {
                    if !s.taste.hidden.remove(&id) {
                        s.taste.hidden.insert(id);
                    }
                    s.save(&w);
                }
            }
            _ => {}
        }
    });
    action!(on_lyric_action, |s, w, action| {
        s.lyric_action(&w, action);
    });
    action!(on_refresh_mixes, |s, w| {
        s.refresh_mixes();
        w.invoke_scroll_to_top();
    });
    action!(on_navigate, |s, w, page| {
        if page != w.get_page() {
            s.remember_page(&w);
        }
        w.set_page(page);
        if page == 0 {
            s.taste.album_due = Some(Instant::now() + Duration::from_millis(900));
        }
        w.invoke_scroll_to_top();
        s.detail = None;
        s.reset_view(&w);
        s.remote_pending = None;
        s.cancel_query();
        if page == 1 {
            s.search_mode = 0;
            s.show_id = None;
        }
        s.dismiss_search(&w);
        w.set_playlist_picker(false);
        w.set_confirm_delete(false);
        w.set_playlist_form(0);
        w.set_song_menu(false);
    });
    action!(on_search, |s, w, query| {
        if !matches!(w.get_page(), 1 | 9 | 10 | 12 | 13) {
            s.remember_page(&w);
        }
        if s.search_mode == 8 {
            s.search_mode = 7;
            s.show_id = None;
        }
        if !matches!(w.get_page(), 1 | 9 | 10 | 12 | 13) {
            s.search_mode = 0;
        }
        w.set_query(query.clone());
        s.search(&w, query.to_string());
    });
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_query_edited(move |q| {
            if let Some(w) = weak.upgrade() {
                state.borrow_mut().suggest(&w, q.to_string());
            }
        });
    }
    action!(on_clear_search_history, |s, w| {
        s.recent_searches.clear();
        s.search_cache.clear();
        s.taste.hits.clear();
        s.remote_cache
            .retain(|(kind, _, _, _)| kind != "albums" && kind != "song-album");
        s.search_suggestions.clear();
        s.show_suggestions(&w, w.get_query().as_str());
        s.save(&w);
    });
    action!(on_discover_artist, |s, w, artist| {
        s.remember_page(&w);
        w.set_query(artist.clone());
        w.set_page(12);
        s.search_mode = 3;
        s.show_id = None;
        s.search(&w, artist.to_string());
    });
    action!(on_open_track_album, |s, w, id| {
        if let Some(item) = s.item(id)
            && let Entry::External(id) = item.entry
        {
            s.request_remote("song-album", &id);
            s.notice(&w, "Looking up album…");
        }
    });
    for forward in [false, true] {
        let weak = ui.as_weak();
        let state = state.clone();
        let restore = move || {
            if let Some(w) = weak.upgrade() {
                state.borrow_mut().restore_page(&w, forward);
            }
        };
        if forward {
            ui.on_forward(restore);
        } else {
            ui.on_back(restore);
        }
    }
    action!(on_open_shortcut, |s, w, id| {
        if let Some(g) = usize::try_from(id).ok().and_then(|i| s.local_group(i)) {
            s.open_group(&w, g);
        }
    });
    action!(on_open_shelf, |s, w, id| {
        if let Some(g) = usize::try_from(id)
            .ok()
            .and_then(|i| s.shelf_groups.get(i))
            .cloned()
        {
            s.open_group(&w, g);
        }
    });
    action!(on_play_next, |s, w, id| {
        if let Some(item) = s.item(id) {
            s.queue_edit(|list| {
                if list.current.as_ref().is_some_and(|i| i.entry == item.entry) {
                    return false;
                }
                if let Some(pos) = list.upcoming.iter().position(|i| i.entry == item.entry) {
                    list.upcoming.remove(pos);
                } else if list.upcoming.len() >= crate::playlist::QUEUE_LIMIT {
                    return false;
                }
                list.upcoming.push_front(item);
                true
            });
        }
    });
    action!(on_move_queue, |s, w, id, step| {
        if let Some(item) = s.item(id) {
            s.queue_edit(|list| list.move_upcoming(&item.entry, step));
        }
    });
    action!(on_reorder_track, |s, w, id, step| {
        s.reorder_visible(&w, id, step);
    });
    action!(on_select_queued, |s, w, id| {
        if let Some(item) = s.item(id) {
            s.play_item(item);
            s.save(&w);
        }
    });
    action!(on_open_provider, |s, w| {
        if !s.downloads.offline
            && w.get_can_open_provider()
            && let Some(Entry::External(id)) = s.list.current.as_ref().map(|item| &item.entry)
            && catalog::valid_id(id)
            && !accounts::browser(&format!(
                "https://www.youtube.com/watch?v={id}&t={}s",
                s.position_ms() / 1000
            ))
        {
            s.notice(&w, "Could not open your browser");
        }
    });
    action!(on_toggle_skip_failed, |s, w| {
        s.skip_failed = !s.skip_failed;
        if let Some(player) = &s.playback {
            player.set_skip_failed(s.skip_failed);
        }
        s.save(&w);
    });
    action!(on_toggle_autoplay, |s, w| {
        s.autoplay = !s.autoplay;
        s.autoplay_seen.clear();
        s.save(&w);
    });
    action!(on_queue_tools, |s, w, action| {
        if action == 1 && !s.list.upcoming.is_empty() {
            s.save_selection(&w, "Up next", s.list.upcoming.iter().cloned().collect());
        } else if action == 2
            && let Some((mut prior, autoplay)) = s.cleared.take()
        {
            if let Some(current) = &s.list.current {
                prior.retain(|i| i.entry != current.entry);
            }
            s.edit(false, |list| {
                list.upcoming = prior;
                true
            });
            s.autoplay = autoplay;
            s.save(&w);
        }
    });
    action!(on_clear_queue, |s, w| {
        let mut cleared = None;
        let autoplay = s.autoplay;
        s.edit(false, |list| {
            if !list.upcoming.is_empty() && list.upcoming.len() <= 256 {
                cleared = Some((std::mem::take(&mut list.upcoming), autoplay));
            } else {
                list.upcoming.clear();
            }
            true
        });
        s.cleared = cleared;
        s.autoplay = false;
        s.save(&w);
    });
    action!(on_play_liked, |s, w, shuffle| {
        let items = s.library_view(4);
        s.play_items(&w, items, shuffle);
    });
    action!(on_shuffle_collection, |s, w| {
        let items = s.library_view(7);
        s.play_items(&w, items, true);
    });
    // Appearance is device-local. Avoid rebuilding the catalogue or scheduling a
    // cloud sync on each click. The normal shutdown save also flushes pending edits.
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_save_appearance(move || {
            if let Some(w) = weak.upgrade() {
                let mut s = state.borrow_mut();
                s.appearance = appearance::Appearance::read(&w);
                s.ui_zoom = w.get_ui_zoom();
                s.appearance_due = Some(Instant::now() + Duration::from_millis(600));
            }
        });
    }
    action!(on_cycle_zoom, |s, w| {
        s.ui_zoom = match s.ui_zoom {
            90 => 100,
            100 => 110,
            110 => 120,
            120 => 130,
            130 => 140,
            140 => 150,
            150 => 90,
            _ => 100,
        };
        w.set_ui_zoom(s.ui_zoom);
        s.save(&w);
    });
    action!(on_expand_search, |s, w| {
        let query = w.get_query().trim().to_owned();
        if w.get_page() == 1 && !query.is_empty() && !s.search_expanded && s.wanted_query.is_none()
        {
            s.search_expand = true;
            s.wanted_query = Some(query);
            s.search_status = "Loading more songs…".into();
            s.launch_search(&w);
        }
    });
    action!(on_search_kind, |s, w, kind| {
        s.dismiss_search(&w);
        s.wanted_query = None;
        s.search_mode = kind;
        s.show_id = None;
        w.set_page(match kind {
            1 => 9,
            2 | 7 => 10,
            3 => 12,
            4 => 13,
            _ => 1,
        });
        s.detail = None;
        s.remote_pending = None;
        s.remote_results.clear();
        s.search_status = "Enter a search to find music.".into();
        s.search(&w, w.get_query().to_string());
    });
    action!(on_filter_library, |s, w, value| {
        s.library_filter = value
            .trim()
            .chars()
            .take(128)
            .collect::<String>()
            .to_lowercase();
        s.library_page = 0;
    });
    action!(on_cycle_sort, |s, w| {
        s.sort_mode = (s.sort_mode + 1) % 6;
        w.invoke_scroll_to_top();
        w.set_sort_mode(s.sort_mode);
        s.library_page = 0;
    });
    action!(on_library_step, |s, w, step| {
        s.library_page = (s.library_page as i32 + step)
            .clamp(0, (s.page_count(w.get_page()) - 1) as i32) as usize;
        w.invoke_scroll_to_top();
    });
    action!(on_select_track, |s, w, id| {
        if let Some(item) = s.item(id) {
            s.select_visible(&w, item);
        }
    });
    action!(on_queue_track, |s, w, id| {
        if let Some(mut item) = s.item(id) {
            s.downloads.local(&mut item);
            if s.downloads.local_only() && !crate::media::available_offline(&item.entry) {
                s.notice(&w, "This recording is not available offline");
                return;
            }
            let mut added = false;
            s.queue_edit(|list| {
                added = list.add(item);
                added
            });
            s.notice(
                &w,
                if added {
                    "Added to queue"
                } else {
                    "Already queued, playing or queue full"
                },
            );
        }
    });
    action!(on_remove_track, |s, w, id| {
        if let Some(item) = s.item(id) {
            s.queue_edit(|list| list.remove(&item.entry));
        }
    });
    action!(on_toggle_play, |s, w| {
        s.toggle_play();
    });
    action!(on_next_track, |s, w| {
        s.command(PlaybackCommand::Next);
        s.seek_pending = None;
        s.save(&w);
    });
    action!(on_previous_track, |s, w| {
        s.command(PlaybackCommand::Previous);
        s.seek_pending = None;
        s.save(&w);
    });
    action!(on_toggle_shuffle, |s, w| {
        s.edit(false, |l| {
            l.set_shuffle(!l.shuffle);
            true
        });
    });
    action!(on_cycle_repeat, |s, w| {
        s.edit(false, |l| {
            l.repeat = l.repeat.cycle();
            true
        });
    });
    action!(on_set_history, |s, w, value| {
        w.set_history_tab(value);
    });
    action!(on_toggle_like, |s, w| {
        if let Some(item) = s.list.current.clone() {
            s.toggle_item_like(&w, item);
        }
    });
    action!(on_like_track, |s, w, id| {
        if let Some(item) = s.item(id) {
            s.toggle_item_like(&w, item);
        }
    });
    action!(on_choose_playlist, |s, w, id| {
        s.playlist_item = s.item(id);
        if s.playlists.is_empty() {
            s.notice(&w, "Create a playlist first");
        } else {
            w.set_playlist_picker(s.playlist_item.is_some());
        }
    });
    action!(on_add_to_playlist, |s, w, index| {
        if let Some(item) = s.playlist_item.take()
            && let Ok(index) = usize::try_from(index)
        {
            s.add_to_playlist(&w, index, item);
        }
        w.set_playlist_picker(false);
    });
    action!(on_select_collection, |s, w, id| {
        if let Some(g) = usize::try_from(id)
            .ok()
            .and_then(|i| s.groups.get(i))
            .cloned()
        {
            s.open_group(&w, g);
        }
    });
    action!(on_copy_collection, |s, w| {
        s.copy_remote(&w);
    });
    action!(on_import_cover, |s, w, path| {
        s.import_cover(&w, path.to_string());
    });
    action!(on_remove_cover, |s, w| {
        if let Some(i) = s.detail.as_ref().and_then(|g| g.saved) {
            let key = s.playlists[i].cover.take();
            s.save(&w);
            s.remove_cover_file(key);
        }
        w.set_cover_dialog(false);
    });
    action!(on_save_collection, |s, w| {
        if let Some(r) = s
            .detail
            .as_ref()
            .and_then(|g| g.remote.clone())
            .filter(|r| !r.is_artist())
        {
            if s.saved_collections
                .iter()
                .any(|x| x.id == r.id && x.album == r.album)
            {
                s.saved_collections
                    .retain(|x| x.id != r.id || x.album != r.album);
            } else if s.saved_collections.len() < MAX_SAVED_COLLECTIONS {
                s.saved_collections.push(r);
            } else {
                s.notice(&w, "Saved collection limit reached");
            }
            s.save(&w);
        }
    });
    action!(on_remove_playlist_track, |s, w, id| {
        if let Some(index) = s.detail.as_ref().and_then(|g| g.saved)
            && let Some(item) = s.item(id)
        {
            let p = &mut s.playlists[index];
            if let Some(pos) = p.items.iter().position(|i| i.entry == item.entry) {
                p.items.remove(pos);
            }
            if let Some(g) = &mut s.detail {
                g.items = p.items.clone();
            }
            s.save(&w);
        }
    });
    action!(on_rename_playlist, |s, w| {
        let name: String = w.get_detail_name().trim().chars().take(64).collect();
        if let Some(index) = s.detail.as_ref().and_then(|g| g.saved) {
            if name.is_empty()
                || s.playlists
                    .iter()
                    .enumerate()
                    .any(|(i, p)| i != index && p.name == name)
            {
                s.notice(&w, "Choose a unique playlist name");
            } else {
                let old = s.playlists[index].name.clone();
                if let Some((pending, _)) = &mut s.cover_job
                    && *pending == old
                {
                    *pending = name.clone();
                }
                s.playlists[index].name = name.clone();
                s.playlists[index].description = w
                    .get_playlist_description()
                    .trim()
                    .chars()
                    .take(256)
                    .collect();
                for (_, detail, ..) in s.back_pages.iter_mut().chain(s.forward_pages.iter_mut()) {
                    if let Some(g) = detail
                        && g.saved.is_some()
                        && g.name == old
                    {
                        g.name = name.clone();
                    }
                }
                if let Some(g) = &mut s.detail {
                    g.name = name;
                }
                w.set_playlist_form(0);
                s.save(&w);
            }
        }
    });
    action!(on_delete_playlist, |s, w| {
        if let Some(index) = s.detail.as_ref().and_then(|g| g.saved) {
            let removed = s.playlists.remove(index);
            let removed_cover = removed.cover.clone();
            s.back_pages.retain(|(_, g, ..)| {
                !g.as_ref()
                    .is_some_and(|g| g.saved.is_some() && g.name == removed.name)
            });
            s.forward_pages.retain(|(_, g, ..)| {
                !g.as_ref()
                    .is_some_and(|g| g.saved.is_some() && g.name == removed.name)
            });
            s.detail = None;
            w.set_page(6);
            w.invoke_scroll_to_top();
            s.save(&w);
            s.remove_cover_file(removed_cover);
        }
        w.set_confirm_delete(false);
    });
    action!(on_create_playlist, |s, w| {
        let name: String = w.get_playlist_name().trim().chars().take(64).collect();
        if name.is_empty() {
            s.notice(&w, "Enter a playlist name");
        } else if s.playlists.len() >= MAX_PLAYLISTS {
            s.notice(&w, "Playlist limit reached");
        } else if s.playlists.iter().any(|p| p.name == name) {
            s.notice(&w, "Playlist already exists");
        } else {
            let description = w
                .get_playlist_description()
                .trim()
                .chars()
                .take(256)
                .collect();
            s.playlists.push(SavedList {
                name,
                description,
                cover: None,
                items: Vec::new(),
            });
            w.set_playlist_name("".into());
            w.set_playlist_description("".into());
            w.set_playlist_form(0);
            if w.get_page() != 6 {
                s.remember_page(&w);
                w.set_page(6);
                w.invoke_scroll_to_top();
                s.detail = None;
            }
            s.library_page = s.page_count(6) - 1;
            s.save(&w);
        }
    });
    action!(on_save_to_playlist, |s, w| {
        if let Some(index) = s.detail.as_ref().and_then(|g| g.saved)
            && let Some(item) = s.list.current.clone()
        {
            s.add_to_playlist(&w, index, item);
        }
    });
    action!(on_play_collection, |s, w| {
        let items = s.library_view(7);
        s.play_items(&w, items, false);
    });
    {
        let weak = ui.as_weak();
        let state = Rc::downgrade(state);
        ui.on_browse_audio(move || {
            let Some(window) = weak.upgrade() else { return };
            if window.get_choosing_audio() {
                return;
            }
            window.set_choosing_audio(true);
            let dialog = rfd::AsyncFileDialog::new()
                .set_parent(&window.window().window_handle())
                .set_title("Choose audio for Sondle")
                .add_filter("Audio", &["wav", "m4a", "mp4"])
                .add_filter("All files", &["*"]);
            let target = weak.clone();
            let owner = state.clone();
            // Keep decoding while the native modal is open. Neither the window
            // nor its playback state is retained by the dialog.
            if slint::spawn_local(async move {
                let selection = dialog.pick_file().await;
                let Some(ui) = target.upgrade() else { return };
                ui.set_choosing_audio(false);
                if let Some(file) = selection {
                    if let Some(path) = file.path().to_str() {
                        ui.set_source_path(path.into());
                    } else if let Some(state) = owner.upgrade() {
                        state
                            .borrow_mut()
                            .notice(&ui, "This file name cannot be displayed");
                    }
                }
                ui.invoke_focus_player();
            })
            .is_err()
            {
                window.set_choosing_audio(false);
                if let Some(state) = state.upgrade() {
                    state
                        .borrow_mut()
                        .notice(&window, "Could not open the file picker");
                }
            }
        });
    }
    action!(on_open_source, |s, w, value, play| {
        let source = value.trim();
        if source.len() > 8192 || source.chars().any(char::is_control) {
            s.notice(&w, "The audio path or URL is invalid or too long");
        } else if !source.is_empty() {
            match Entry::parse(source.into()) {
                Ok(entry) => {
                    let mut item = Item::from(entry);
                    s.downloads.local(&mut item);
                    if s.downloads.local_only() && !crate::media::available_offline(&item.entry) {
                        s.notice(&w, "Offline Mode requires a local audio file");
                        return;
                    }
                    if play {
                        s.play_item(item);
                    } else {
                        let mut added = false;
                        s.edit(false, |l| {
                            added = l.add(item);
                            added
                        });
                        if !added {
                            s.notice(&w, "Already playing, queued or queue full");
                        }
                    }
                    w.set_source_path("".into());
                }
                Err(_) => s.notice(&w, "Invalid audio source"),
            }
        } else {
            s.notice(&w, "Choose an audio file or paste a URL first");
        }
    });
    action!(on_seek_relative, |s, w, seconds| {
        if s.list.current.is_some() {
            let target = s
                .position_ms()
                .saturating_add_signed(i64::from(seconds) * 1000);
            s.seek_to(target);
            s.transport(&w);
        }
    });
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_scrub_started(|| {
            veloce::startup::Trace::start("scrub_down");
        });
        let dwell = slint::Timer::default();
        ui.on_anticipate(move |fraction| {
            let Some(w) = weak.upgrade() else { return };
            let id = w.get_current().id;
            let window = weak.clone();
            let state = state.clone();
            dwell.start(
                slint::TimerMode::SingleShot,
                std::time::Duration::from_millis(100),
                move || {
                    if let Some(w) = window.upgrade()
                        && w.get_seeking()
                        && w.get_current().id == id
                        && (w.get_scrub_preview() - fraction).abs() <= f32::EPSILON
                        && let Ok(s) = state.try_borrow()
                        && let (Some(total), Some(playback)) = (s.duration(), &s.playback)
                    {
                        playback.preview((fraction.clamp(0., 1.) as f64 * total as f64) as u64);
                    }
                },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        ui.on_seek(move |fraction| {
            let _trace = veloce::startup::Trace::start("scrub_release").enter();
            if let Some(w) = weak.upgrade() {
                let mut s = state.borrow_mut();
                if let Some(total) = s.duration() {
                    let target = (fraction.clamp(0.0, 1.0) as f64 * total as f64) as u64;
                    s.scrub_commits = s.scrub_commits.wrapping_add(1);
                    s.seek_to(target);
                    w.set_elapsed(clock(target));
                }
            }
        });
    }
    {
        let state = state.clone();
        ui.on_volume_changed(move |value| {
            let mut s = state.borrow_mut();
            s.cloud.changed();
            s.volume = value.clamp(0.0, 1.0);
            if let Some(playback) = &s.playback {
                playback.set_volume(s.volume);
            }
        });
    }
}

fn bind_diagnostics(ui: &Studio) {
    use veloce::diagnostics as reports;
    ui.set_diagnostics_enabled(reports::enabled());
    let weak = ui.as_weak();
    ui.on_diagnostics_action(move |action| {
        let Some(window) = weak.upgrade() else { return };
        let result = (|| -> std::io::Result<&'static str> {
            match action {
                0 => {
                    reports::set_enabled(!reports::enabled())?;
                    window.set_diagnostics_enabled(reports::enabled());
                    Ok(if reports::enabled() {
                        "Automatic reports enabled. Nothing is uploaded."
                    } else {
                        "Automatic reports disabled. Saved reports are unchanged."
                    })
                }
                1 => {
                    std::process::Command::new("explorer.exe").arg(reports::folder()?).spawn()?;
                    Ok("Opened the diagnostics folder.")
                }
                2 => {
                    let Some(source) = reports::latest()? else { return Ok("No saved reports yet.") };
                    let Some(dest) = rfd::FileDialog::new()
                        .set_file_name("Sondle-playback-report.json")
                        .add_filter("Playback report", &["json"])
                        .save_file() else { return Ok("Export cancelled.") };
                    let mut file = std::fs::File::create_new(dest)?;
                    use std::io::Write;
                    file.write_all(&source)?;
                    Ok("Report exported. Review it before sharing.")
                }
                3 => {
                    reports::clear()?;
                    Ok("Saved diagnostic reports cleared.")
                }
                _ => Ok("Unknown action."),
            }
        })();
        window.set_diagnostics_status(result.unwrap_or("Could not complete this action. Check the folder or choose a new filename.").into());
    });
}

fn setup(entries: Vec<Entry>, fixture: bool) -> crate::Result<(Studio, Rc<RefCell<State>>)> {
    let ui = Studio::new()?;
    ui.set_live(true);
    bind_diagnostics(&ui);
    ui.set_update_configured(updates::KEY.is_some());
    ui.set_update_status(concat!("Sondle ", env!("CARGO_PKG_VERSION")).into());
    ui.set_cloud_configured(true);
    ui.set_release_notes(updates::installed_notes().into());
    ui.set_cloud_status("Your library stays on this PC until you connect a backup.".into());
    ui.set_playing(false);
    ui.set_position(0.0);
    let state = Rc::new(RefCell::new(State::new(entries, fixture)));
    state.borrow().refresh_audio(&ui);
    ui.set_volume(state.borrow().volume);
    state.borrow().refresh_backup(&ui);
    ui.set_ui_zoom(state.borrow().ui_zoom);
    state.borrow().appearance.apply(&ui);
    appearance::bind_window(&ui);
    ui.set_drawer(false);
    if state.borrow().library_blocked || state.borrow().session_blocked {
        state.borrow_mut().notice(
            &ui,
            "Saved data could not be read. Affected files are protected.",
        );
    }
    state.borrow_mut().render(&ui);
    bind(&ui, &state);
    Ok((ui, state))
}

pub fn run(entries: Vec<Entry>) -> crate::Result<()> {
    let (ui, state) = setup(entries, false)?;
    let weak = ui.as_weak();
    let save_on_exit = state.clone();
    ui.show()?;
    state.borrow_mut().restore_cloud(&ui);
    ui.invoke_focus_player();
    let mut media = None;
    let mut attempts = 0;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(125),
        move || {
            if let Some(ui) = weak.upgrade() {
                let mut s = state.borrow_mut();
                s.poll(&ui);
                if media.is_none() && attempts < 12 {
                    attempts += 1;
                    media = desktop::Desktop::new(&ui);
                }
                if let Some(media) = &mut media {
                    media.poll(&ui, &mut s);
                }
            }
        },
    );
    ui.run()?;
    timer.stop();
    let mut s = save_on_exit.borrow_mut();
    s.history_log.finish("interrupted");
    if !s.fixture
        && let Some(path) = s.library_path.clone()
    {
        s.history_log.flush(&path);
    }
    if let Some(p) = &s.playback {
        let snapshot = p.snapshot();
        s.list = (*snapshot.list).clone();
        s.snapshot = Some(snapshot);
    }
    let session = if s.session_blocked {
        Ok(())
    } else {
        s.checkpoint()
    };
    if !s.library_blocked {
        s.save_library()?;
    }
    session?;
    s.updates.finish()?;
    Ok(())
}

mod review {
    include!("review.rs");
}

/// Render the production component and its real embedded catalogue without
/// loading personal music, saved searches or paths into shareable screenshots.
pub fn snapshots(folder: OsString) -> crate::Result<()> {
    use image::ImageEncoder;
    use slint::Model;
    let folder = PathBuf::from(folder);
    std::fs::create_dir(&folder)?;
    let (ui, state) = setup(Vec::new(), true)?;
    let size = match std::env::var("SONDLE_CAPTURE_SIZE").as_deref() {
        Ok("1280") => Some((1280, 720)),
        Ok("1366") => Some((1366, 768)),
        Ok("1920") => Some((1920, 1080)),
        _ => None,
    };
    let (width, height) = size.unwrap_or((1488, 840));
    ui.set_ui_zoom(if size.is_some() { 100 } else { 120 });
    ui.window()
        .set_size(slint::LogicalSize::new(width as f32, height as f32));
    ui.show()?;
    ui.invoke_focus_player();
    let weak = ui.as_weak();
    let result = Rc::new(RefCell::new(None));
    let output = result.clone();
    slint::Timer::single_shot(Duration::from_millis(500), move || {
        let capture = || -> crate::Result<()> {
            let window = weak.upgrade().ok_or("player closed during capture")?;
            let save = |name: &str| -> crate::Result<()> {
                let frame = window.window().take_snapshot()?;
                let file = std::fs::File::create_new(folder.join(name))?;
                image::codecs::png::PngEncoder::new(file).write_image(
                    frame.as_bytes(),
                    frame.width(),
                    frame.height(),
                    image::ExtendedColorType::Rgba8,
                )?;
                Ok(())
            };
            // Capture the software renderer, including readback but excluding
            // PNG encoding. This is deliberately separate from input-to-paint.
            let sample = |view: &str| -> crate::Result<()> {
                let mut times = [0_u128; 9];
                for (i, t) in times.iter_mut().enumerate() {
                    window.set_position(i as f32 / 10.0);
                    let start = Instant::now();
                    let frame = window.window().take_snapshot()?;
                    *t = start.elapsed().as_micros();
                    std::hint::black_box(&frame);
                }
                times.sort_unstable();
                println!(
                    "software_snapshot view={view} n=9 median_us={} max_us={}",
                    times[4], times[8]
                );
                window.set_position(0.0);
                Ok(())
            };
            window.set_motion(false);
            if size.is_some() {
                review::capture(&window, &save)?;
                window.invoke_navigate(0);
            }
            save("Home.png")?;
            sample("home")?;
            window.set_update_version("0.3.0".into());
            window.set_has_update(true);
            save("Update-offer.png")?;
            window.set_update_ready(true);
            save("Update-ready.png")?;
            window.set_update_ready(false);
            window.set_has_update(false);
            window.set_update_version("".into());
            window.set_theme_mode(1);
            save("Daylight.png")?;
            window.set_theme_mode(0);
            window.set_appearance_open(true);
            save("Appearance.png")?;
            window.set_appearance_open(false);
            window.invoke_search_kind(4);
            save("Open-music.png")?;
            let songs = window.get_songs();
            for row in 0..songs.row_count() {
                let track = songs.row_data(row).ok_or("missing catalogue row")?;
                window.invoke_queue_track(track.id);
            }
            window.invoke_navigate(2);
            window.set_notice("".into());
            save("Queue.png")?;
            sample("queue")?;
            window.invoke_navigate(8);
            save("Open-audio.png")?;
            window.invoke_lyric_action(-1);
            save("Lyrics-empty.png")?;
            // The snapshot profile uses original multilingual test text only.
            window.set_lyric_status("Local LRC   /   Timing sample".into());
            window.set_timed(true);
            let lines: Vec<SharedString> = [
                "The streetlights fade",
                "One last tram crosses the square",
                "\u{0986}\u{09b2}\u{09cb}",
                "\u{0930}\u{094b}\u{0936}\u{0928}\u{0940}",
                "Morning finds the river",
                "A city wakes",
                "And we start again",
            ]
            .into_iter()
            .map(Into::into)
            .collect();
            window.set_verse(ModelRc::new(VecModel::from(lines)));
            window.set_active_line(2);
            window.set_current(Track {
                id: 0,
                title: "Timing sample".into(),
                artist: "Local audio".into(),
                ..Default::default()
            });
            save("Lyrics.png")?;
            sample("lyrics")?;
            window.invoke_lyric_action(-1);
            window.set_settings_open(true);
            save("Settings.png")?;
            window.set_settings_open(false);
            window.set_audio_open(true);
            window.invoke_audio_action(17, 6);
            save("Audio.png")?;
            window.set_audio_open(false);
            state
                .borrow_mut()
                .downloads
                .load(&std::env::temp_dir(), &serde_json::Value::Null);
            window.set_downloads_open(true);
            state.borrow_mut().poll_downloads(&window);
            assert_eq!(window.get_offline_tracks().row_count(), 0);
            save("Downloads.png")?;
            // Eligibility and layout can be probed without starting a transfer.
            let eligible = discovery::open_music()?
                .pop()
                .ok_or("empty open catalogue")?;
            {
                let mut app = state.borrow_mut();
                app.list.current = Some(eligible);
                app.render(&window);
            }
            window.set_downloads_open(false);
            window.invoke_navigate(11);
            assert!(window.get_can_download_current());
            save("Eligible.png")?;
            window.set_playback_failed(true);
            window.set_status("Audio ended early. Press Play to retry.".into());
            save("Interrupted.png")?;
            window.set_playback_failed(false);
            window.invoke_navigate(0);
            window.set_backup_open(true);
            save("Backup.png")?;
            window.set_backup_open(false);
            window.set_insights_open(true);
            save("Activity.png")?;
            window.set_insights_open(false);
            window.invoke_navigate(14);
            save("Updates.png")?;
            if size.is_none() {
                window.set_query("render fixture".into());
                for (kind, label) in [
                    (0, "songs"),
                    (1, "albums"),
                    (3, "artists"),
                    (2, "playlists"),
                ] {
                    for run in ["cold", "repeat"] {
                        let at = Instant::now();
                        window.invoke_search_kind(kind);
                        while state.borrow().wanted_query.is_some() {
                            state.borrow_mut().poll(&window);
                            if at.elapsed() > Duration::from_secs(5) {
                                return Err("category timed out".into());
                            }
                            std::thread::yield_now();
                        }
                        if kind == 0 {
                            assert!(window.get_songs().row_count() > 0);
                        } else {
                            assert!(window.get_collections().row_count() > 0);
                        }
                        let frame = window.window().take_snapshot()?;
                        assert!(frame.width() > 0);
                        println!(
                            "category_render_us kind={label} run={run} us={}",
                            at.elapsed().as_micros()
                        );
                    }
                }
                window.invoke_navigate(14);
            }
            window.invoke_transfer(0);
            save("Import.png")
        };
        *output.borrow_mut() = Some(capture());
        let _ = slint::quit_event_loop();
    });
    ui.run()?;
    result
        .borrow_mut()
        .take()
        .ok_or("snapshot timer did not run")?
}

// Isolated native Windows test: real keyboard events exercise the exact production
// bindings and headless audio worker; no user library or network is involved.
pub fn keyboard_probe(audio: OsString, report: OsString) -> crate::Result<()> {
    let port = audio
        .to_str()
        .and_then(|s| s.strip_prefix("loopback:"))
        .and_then(|s| s.parse::<u16>().ok());
    let entries = if let Some(port) = port {
        vec![Entry::Http(format!("http://127.0.0.1:{port}/audio"))]
    } else {
        let second = PathBuf::from(&audio).with_extension("second.wav");
        std::fs::copy(&audio, &second)?;
        vec![Entry::File(audio), Entry::File(second.into_os_string())]
    };
    let original = entries[0].clone();
    let (ui, state) = setup(entries, true)?;
    {
        let mut s = state.borrow_mut();
        s.list.advance(false);
        if let Some(item) = &mut s.list.current {
            item.duration_ms = Some(if port.is_some() { 190_000 } else { 30_000 });
        }
        s.render(&ui);
    }
    ui.set_drawer(false);
    ui.window().set_size(slint::LogicalSize::new(1000.0, 700.0));
    ui.show()?;
    ui.invoke_focus_player();
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    let path = PathBuf::from(report);
    let mut last = String::new();
    let mut held_updates = 0_u32;
    timer.start(slint::TimerMode::Repeated,Duration::from_millis(75),move || {
        if let Some(w) = weak.upgrade() {
            let mut s = state.borrow_mut();
            s.poll(&w);
            // Force the same refresh path as an arriving cover while a real
            // Windows mouse press is being held over a recent track.
            if w.get_home_pressed() {
                s.render(&w);
                held_updates += 1;
            }
            if held_updates > 0 && !w.get_home_pressed() && !w.get_has_update() {
                // Simulate a verified offer only in the isolated UI probe.
                w.set_update_version("0.3.0".into());
                w.set_has_update(true);
            }
            let value = serde_json::json!({
                "update_notice":w.get_update_notice(),"update_offer":w.get_has_update(),
                "page":w.get_page(),"recent":slint::Model::row_count(&w.get_picks()),
                "original":s.list.current.as_ref().is_some_and(|i| i.entry == original),
                "held_updates":held_updates,"deferred":s.deferred_render,"held":w.get_home_pressed(),
                "first_x":w.get_layout_song_x(),"scale":w.window().scale_factor(),
                "play_point":[w.get_play_x(),w.get_play_y()],
                "scrub":[w.get_scrub_x(),w.get_scrub_y(),w.get_scrub_span()],"preview":w.get_scrub_preview(),
                "held_seek":w.get_seeking(),"commits":s.scrub_commits,"pending":s.seek_pending.is_some(),
                "playing":w.get_playing(),"position":s.position_ms(),"volume":s.volume,
                "shuffle":s.list.shuffle,"repeat":repeat_mode(s.list.repeat),
                "liked":w.get_liked(),"query":w.get_query().as_str(),
                "mini":w.get_mini(),"settings":w.get_settings_open(),
                "drawer":w.get_drawer(),"lyrics":w.get_show_lyrics(),"audio_tab":w.get_audio_tab(),
                "width":w.window().size().width,"height":w.window().size().height,
                "search_focused":w.get_search_focused(),"suggestions":w.get_suggestions_open(),
                "playlist_form":w.get_playlist_form(),"playlist_name":w.get_playlist_name().as_str(),
                "queue":s.list.upcoming.len(),"history":s.list.history.len()
            }).to_string();
            if value != last {
                let tmp = path.with_extension("tmp");
                if std::fs::write(&tmp,&value).is_ok() && std::fs::rename(&tmp,&path).is_ok() { last = value; }
            }
        }
    });
    ui.run()?;
    Ok(())
}

pub fn drag_probe(path: OsString) -> crate::Result<()> {
    let library = PathBuf::from(path);
    let report = library.with_file_name("geometry.json");
    let (ui, state) = setup(Vec::new(), true)?;
    {
        let mut s = state.borrow_mut();
        s.library_path = Some(library);
        s.playlists.push(SavedList {
            name: "Drag fixture".into(),
            description: "Manual order".into(),
            cover: None,
            items: ["AAAAAAAAAAA", "BBBBBBBBBBB"]
                .into_iter()
                .map(|id| {
                    let mut item: Item = Entry::External(id.into()).into();
                    item.title = id.into();
                    item
                })
                .collect(),
        });
        let group = s.local_group(0).unwrap();
        s.open_group(&ui, group);
        s.render(&ui);
        s.save_library()?;
    }
    ui.set_drawer(false);
    ui.window().set_size(slint::LogicalSize::new(820.0, 680.0));
    ui.show()?;
    ui.invoke_focus_player();
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    let mut last = String::new();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(50),
        move || {
            if let Some(ui) = weak.upgrade() {
                state.borrow_mut().poll(&ui);
                let data = serde_json::json!({
                    "x":ui.get_layout_song_x(),"top":ui.get_layout_song_top(),
                    "pitch":ui.get_layout_song_pitch(),"height":ui.get_layout_song_height(),
                    "zoom":ui.get_ui_zoom(),"dragging":ui.get_reordering(),
                    "rows":slint::Model::row_count(&ui.get_songs()),"page":ui.get_page()
                })
                .to_string();
                if data != last {
                    let temp = report.with_extension("tmp");
                    if std::fs::write(&temp, &data).is_ok()
                        && std::fs::rename(&temp, &report).is_ok()
                    {
                        last = data;
                    }
                }
            }
        },
    );
    ui.run()?;
    Ok(())
}

pub fn transition_smoke(path: OsString, headless: bool) -> crate::Result<()> {
    let (ui, state) = setup(Vec::new(), true)?;
    let second = std::env::temp_dir().join(format!("veloce-transition-{}.wav", std::process::id()));
    let bad = std::env::temp_dir().join(format!("veloce-invalid-{}.wav", std::process::id()));
    std::fs::copy(PathBuf::from(path.clone()), &second)?;
    std::fs::write(&bad, b"invalid wav")?;
    let second_entry = Entry::File(second.clone().into_os_string());
    {
        let mut s = state.borrow_mut();
        s.fixture = headless;
        // This existing smoke checks the opt-in skip policy. Default stop
        // behavior is independently exercised by the playback fault suite.
        s.skip_failed = true;
        s.playlists.push(SavedList {
            name: "Transitions".into(),
            description: String::new(),
            cover: None,
            items: vec![
                Entry::File(path).into(),
                Entry::File(bad.clone().into_os_string()).into(),
                second_entry.clone().into(),
            ],
        });
        let group = s.local_group(0).unwrap();
        s.open_group(&ui, group);
        s.render(&ui);
    }
    ui.invoke_play_collection();
    let start = Instant::now();
    let mut played = false;
    let mut skipped = false;
    loop {
        state.borrow_mut().poll(&ui);
        let s = state.borrow();
        if let Some(snap) = &s.snapshot {
            if let PlaybackPhase::Failed(reason) = &snap.phase {
                return Err(format!("transition: {reason}").into());
            }
            skipped |= snap.skipped == 1;
            played |= snap
                .list
                .current
                .as_ref()
                .is_some_and(|i| i.entry == second_entry)
                && snap.decoded_ms >= 500;
        }
        if s.playback.is_none() && s.list.current.is_none() {
            assert!(
                played && skipped,
                "Play All did not advance through failed middle track"
            );
            break;
        }
        drop(s);
        if start.elapsed() > Duration::from_secs(15) {
            return Err("collection transition timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(second);
    let _ = std::fs::remove_file(bad);
    println!("sidecar_play_all_transition_and_failed_track=PASS headless={headless}");
    Ok(())
}

fn session_restore_smoke(path: &OsString) -> crate::Result<()> {
    let dir = std::env::temp_dir().join(format!("veloce-session-smoke-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let items: Vec<Item> = ["AAAAAAAAAAA", "BBBBBBBBBBB", "CCCCCCCCCCC"]
        .into_iter()
        .map(|id| {
            let mut item: Item = Entry::External(id.into()).into();
            item.duration_ms = Some(10_000);
            item
        })
        .collect();
    let mut s = State::new(Vec::new(), true);
    s.library_path = Some(dir.join("library.json"));
    assert!(s.list.play_context(items, 0, false));
    s.list.repeat = Repeat::All;
    s.list.shuffle = true;
    s.resume_ms = 1250;
    s.checkpoint()?;
    let mut loaded = State::new(Vec::new(), true);
    loaded.library_path = s.library_path.clone();
    loaded.load_session();
    assert_eq!(loaded.position_ms(), 1250);
    assert!(loaded.playback.is_none());
    assert_eq!(
        loaded.list.current.as_ref().unwrap().entry,
        Entry::External("AAAAAAAAAAA".into())
    );
    assert_eq!(
        loaded.list.upcoming[0].entry,
        Entry::External("BBBBBBBBBBB".into())
    );
    assert_eq!(
        loaded.list.upcoming[1].entry,
        Entry::External("CCCCCCCCCCC".into())
    );
    assert!(
        loaded.list.current_enrolled() && loaded.list.shuffle && loaded.list.repeat == Repeat::All
    );
    loaded.seek_to(1600);
    loaded.checkpoint()?;
    s.load_session();
    assert_eq!(s.position_ms(), 1600);
    let _ = std::fs::remove_dir_all(dir);
    let playback = GuiPlayback::start_at(
        Playlist::from_entries(vec![Entry::File(path.clone())]),
        0.7,
        true,
        1250,
    );
    let start = Instant::now();
    let mut resumed = false;
    loop {
        let snap = playback.snapshot();
        resumed |= snap.decoded_ms >= 1500 && matches!(snap.phase, PlaybackPhase::Playing);
        match snap.phase {
            PlaybackPhase::Finished => {
                assert!(resumed, "restore seek did not decode at saved position");
                break;
            }
            PlaybackPhase::Failed(reason) => return Err(format!("resume fixture: {reason}").into()),
            _ => {}
        }
        if start.elapsed() > Duration::from_secs(10) {
            return Err("resume fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("sidecar_session_restore_and_initial_seek=PASS");
    Ok(())
}

pub fn feature_probe(path: OsString, with_import: bool) -> crate::Result<()> {
    use slint::Model;
    let (ui, state) = setup(Vec::new(), true)?;
    let mut tracks = Vec::new();
    let tone = PathBuf::from(&path);
    ui.invoke_audio_action(17, 6);
    ui.invoke_audio_action(14, 0);
    {
        let mut s = state.borrow_mut();
        for n in 0..1000 {
            let item = Item {
                entry: Entry::External(format!("{n:011}")),
                title: format!("Recording {n}"),
                subtitle: format!("Artist {}", n % 64),
                duration_ms: Some(210000),
                artwork: None,
            };
            tracks.push(to_json(&item).ok_or("fixture conversion failed")?);
            s.likes.push(item);
        }
        s.play_item(Entry::File(path).into());
        s.render(&ui);
    }
    ui.invoke_lyric_action(-1);
    ui.set_query("fixture".into());
    ui.invoke_search("fixture".into());
    let copy = std::thread::spawn(move || downloads::probe(tone));
    let worker = std::thread::spawn(move || {
        let mut doc = serde_json::json!({"volume":0.5,"autoplay":true});
        doc["likes"] = serde_json::Value::Array(tracks);
        cloud::probe(doc)
    });
    let started = Instant::now();
    let mut saw_first = false;
    let mut saw_second = false;
    let mut ranked = false;
    let mut importing = false;
    let mut saved = false;
    loop {
        state.borrow_mut().poll(&ui);
        if with_import && !importing && state.borrow().search.is_none() {
            importing = true;
            ui.invoke_transfer(0);
            ui.set_transfer_link("https://music.youtube.com/playlist?list=PLsondle2500".into());
            ui.invoke_transfer(1);
        }
        if importing && !saved && ui.get_transfer_step() == 3 {
            ui.invoke_transfer(19);
            ui.invoke_transfer(5);
            let app = state.borrow();
            let list = app.playlists.last().ok_or("No imported playlist")?;
            if app.playback.is_none()
                || list.items.len() != 2500
                || list.name != "Large import"
                || !list
                    .items
                    .iter()
                    .enumerate()
                    .all(|(i, t)| t.entry == Entry::External(format!("{:011}", i % 2000)))
            {
                return Err("Concurrent import lost order or playback".into());
            }
            saved = true;
        }
        let s = state.borrow();
        if !ranked && s.playback.is_some() {
            ranked = !mixes::shelf(&s).is_empty();
        }
        if ui.get_timed() && ui.get_verse().row_count() >= 2 {
            saw_first |= ui.get_active_line() == 0;
            saw_second |= ui.get_active_line() == 1;
        }
        if s.playback.is_none() && s.search.is_none() {
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err("feature test timed out".into());
        }
        drop(s);
        std::thread::sleep(Duration::from_millis(20));
    }
    if copy.join().ok() != Some(true) {
        return Err("Download verification failed".into());
    }
    if (with_import && !saved)
        || !saw_first
        || !saw_second
        || !ranked
        || worker.join().ok() != Some(16)
        || state.borrow().results.is_empty()
    {
        return Err("playback, LRC, ranking, sync batch or search failed".into());
    }
    Ok(())
}

pub fn smoke(path: OsString) -> crate::Result<()> {
    use slint::Model;
    let (ui, state) = setup(Vec::new(), true)?;
    ui.set_query("fixture".into());
    ui.invoke_search("fixture".into());
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("catalog fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ui.get_songs().row_count(), 1);
    let track = ui.get_songs().row_data(0).unwrap();
    assert_eq!(track.title.as_str(), "Fixture song");
    assert_eq!(ui.get_top_result().title, track.title);
    assert_eq!(state.borrow().recent_searches[0], "fixture");
    assert!(ui.get_can_expand_search());
    ui.invoke_search("fixture".into());
    assert_eq!(ui.get_songs().row_count(), 1);
    assert!(state.borrow().search.is_none());
    ui.invoke_expand_search();
    let started = Instant::now();
    while state.borrow().search.is_some() {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("expanded search timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(state.borrow().search_expanded);
    assert!(!ui.get_can_expand_search());
    println!("sidecar_fast_search_cache_expand=PASS");
    {
        let mut s = state.borrow_mut();
        let item = s.results[0].item.clone();
        s.likes.push(item);
    }
    ui.set_query("fixture".into());
    ui.invoke_search_kind(4);
    assert_eq!(ui.get_page(), 13);
    assert_eq!(ui.get_songs().row_count(), 1);
    ui.invoke_query_edited("fixture".into());
    assert!(state.borrow().suggest_due.is_none());
    assert!(state.borrow().search.is_none());
    state.borrow_mut().likes.clear();
    ui.invoke_search("".into());
    assert!(ui.get_songs().row_count() > 0);
    assert!(
        state
            .borrow()
            .local_hits
            .iter()
            .all(|i| matches!(i.entry, Entry::Http(_)))
    );
    let open_track = ui.get_songs().row_data(0).unwrap();
    ui.invoke_prepare_actions(open_track.id, 0);
    let actions = ui.get_actions();
    assert!((0..actions.row_count()).any(|i| actions.row_data(i).unwrap().action == 14));
    ui.set_query("fixture".into());
    ui.invoke_search_kind(0);
    ui.set_query("fixture".into());
    ui.invoke_query_edited("fixture".into());
    let started = Instant::now();
    while ui.get_suggestions().row_count() < 2 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(8) {
            return Err("suggestions fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.set_suggestions_open(false);
    ui.set_query("".into());
    ui.invoke_query_edited("".into());
    assert!(ui.get_suggestions_open());
    for kind in [1, 2, 3, 0] {
        ui.invoke_search_kind(kind);
        assert!(!ui.get_suggestions_open());
        assert!(!ui.get_search_focused());
    }
    assert!(state.borrow().suggest_due.is_none());
    println!("sidecar_search_category_focus=PASS");
    ui.set_query("fixture".into());
    ui.invoke_search("fixture".into());
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("search fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_queue_track(ui.get_songs().row_data(0).unwrap().id);
    ui.invoke_navigate(2);
    let id = ui.get_songs().row_data(0).unwrap().id;
    ui.invoke_queue_track(id);
    assert_eq!(ui.get_songs().row_count(), 1);
    ui.invoke_remove_track(id);
    assert_eq!(ui.get_songs().row_count(), 0);
    ui.invoke_like_track(ui.get_current().id); // no active item yet
    ui.invoke_search_kind(1);
    let started = Instant::now();
    while ui.get_collections().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("album search fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_select_collection(0);
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("album detail fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        state
            .borrow()
            .detail
            .as_ref()
            .and_then(|g| g.remote.as_ref())
            .and_then(|r| r.artwork.as_ref())
            .is_some()
    );
    ui.invoke_save_collection();
    ui.invoke_like_track(ui.get_songs().row_data(0).unwrap().id);
    ui.invoke_navigate(5);
    assert_eq!(ui.get_collections().row_count(), 1);
    ui.invoke_search_kind(2);
    let started = Instant::now();
    while ui.get_collections().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("playlist search fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_select_collection(0);
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("playlist detail fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_save_collection();
    ui.invoke_search_kind(3);
    let started = Instant::now();
    while ui.get_collections().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("artist search fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_select_collection(0);
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("artist tracks fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ui.get_artist_detail());
    println!("sidecar_artist_and_suggestions=PASS");
    ui.invoke_navigate(6);
    assert_eq!(ui.get_collections().row_count(), 1);
    ui.set_playlist_name("Fixture playlist".into());
    ui.invoke_create_playlist();
    assert_eq!(ui.get_collections().row_count(), 2);
    ui.invoke_navigate(4);
    assert_eq!(ui.get_songs().row_count(), 1);
    ui.invoke_choose_playlist(ui.get_songs().row_data(0).unwrap().id);
    ui.invoke_add_to_playlist(0);
    ui.invoke_navigate(6);
    ui.invoke_select_collection(0);
    assert_eq!(ui.get_songs().row_count(), 1);
    ui.set_detail_name("Renamed fixture".into());
    ui.set_playlist_description("Saved liner notes".into());
    ui.invoke_rename_playlist();
    let temp =
        std::env::temp_dir().join(format!("veloce-library-smoke-{}.json", std::process::id()));
    {
        let mut s = state.borrow_mut();
        s.taste.hits = s.likes.clone();
        s.library_path = Some(temp.clone());
        s.ui_zoom = 120;
        ui.set_preset(3);
        ui.set_deck_width(354);
        ui.set_deck_pinned(false);
        ui.set_gradients(false);
        s.appearance = appearance::Appearance::read(&ui);
        s.save_library()?;
        s.save_library()?; // verify replacement, not just initial creation
        s.library_path = None;
    }
    let mut loaded = State::new(Vec::new(), true);
    loaded.library_path = Some(temp.clone());
    loaded.load_library();
    assert_eq!(loaded.likes.len(), 1);
    assert_eq!(loaded.taste.hits.len(), 1);
    assert!(loaded.taste.album_due.is_none());
    let mut original = loaded.likes[0].clone();
    original.subtitle = "Example".into();
    let mut alternate = original.clone();
    alternate.entry = Entry::External("abcDEF12345".into());
    assert!(same_pick(&original, &alternate));
    alternate.title.push_str(" (Live)");
    assert!(same_pick(&original, &alternate));
    for release in loaded.saved_collections.iter().filter(|r| r.album) {
        assert_eq!(State::remote_group(release).badge(), "RELEASE");
    }
    assert_eq!(loaded.saved_collections.len(), 2);
    assert_eq!(loaded.playlists[0].name, "Renamed fixture");
    assert_eq!(loaded.playlists[0].description, "Saved liner notes");
    assert_eq!(loaded.playlists[0].items.len(), 1);
    assert_eq!(loaded.recent_searches[0], "fixture");
    assert_eq!(loaded.ui_zoom, 120);
    assert_eq!(loaded.appearance, appearance::Appearance::read(&ui));
    ui.set_deck_width(480);
    ui.set_deck_pinned(true);
    loaded.appearance.apply(&ui);
    assert_eq!(ui.get_deck_width(), 354);
    assert!(!ui.get_deck_pinned());
    appearance::Appearance::default().apply(&ui);
    assert!(
        loaded
            .saved_collections
            .iter()
            .any(|r| r.album && r.artwork.is_some())
    );
    let before = ui.get_layout_rail_width();
    ui.invoke_cycle_zoom();
    assert_eq!(ui.get_ui_zoom(), 130);
    assert!(ui.get_layout_rail_width() > before);
    state.borrow_mut().ui_zoom = 100;
    ui.set_ui_zoom(100);
    println!("sidecar_ui_zoom_persistence=PASS");
    live_art::format_smoke()?;
    let cover_dir = std::env::temp_dir().join(format!("veloce-cover-smoke-{}", std::process::id()));
    std::fs::create_dir_all(&cover_dir)?;
    let jpeg = cover_dir.join("source.jpg");
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut data).encode(
        &vec![130; 128 * 128 * 3],
        128,
        128,
        image::ExtendedColorType::Rgb8,
    )?;
    std::fs::write(&jpeg, data)?;
    let key = live_art::import_cover(&jpeg, &cover_dir).ok_or("cover fixture failed")?;
    assert!(live_art::valid_cover_key(&key));
    assert!(cover_dir.join(format!("{key}.jpg")).is_file());
    let _ = std::fs::remove_dir_all(cover_dir);
    println!("sidecar_cover_import=PASS");
    let _ = std::fs::remove_file(temp);
    ui.invoke_remove_playlist_track(ui.get_songs().row_data(0).unwrap().id);
    assert_eq!(ui.get_songs().row_count(), 0);
    ui.invoke_delete_playlist();
    assert_eq!(ui.get_collections().row_count(), 1);
    println!("studio_library_roundtrip=PASS");
    ui.invoke_navigate(6);
    ui.invoke_transfer(0);
    ui.set_transfer_link("https://www.youtube.com/playlist?list=PL01234567890123".into());
    ui.invoke_transfer(1);
    let started = Instant::now();
    while ui.get_transfer_step() == 2 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("playlist worker timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ui.get_transfer_step(), 3);
    let count = state.borrow().playlists.len();
    ui.set_playlist_name("Imported fixture".into());
    ui.invoke_transfer(5);
    assert_eq!(state.borrow().playlists.len(), count + 1);
    assert!(ui.get_songs().row_count() > 0);
    ui.invoke_delete_playlist();
    assert_eq!(state.borrow().playlists.len(), count);
    println!("playlist_import_review_and_save=PASS");
    ui.invoke_navigate(4);
    let song = ui.get_songs().row_data(0).unwrap();
    ui.invoke_prepare_actions(song.id, 0);
    let choices = ui.get_actions();
    assert!(choices.iter().any(|r| r.action == 11));
    assert!(choices.iter().any(|r| r.action == 14));
    assert!(!choices.iter().any(|r| r.action == 7));
    ui.invoke_extra_action(song.id, 11);
    assert!(!state.borrow().taste.allows(&state.borrow().likes[0]));
    ui.invoke_extra_action(ui.get_songs().row_data(0).unwrap().id, 11);
    assert!(state.borrow().taste.allows(&state.borrow().likes[0]));
    ui.invoke_navigate(6);
    ui.invoke_transfer(0);
    ui.invoke_transfer(21);
    assert_eq!(ui.get_transfer_step(), 5);
    ui.set_transfer_link("Artist - One\r\nArtist - Two\r\nArtist - One".into());
    ui.invoke_transfer(20);
    assert_eq!(ui.get_transfer_step(), 1);
    assert!(ui.get_transfer_message().contains("Track count  3"));
    ui.invoke_transfer(0);
    assert!(ui.get_transfer_link().is_empty());
    ui.set_playlist_form(0);
    assert_eq!(state.borrow().playlists.len(), count);
    println!("copied_tracks_review_cancel=PASS");
    {
        let mut data: Vec<Item> = (0..90)
            .map(|i| Entry::External(format!("{i:011}")).into())
            .collect();
        let moved = data[75].entry.clone();
        assert!(State::move_saved(&mut data, &moved, -70));
        assert_eq!(data[5].entry, moved);
        let mut s = state.borrow_mut();
        s.likes = data;
        s.render(&ui);
    }
    ui.invoke_navigate(4);
    assert_eq!(ui.get_library_pages(), 3);
    let first = ui.get_songs().row_data(0).unwrap().id;
    ui.invoke_reorder_track(first, 80);
    assert_eq!(
        state.borrow().likes[80].entry,
        Entry::External("00000000000".into())
    );
    ui.invoke_filter_library("no-match".into());
    assert_eq!(ui.get_songs().row_count(), 0);
    ui.invoke_filter_library("".into());
    assert_eq!(ui.get_songs().row_count(), 40);
    ui.invoke_cycle_sort();
    assert_eq!(ui.get_sort_mode(), 1);
    ui.invoke_mark_row(1, false, true);
    ui.invoke_mark_row(4, true, false);
    assert_eq!(ui.get_mark_count(), 4);
    ui.invoke_mark_row(2, false, true);
    assert_eq!(ui.get_mark_count(), 3);
    ui.invoke_bulk(0);
    assert_eq!(ui.get_mark_count(), 0);
    {
        let path =
            std::env::temp_dir().join(format!("veloce-order-smoke-{}.json", std::process::id()));
        let mut s = state.borrow_mut();
        s.library_path = Some(path.clone());
        s.save_library()?;
        s.library_path = None;
        let mut loaded = State::new(Vec::new(), true);
        loaded.library_path = Some(path.clone());
        loaded.load_library();
        assert_eq!(loaded.likes.len(), 90);
        assert_eq!(
            loaded.likes[80].entry,
            Entry::External("00000000000".into())
        );
        let _ = std::fs::remove_file(path);
        s.likes.clear();
    }
    println!("sidecar_library_order_filter_pages=PASS");
    ui.invoke_navigate(1);
    ui.invoke_search("fixture".into());
    let started = Instant::now();
    while ui.get_songs().row_count() == 0 {
        state.borrow_mut().poll(&ui);
        if started.elapsed() > Duration::from_secs(10) {
            return Err("queue fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ui.invoke_queue_track(ui.get_songs().row_data(0).unwrap().id);
    // A missing source must give feedback without altering the queue.
    let queued = state.borrow().list.upcoming.len();
    ui.invoke_open_source("   ".into(), false);
    assert_eq!(
        ui.get_notice().as_str(),
        "Choose an audio file or paste a URL first"
    );
    assert_eq!(state.borrow().list.upcoming.len(), queued);
    ui.invoke_open_source(path.to_string_lossy().into_owned().into(), false);
    ui.invoke_navigate(2);
    assert_eq!(ui.get_songs().row_count(), 2);
    let second = ui.get_songs().row_data(1).unwrap().id;
    ui.invoke_move_queue(second, -1);
    assert!(ui.get_can_undo_queue());
    ui.invoke_queue_tools(2);
    let second = ui.get_songs().row_data(1).unwrap().id;
    ui.invoke_move_queue(second, -1);
    assert!(matches!(
        &state.borrow().list.upcoming[0].entry,
        Entry::File(_)
    ));
    ui.invoke_clear_queue();
    assert_eq!(ui.get_songs().row_count(), 0);
    assert!(ui.get_can_undo_queue());
    ui.invoke_queue_tools(2);
    assert_eq!(ui.get_songs().row_count(), 2);
    assert!(matches!(
        state.borrow().list.upcoming[0].entry,
        Entry::File(_)
    ));
    ui.invoke_clear_queue();
    ui.invoke_navigate(11);
    ui.invoke_back();
    assert_eq!(ui.get_page(), 2);
    ui.invoke_forward();
    assert_eq!(ui.get_page(), 11);
    println!("sidecar_queue_and_navigation=PASS");
    ui.invoke_cycle_repeat();
    assert_eq!(ui.get_repeat_mode(), 1);
    ui.invoke_open_source(path.to_string_lossy().into_owned().into(), true);
    let started = Instant::now();
    let mut near_end = false;
    let mut loops = 0;
    loop {
        state.borrow_mut().poll(&ui);
        let mut restart = false;
        {
            let s = state.borrow();
            match s.snapshot.as_ref().map(|snap| &snap.phase) {
                Some(PlaybackPhase::Finished) => {
                    assert_eq!(loops, 2, "repeat stopped before both modes replayed");
                    assert!(
                        s.list
                            .history
                            .iter()
                            .any(|i| matches!(&i.entry, Entry::File(_)))
                    );
                    break;
                }
                Some(PlaybackPhase::Failed(reason)) => {
                    return Err(format!("native audio: {reason}").into());
                }
                _ => {}
            }
            if let Some(snap) = &s.snapshot {
                if near_end && snap.decoded_ms < 1000 && s.list.current.is_some() {
                    restart = true;
                    near_end = false;
                    assert!(s.list.upcoming.is_empty());
                } else if snap.decoded_ms >= 2250 {
                    near_end = true;
                }
            }
        }
        if restart && loops < 2 {
            loops += 1;
            ui.invoke_cycle_repeat();
            assert_eq!(ui.get_repeat_mode(), if loops == 1 { 2 } else { 0 });
        }
        if started.elapsed() > Duration::from_secs(15) {
            return Err("repeat/local audio fixture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("studio_repeat_all_one_off=PASS");
    // Real library playback: click a liked song, naturally advance to the second,
    // then use the opt-in library fallback for a third distinct local fixture.
    let second = std::env::temp_dir().join(format!("veloce-next-{}.wav", std::process::id()));
    let third = std::env::temp_dir().join(format!("veloce-autoplay-{}.wav", std::process::id()));
    std::fs::copy(PathBuf::from(path.clone()), &second)?;
    std::fs::copy(PathBuf::from(path.clone()), &third)?;
    let second_entry = Entry::File(second.clone().into_os_string());
    let third_entry = Entry::File(third.clone().into_os_string());
    {
        let mut s = state.borrow_mut();
        s.likes = vec![
            Entry::File(path.clone()).into(),
            second_entry.clone().into(),
        ];
        s.known.clear();
        s.known.push_back(Record {
            item: third_entry.clone().into(),
            album: String::new(),
        });
        s.autoplay = true;
    }
    ui.invoke_navigate(4);
    ui.invoke_select_track(ui.get_songs().row_data(0).unwrap().id);
    assert_eq!(state.borrow().list.upcoming.len(), 1);
    assert_eq!(state.borrow().list.upcoming[0].entry, second_entry);
    let started = Instant::now();
    let mut seen_second = false;
    let mut seen_third = false;
    loop {
        state.borrow_mut().poll(&ui);
        let s = state.borrow();
        if let Some(snap) = &s.snapshot {
            if let Some(current) = &snap.list.current
                && snap.decoded_ms > 100
            {
                seen_second |= current.entry == second_entry;
                seen_third |= current.entry == third_entry;
            }
            if let PlaybackPhase::Failed(reason) = &snap.phase {
                return Err(format!("library playback: {reason}").into());
            }
        }
        if s.playback.is_none() && s.list.current.is_none() {
            assert!(
                seen_second && seen_third,
                "collection continuation or autoplay did not play audio"
            );
            break;
        }
        drop(s);
        if started.elapsed() > Duration::from_secs(16) {
            return Err("library playback timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(second);
    let _ = std::fs::remove_file(third);
    println!("sidecar_library_continuous_audio_autoplay=PASS");
    println!("studio_real_catalog_queue_audio=PASS");
    println!("studio_memory={}", crate::windows::snapshot()?);
    session_restore_smoke(&path)?;
    transition_smoke(path, true)?;
    Ok(())
}
