//! Versioned, bounded metadata contract. No stream resolution.
use super::{ProviderError, Result};
use serde_json::{Value, json};

pub const MAX_SONGS: usize = 20;
const MAX_WIRE_BYTES: usize = 32 * 1024;
pub const MAX_COLLECTION_TRACKS: usize = 10_000;
pub const MAX_COLLECTION_WIRE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_SEARCH_RESULTS: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub artwork: Option<String>,
}

fn text(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_query(query: &str) -> bool {
    !query.trim().is_empty() && query.len() <= 1024 && !query.chars().any(char::is_control)
}

pub fn artwork_url(value: &str) -> Option<String> {
    if value.len() > 768 {
        return None;
    }
    let url = reqwest::Url::parse(value).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
        || !matches!(
            url.host_str(),
            Some(
                "lh3.googleusercontent.com"
                    | "lh4.googleusercontent.com"
                    | "lh5.googleusercontent.com"
                    | "lh6.googleusercontent.com"
                    | "i.ytimg.com"
                    | "i9.ytimg.com"
                    | "yt3.ggpht.com"
                    | "yt3.googleusercontent.com"
            )
        )
    {
        return None;
    }
    Some(url.to_string())
}

fn parse_song(row: &Value) -> Option<Song> {
    if row["kind"].as_str()? != "song" {
        return None;
    }
    let id = row["id"].as_str()?;
    if !valid_id(id) {
        return None;
    }
    let title = text(row["title"].as_str()?);
    if title.is_empty() {
        return None;
    }
    Some(Song {
        id: id.to_owned(),
        title,
        artist: text(row["artist"].as_str().unwrap_or_default()),
        album: row["album"].as_str().map(text).filter(|s| !s.is_empty()),
        duration_ms: row["duration_ms"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= 86_400_000),
        artwork: row["artwork"].as_str().and_then(artwork_url),
    })
}

pub fn encode(result: Result<Vec<Song>>, peak_ws: Option<u64>, elapsed_ms: u128) -> String {
    encode_bounded(
        result,
        peak_ws,
        elapsed_ms,
        MAX_SONGS,
        MAX_WIRE_BYTES,
        Value::Null,
    )
}

pub fn encode_collection_tracks(result: Result<Vec<Song>>) -> String {
    encode_details(result, Value::Null)
}

pub fn encode_details(result: Result<Vec<Song>>, details: Value) -> String {
    encode_bounded(
        result,
        None,
        0,
        MAX_COLLECTION_TRACKS,
        MAX_COLLECTION_WIRE_BYTES,
        details,
    )
}

fn encode_bounded(
    result: Result<Vec<Song>>,
    peak_ws: Option<u64>,
    elapsed_ms: u128,
    count: usize,
    bytes: usize,
    details: Value,
) -> String {
    let mut envelope = match result {
        Ok(songs) => json!({"version":1,"songs":songs.into_iter().take(count).map(|s| json!({
            "kind":"song","id":s.id,"title":s.title,"artist":s.artist,"album":s.album,
            "duration_ms":s.duration_ms,"artwork":s.artwork
        })).collect::<Vec<_>>() }),
        Err(error) => json!({"version":1,"error":error.to_string()}),
    };
    if !details.is_null() {
        envelope["collection"] = details;
    }
    envelope["worker_peak_ws_bytes"] = json!(peak_ws);
    envelope["worker_elapsed_ms"] = json!(elapsed_ms);
    let encoded = envelope.to_string();
    if encoded.len() < bytes {
        return encoded;
    }
    if count == MAX_COLLECTION_TRACKS {
        return json!({"version":1,"error":"ResolverOutputTooLarge"}).to_string();
    }
    while envelope.to_string().len() >= bytes {
        if let Some(rows) = envelope["songs"].as_array_mut() {
            rows.pop();
        } else {
            return json!({"version":1,"error":"ResolverOutputTooLarge"}).to_string();
        }
    }
    envelope.to_string()
}

#[derive(Debug)]
pub struct CatalogReport {
    pub collection: Value,
    pub songs: Vec<Song>,
    pub worker_peak_ws_bytes: Option<u64>,
    pub worker_elapsed_ms: Option<u64>,
}

pub fn decode(bytes: &[u8]) -> Result<CatalogReport> {
    decode_bounded(bytes, MAX_SONGS, MAX_WIRE_BYTES)
}

pub fn decode_collection_tracks(bytes: &[u8]) -> Result<CatalogReport> {
    decode_bounded(bytes, MAX_COLLECTION_TRACKS, MAX_COLLECTION_WIRE_BYTES)
}

fn decode_bounded(bytes: &[u8], count: usize, limit: usize) -> Result<CatalogReport> {
    if bytes.len() > limit {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ProviderError::InvalidResponse)?;
    if value["version"].as_u64() != Some(1) {
        return Err(ProviderError::UnsupportedCatalogVersion);
    }
    if let Some(error) = value["error"].as_str() {
        return Err(match error {
            "HttpForbidden" => ProviderError::HttpForbidden,
            "HttpUnauthorized" => ProviderError::HttpUnauthorized,
            "RateLimited" => ProviderError::RateLimited,
            "LoginRequired" => ProviderError::LoginRequired,
            "ResolverTimeout" => ProviderError::ResolverTimeout,
            "InvalidInput" => ProviderError::InvalidInput,
            "Network" => ProviderError::Network,
            "TransientNetwork" => ProviderError::TransientNetwork,
            "UnsupportedCatalogVersion" => ProviderError::UnsupportedCatalogVersion,
            "ResolverOutputTooLarge" => ProviderError::ResolverOutputTooLarge,
            _ => ProviderError::InvalidResponse,
        });
    }
    let rows = value["songs"]
        .as_array()
        .ok_or(ProviderError::InvalidResponse)?;
    if rows.len() > count {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    let mut songs = Vec::<Song>::new();
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let song = parse_song(row).ok_or(ProviderError::InvalidResponse)?;
        if count == MAX_COLLECTION_TRACKS || seen.insert(song.id.clone()) {
            songs.push(song);
        }
    }
    Ok(CatalogReport {
        collection: value.get("collection").cloned().unwrap_or_default(),
        songs,
        worker_peak_ws_bytes: value["worker_peak_ws_bytes"].as_u64(),
        worker_elapsed_ms: value["worker_elapsed_ms"].as_u64(),
    })
}

#[cfg(feature = "catalog")]
fn project(items: impl IntoIterator<Item = rustypipe::model::TrackItem>) -> Vec<Song> {
    project_bounded(items, MAX_SONGS)
}

#[cfg(feature = "catalog")]
fn project_bounded(
    items: impl IntoIterator<Item = rustypipe::model::TrackItem>,
    limit: usize,
) -> Vec<Song> {
    project_tracks(items, limit, false)
}

#[cfg(feature = "catalog")]
fn project_tracks(
    items: impl IntoIterator<Item = rustypipe::model::TrackItem>,
    limit: usize,
    playlist: bool,
) -> Vec<Song> {
    let mut songs = Vec::<Song>::new();
    let mut seen = std::collections::HashSet::new();
    for t in items {
        if (!playlist && !t.track_type.is_track())
            || !valid_id(&t.id)
            || (!playlist && !seen.insert(t.id.clone()))
        {
            continue;
        }
        let title = text(&t.name);
        if title.is_empty() {
            continue;
        }
        let artist = text(
            &t.artists
                .iter()
                .take(8)
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        let artwork = t
            .cover
            .iter()
            .filter(|c| c.width <= 1024 && c.height <= 1024)
            .filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256), url)))
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, url)| url);
        songs.push(Song {
            id: t.id,
            title,
            artist,
            album: t.album.map(|a| text(&a.name)).filter(|s| !s.is_empty()),
            duration_ms: t
                .duration
                .map(|s| u64::from(s) * 1000)
                .filter(|ms| *ms > 0 && *ms <= 86_400_000),
            artwork,
        });
        if songs.len() == limit {
            break;
        }
    }
    songs
}

#[cfg(feature = "catalog")]
fn catalog_error(error: rustypipe::error::Error) -> ProviderError {
    use rustypipe::error::Error;
    match error {
        Error::HttpStatus(401, _) => ProviderError::HttpUnauthorized,
        Error::HttpStatus(403, _) => ProviderError::HttpForbidden,
        Error::HttpStatus(429, _) => ProviderError::RateLimited,
        Error::HttpStatus(502..=504, _) => ProviderError::TransientNetwork,
        Error::Http(_) => ProviderError::Network,
        Error::Auth(_) => ProviderError::LoginRequired,
        _ => ProviderError::InvalidResponse,
    }
}

// Normalize user phrasing for local ranking only.
#[cfg(feature = "catalog")]
fn search_terms(query: &str) -> String {
    query
        .split_whitespace()
        .enumerate()
        .filter_map(|(i, word)| {
            if i != 0 && word.eq_ignore_ascii_case("by") {
                None
            } else {
                Some(word)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(feature = "catalog")]
fn relevance(terms: &str, row: &Song) -> u8 {
    let title = row.title.to_lowercase();
    let artist = row.artist.to_lowercase();
    let mut title_hit = false;
    for word in terms.split_whitespace() {
        let word = word.trim_matches(|c: char| c.is_ascii_punctuation());
        if word.is_empty() {
            continue;
        }
        if title.contains(word) {
            title_hit = true;
        } else if !artist.contains(word) {
            return 0;
        }
    }
    if !title_hit {
        return 0;
    }
    if title == terms
        || format!("{title} {artist}") == terms
        || format!("{artist} {title}") == terms
    {
        3
    } else if [
        "remix",
        "cover",
        "slowed",
        "live version",
        "karaoke",
        "sped up",
    ]
    .iter()
    .any(|v| title.contains(v) && !terms.contains(v))
    {
        1
    } else {
        2
    }
}

#[cfg(feature = "catalog")]
fn merge_results(terms: &str, mut songs: Vec<Song>, videos: Vec<Song>, limit: usize) -> Vec<Song> {
    let mut seen: std::collections::HashSet<_> = songs.iter().map(|s| s.id.clone()).collect();
    // Keep room for a few provider-ranked videos even when transliteration
    // or alternate spelling prevents a literal term match.
    let pivot = songs.len().min(limit.saturating_sub((limit / 4).min(4)));
    songs.splice(
        pivot..pivot,
        videos.into_iter().filter(|s| seen.insert(s.id.clone())),
    );
    songs.sort_by_cached_key(|s| std::cmp::Reverse(relevance(terms, s)));
    songs.truncate(limit);
    songs
}

#[cfg(feature = "catalog")]
async fn page(
    client: &rustypipe::client::RustyPipe,
    query: &str,
    expand: bool,
    kind: SearchKind,
) -> Result<Vec<Song>> {
    use rustypipe::model::{TrackItem, TrackType};
    use tokio::time::{Duration, timeout};
    let q = client.query().unauthenticated();
    let limit = if expand {
        MAX_SEARCH_RESULTS
    } else {
        MAX_SONGS
    };
    let mut rows = match kind {
        SearchKind::Songs => q.music_search_tracks(query).await,
        SearchKind::Videos => q.music_search_videos(query).await,
        SearchKind::All => q.music_search::<TrackItem, _>(query, None).await,
    }
    .map_err(catalog_error)?;
    if expand {
        let _ = timeout(Duration::from_secs(5), rows.items.extend_limit(&q, limit)).await;
    }
    let (tracks, videos): (Vec<_>, Vec<_>) = rows
        .items
        .items
        .into_iter()
        .filter(|t| matches!(t.track_type, TrackType::Track | TrackType::Video))
        .partition(|t| t.track_type.is_track());
    let songs = if kind == SearchKind::Videos {
        Vec::new()
    } else {
        project_bounded(tracks, limit)
    };
    let clips = if kind == SearchKind::Songs {
        Vec::new()
    } else {
        project_tracks(videos, limit, true)
    };
    Ok(merge_results(
        &search_terms(query).to_lowercase(),
        songs,
        clips,
        limit,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    All,
    Songs,
    Videos,
}

#[cfg(feature = "catalog")]
struct Interactive {
    runtime: tokio::runtime::Runtime,
    client: rustypipe::client::RustyPipe,
}
#[cfg(feature = "catalog")]
fn interactive<T>(work: impl FnOnce(&Interactive) -> Result<T>) -> Result<T> {
    // The caller has a single replaceable foreground request. Imports,
    // playback and radio never hold this lock or use this runtime.
    static SESSION: std::sync::Mutex<Option<Interactive>> = std::sync::Mutex::new(None);
    let mut slot = SESSION.lock().map_err(|_| ProviderError::Network)?;
    if slot.is_none() {
        let runtime = collection_runtime()?;
        let client = runtime.block_on(async { collection_client() })?;
        *slot = Some(Interactive { runtime, client });
    }
    work(slot.as_ref().ok_or(ProviderError::Network)?)
}

pub async fn interruptible<T>(
    request: impl std::future::Future<Output = Result<T>>,
    cancel: &std::sync::atomic::AtomicBool,
    seconds: u64,
) -> Result<T> {
    use tokio::time::{Duration, timeout};
    let mut task = std::pin::pin!(timeout(Duration::from_secs(seconds), request));
    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(ProviderError::ResolverTimeout);
        }
        if let Ok(result) = timeout(Duration::from_millis(16), &mut task).await {
            return result.map_err(|_| ProviderError::ResolverTimeout)?;
        }
    }
}
#[cfg(feature = "catalog")]
pub fn instant_search(
    query: &str,
    expand: bool,
    kind: SearchKind,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Song>> {
    if !valid_query(query) {
        return Err(ProviderError::InvalidInput);
    }
    interactive(|s| {
        s.runtime.block_on(interruptible(
            page(&s.client, query, expand, kind),
            cancel,
            if expand { 14 } else { 9 },
        ))
    })
}
#[cfg(not(feature = "catalog"))]
pub fn instant_search(
    _query: &str,
    _expand: bool,
    _kind: SearchKind,
    _cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Song>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
pub fn instant_suggestions(
    query: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>> {
    if !valid_query(query) {
        return Err(ProviderError::InvalidInput);
    }
    interactive(|s| {
        s.runtime.block_on(interruptible(
            async {
                let result = s
                    .client
                    .query()
                    .unauthenticated()
                    .music_search_suggestion(query)
                    .await
                    .map_err(catalog_error)?;
                Ok(result.terms.into_iter().map(|x| text(&x)).take(6).collect())
            },
            cancel,
            3,
        ))
    })
}
#[cfg(not(feature = "catalog"))]
pub fn instant_suggestions(
    _query: &str,
    _cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
fn search_catalog(query: &str, expand: bool) -> Result<Vec<Song>> {
    instant_search(query, expand, SearchKind::Songs, &Default::default())
}

#[cfg(feature = "catalog")]
pub fn search(query: &str) -> Result<Vec<Song>> {
    search_catalog(query, false)
}

#[cfg(not(feature = "catalog"))]
pub fn search(_query: &str) -> Result<Vec<Song>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

/// Local fixture uses the real RustyPipe model conversion, not a fake JSON result.
#[cfg(feature = "catalog")]
pub fn fixture() -> Result<Vec<Song>> {
    let mut rows = Vec::new();
    for (id, kind) in [
        ("AAAAAAAAAAA", "track"),
        ("BBBBBBBBBBB", "video"),
        ("CCCCCCCCCCC", "episode"),
        ("AAAAAAAAAAA", "track"),
    ] {
        let row = json!({
            "id":id,"name":"Fixture song","duration":180,
            "cover":[{"url":"https://lh3.googleusercontent.com/fixture=w256-h256","width":256,"height":256}],
            "artists":[{"id":null,"name":"Fixture artist"}],"artist_id":null,
            "album":{"id":"MPREfixture","name":"Fixture album"},"view_count":null,
            "track_type":kind,"track_nr":null,"by_va":false
        });
        rows.push(serde_json::from_value(row).map_err(|_| ProviderError::InvalidResponse)?);
    }
    Ok(project(rows))
}

#[cfg(not(feature = "catalog"))]
pub fn fixture() -> Result<Vec<Song>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

/// A public collection reference, never a stream ticket or a user credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionRef {
    pub id: String,
    pub album: bool,
    pub title: String,
    pub artist: String,
    pub artwork: Option<String>,
}

pub fn collection_id(id: &str, album: bool) -> bool {
    (if album {
        id.starts_with("MPRE")
    } else {
        id.starts_with("PL")
            || id.starts_with("OLAK")
            || id.starts_with("RD")
            || id.starts_with("VL")
            || artist_id(id)
    }) && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn artist_id(id: &str) -> bool {
    id.starts_with("UC")
        && id.len() == 24
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl CollectionRef {
    pub fn is_artist(&self) -> bool {
        !self.album && artist_id(&self.id)
    }

    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "album": self.album, "title": self.title,
            "artist": self.artist, "artwork": self.artwork})
    }

    pub fn from_json(row: &Value) -> Option<Self> {
        let id = row["id"].as_str()?;
        let album = row["album"].as_bool()?;
        let title = text(row["title"].as_str()?);
        if !collection_id(id, album) || title.is_empty() {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            album,
            title,
            artist: text(row["artist"].as_str().unwrap_or_default()),
            artwork: row["artwork"].as_str().and_then(artwork_url),
        })
    }
}

pub fn encode_collections(result: Result<Vec<CollectionRef>>) -> String {
    match result {
        Ok(rows) => {
            let mut rows: Vec<_> = rows
                .iter()
                .take(MAX_SONGS)
                .map(CollectionRef::to_json)
                .collect();
            loop {
                let output = json!({"version":1,"collections":rows}).to_string();
                if output.len() <= MAX_WIRE_BYTES {
                    return output;
                }
                rows.pop();
            }
        }
        Err(error) => json!({"version":1,"error":error.to_string()}).to_string(),
    }
}

pub fn decode_collections(bytes: &[u8]) -> Result<Vec<CollectionRef>> {
    if bytes.len() > MAX_WIRE_BYTES {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| ProviderError::InvalidResponse)?;
    if v["version"].as_u64() != Some(1) {
        return Err(ProviderError::UnsupportedCatalogVersion);
    }
    let rows = v["collections"]
        .as_array()
        .ok_or(ProviderError::InvalidResponse)?;
    if rows.len() > MAX_SONGS {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    let mut result = Vec::<CollectionRef>::new();
    for row in rows {
        let item = CollectionRef::from_json(row).ok_or(ProviderError::InvalidResponse)?;
        if !result
            .iter()
            .any(|r| r.id == item.id && r.album == item.album)
        {
            result.push(item);
        }
    }
    Ok(result)
}

#[cfg(feature = "catalog")]
fn collection_client() -> Result<rustypipe::client::RustyPipe> {
    rustypipe::client::RustyPipe::builder()
        .no_storage()
        .no_reporter()
        .n_http_retries(1)
        .build()
        .map_err(|_| ProviderError::Network)
}

#[cfg(feature = "catalog")]
fn collection_runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| ProviderError::Network)
}

#[cfg(feature = "catalog")]
pub fn search_collections(query: &str, album: bool) -> Result<Vec<CollectionRef>> {
    instant_collections(query, Some(album), &Default::default())
}

/// Some(true) selects albums, Some(false) playlists, None artists.
#[cfg(feature = "catalog")]
pub fn instant_collections(
    query: &str,
    album: Option<bool>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<CollectionRef>> {
    if !valid_query(query) {
        return Err(ProviderError::InvalidInput);
    }
    interactive(|s| {
        s.runtime.block_on(interruptible(async{
        let client=&s.client;
        let Some(album)=album else{return artist_rows(client,query).await;};
        let result=async{
            let q = client.query().unauthenticated();
            if album {
                let rows = q.music_search_albums(query).await?;
                Ok::<_, rustypipe::error::Error>(rows.items.items.into_iter().take(MAX_SONGS).filter_map(|a| {
                    CollectionRef::from_json(&json!({"id":a.id,"album":true,"title":a.name,
                        "artist":a.artists.iter().take(8).map(|x| x.name.as_str()).collect::<Vec<_>>().join(", "),
                        "artwork":a.cover.iter().filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256),url))).min_by_key(|(d,_)| *d).map(|(_,url)| url)}))
                }).collect())
            } else {
                let rows = q.music_search_playlists(query, true).await?;
                Ok(rows.items.items.into_iter().take(MAX_SONGS).filter(|p| !p.is_podcast).filter_map(|p| {
                    CollectionRef::from_json(&json!({"id":p.id,"album":false,"title":p.name,
                        "artist":"YouTube Music playlist",
                        "artwork":p.thumbnail.iter().filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256),url))).min_by_key(|(d,_)| *d).map(|(_,url)| url)}))
                }).collect())
            }
        }.await;
        result.map_err(catalog_error)
    },cancel,9))
    })
}
#[cfg(not(feature = "catalog"))]
pub fn instant_collections(
    _query: &str,
    _album: Option<bool>,
    _cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<CollectionRef>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(not(feature = "catalog"))]
pub fn search_collections(_query: &str, _album: bool) -> Result<Vec<CollectionRef>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
pub fn collection_details(id: &str, album: bool) -> Result<(Vec<Song>, Value)> {
    if !collection_id(id, album) {
        return Err(ProviderError::InvalidInput);
    }
    collection_runtime()?.block_on(async {
        let client = collection_client()?;
        let result = tokio::time::timeout(std::time::Duration::from_secs(25), async {
            let q = client.query().unauthenticated();
            let tracks = if album {
                let album = q.music_album(id).await?;
                let cover = album
                    .cover
                    .iter()
                    .filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256), url)))
                    .min_by_key(|(distance, _)| *distance)
                    .map(|(_, url)| url);
                let description = album.description.map(|d| d.0.iter().map(|c| c.get_text()).collect::<String>());
                let details = json!({"title": text(&album.name), "total":album.track_count,
                     "description":description.as_deref().map(text), "complete":album.tracks.len()<=MAX_COLLECTION_TRACKS});
                let mut songs = project_tracks(album.tracks, MAX_COLLECTION_TRACKS, true);
                for song in &mut songs {
                    if cover.is_some() {
                        song.artwork = cover.clone();
                    }
                }
                return Ok((songs,details));
            } else if artist_id(id) {
                q.music_artist(id, false).await?.tracks
            } else {
                let mut playlist = q.music_playlist(id).await?;
                // Keep the available prefix when a continuation is slow or unavailable.
                let fetched = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    playlist.tracks.extend_limit(&q, MAX_COLLECTION_TRACKS),
                )
                .await;
                let received = playlist.tracks.items.len();
                let complete = matches!(fetched, Ok(Ok(()))) && playlist.tracks.ctoken.is_none()
                    && playlist.tracks.items.len() <= MAX_COLLECTION_TRACKS;
                let description = playlist.description.map(|d| d.0.iter().map(|c| c.get_text()).collect::<String>());
                let total = playlist.track_count.or(playlist.tracks.count);
                let artwork = playlist.thumbnail.iter().filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256),url))).min_by_key(|c| c.0).map(|c| c.1);
                let songs = project_tracks(playlist.tracks.items, MAX_COLLECTION_TRACKS, true);
                let details=json!({"title":text(&playlist.name), "description":description.as_deref().map(text),
                    "total":total, "complete":complete && songs.len() == received, "artwork":artwork});
                return Ok((songs,details));
            };
            Ok::<_, rustypipe::error::Error>((project_bounded(tracks, MAX_COLLECTION_TRACKS), Value::Null))
        })
        .await
        .map_err(|_| ProviderError::ResolverTimeout)?;
        result.map_err(|_| ProviderError::InvalidResponse)
    })
}

#[cfg(not(feature = "catalog"))]
pub fn collection_details(_id: &str, _album: bool) -> Result<(Vec<Song>, Value)> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
pub fn search_more(query: &str) -> Result<Vec<Song>> {
    search_catalog(query, true)
}

#[cfg(not(feature = "catalog"))]
pub fn search_more(_query: &str) -> Result<Vec<Song>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
pub fn search_artists(query: &str) -> Result<Vec<CollectionRef>> {
    instant_collections(query, None, &Default::default())
}

#[cfg(feature = "catalog")]
async fn artist_rows(
    client: &rustypipe::client::RustyPipe,
    query: &str,
) -> Result<Vec<CollectionRef>> {
    let rows = client
        .query()
        .unauthenticated()
        .music_search_artists(query)
        .await
        .map_err(catalog_error)?;
    Ok(rows
        .items
        .items
        .into_iter()
        .take(MAX_SONGS)
        .filter_map(|a| {
            CollectionRef::from_json(&json!({
                "id": a.id, "album": false, "title": a.name,
                "artist": "Artist", "artwork": null
            }))
        })
        .collect())
}

#[cfg(not(feature = "catalog"))]
pub fn search_artists(_query: &str) -> Result<Vec<CollectionRef>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

/// One anonymous radio page. Never paginate or request playback here.
#[cfg(feature = "catalog")]
pub fn radio(id: &str) -> Result<Vec<Song>> {
    if !valid_id(id) {
        return Err(ProviderError::InvalidInput);
    }
    collection_runtime()?.block_on(async {
        let client = collection_client()?;
        let page = tokio::time::timeout(
            std::time::Duration::from_secs(6),
            client.query().unauthenticated().music_radio_track(id),
        )
        .await
        .map_err(|_| ProviderError::ResolverTimeout)?
        .map_err(catalog_error)?;
        Ok(project_bounded(
            page.items.into_iter().filter(|t| t.id != id),
            24,
        ))
    })
}
#[cfg(not(feature = "catalog"))]
pub fn radio(_id: &str) -> Result<Vec<Song>> {
    Err(ProviderError::InvalidInput)
}

#[cfg(feature = "catalog")]
pub fn song_album(id: &str) -> Result<Vec<CollectionRef>> {
    if !valid_id(id) {
        return Err(ProviderError::InvalidInput);
    }
    collection_runtime()?.block_on(async {
        let client = collection_client()?;
        let details = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            client.query().unauthenticated().music_details(id),
        )
        .await
        .map_err(|_| ProviderError::ResolverTimeout)?
        .map_err(|_| ProviderError::InvalidResponse)?;
        let artwork = details
            .track
            .cover
            .iter()
            .filter_map(|c| artwork_url(&c.url).map(|url| (c.height.abs_diff(256), url)))
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, url)| url);
        Ok(details
            .track
            .album
            .and_then(|a| {
                CollectionRef::from_json(&json!({
                    "id": a.id, "album": true, "title": a.name,
                    "artist": "Album", "artwork": artwork
                }))
            })
            .into_iter()
            .collect())
    })
}

#[cfg(not(feature = "catalog"))]
pub fn song_album(_id: &str) -> Result<Vec<CollectionRef>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

#[cfg(feature = "catalog")]
pub fn suggestions(query: &str) -> Result<Vec<String>> {
    if !valid_query(query) {
        return Err(ProviderError::InvalidInput);
    }
    collection_runtime()?.block_on(async {
        let client = collection_client()?;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            client
                .query()
                .unauthenticated()
                .music_search_suggestion(query),
        )
        .await
        .map_err(|_| ProviderError::ResolverTimeout)?
        .map_err(|_| ProviderError::InvalidResponse)?;
        Ok(result.terms.into_iter().map(|s| text(&s)).take(6).collect())
    })
}

#[cfg(not(feature = "catalog"))]
pub fn suggestions(_query: &str) -> Result<Vec<String>> {
    Err(ProviderError::UnsupportedCatalogVersion)
}

pub fn encode_suggestions(result: Result<Vec<String>>) -> String {
    match result {
        Ok(terms) => json!({"version":1,"terms":terms.into_iter().take(6).map(|s| text(&s)).collect::<Vec<_>>() }).to_string(),
        Err(error) => json!({"version":1,"error":error.to_string()}).to_string(),
    }
}

pub fn decode_suggestions(bytes: &[u8]) -> Result<Vec<String>> {
    if bytes.len() > MAX_WIRE_BYTES {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| ProviderError::InvalidResponse)?;
    if value["version"].as_u64() != Some(1) {
        return Err(ProviderError::UnsupportedCatalogVersion);
    }
    let terms = value["terms"]
        .as_array()
        .ok_or(ProviderError::InvalidResponse)?;
    if terms.len() > 6 {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    Ok(terms
        .iter()
        .filter_map(Value::as_str)
        .map(text)
        .filter(|s| !s.is_empty())
        .collect())
}

pub fn artist_fixture() -> Vec<CollectionRef> {
    vec![CollectionRef {
        id: "UC1234567890123456789012".to_owned(),
        album: false,
        title: "Fixture artist".to_owned(),
        artist: "Artist".to_owned(),
        artwork: None,
    }]
}

pub fn collection_fixture(album: bool) -> Vec<CollectionRef> {
    vec![CollectionRef {
        id: if album { "MPREfixture" } else { "PLfixture" }.to_owned(),
        album,
        title: if album {
            "Fixture album"
        } else {
            "Fixture playlist"
        }
        .to_owned(),
        artist: "Fixture artist".to_owned(),
        artwork: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn artist_and_suggestion_protocols_are_bounded() {
        let artist = artist_fixture();
        assert!(artist[0].is_artist());
        let wire = encode_collections(Ok(artist));
        assert!(decode_collections(wire.as_bytes()).unwrap()[0].is_artist());
        let wire = encode_suggestions(Ok(vec!["music".to_owned(); 20]));
        assert_eq!(decode_suggestions(wire.as_bytes()).unwrap().len(), 6);
        assert!(decode_suggestions(br#"{"version":2,"terms":[]}"#).is_err());
    }

    #[test]
    fn large_collection_preserves_repeats_and_partial_status() {
        let tracks: Vec<_> = (0..2500)
            .map(|i| Song {
                id: format!("{:011}", i % 100),
                title: format!("Title {i}"),
                artist: "A".into(),
                album: None,
                duration_ms: Some(50000),
                artwork: None,
            })
            .collect();
        let wire = encode_details(Ok(tracks.clone()), json!({"total":3000,"complete":false}));
        let report = decode_collection_tracks(wire.as_bytes()).unwrap();
        assert_eq!(report.songs, tracks);
        assert_eq!(report.collection["complete"], false);
        assert_eq!(report.collection["total"], 3000);
    }

    #[test]
    fn collection_tracks_have_separate_bounded_wire() {
        let tracks: Vec<_> = (0..100)
            .map(|i| Song {
                id: format!("{i:011}"),
                title: format!("Song {i}"),
                artist: "Artist".into(),
                album: None,
                duration_ms: Some(120_000),
                artwork: None,
            })
            .collect();
        let wire = encode_collection_tracks(Ok(tracks.clone()));
        assert_eq!(
            decode_collection_tracks(wire.as_bytes()).unwrap().songs,
            tracks
        );
        assert!(decode(wire.as_bytes()).is_err());
    }

    #[test]
    fn collection_wire_roundtrip_and_validation() {
        for album in [true, false] {
            let rows = collection_fixture(album);
            assert_eq!(
                decode_collections(encode_collections(Ok(rows.clone())).as_bytes()).unwrap(),
                rows
            );
        }
        assert!(
            CollectionRef::from_json(&json!({"id":"https://bad.test","album":true,"title":"x"}))
                .is_none()
        );
        assert!(decode_collections(b"{\"version\":2,\"collections\":[]}").is_err());
    }

    #[test]
    fn wire_rejects_wrong_types_versions_and_hosts() {
        let bad = json!({"version":1,"songs":[{"kind":"video","id":"AAAAAAAAAAA","title":"x"}]});
        assert!(decode(bad.to_string().as_bytes()).is_err());
        assert!(decode(b"{\"version\":2,\"songs\":[]}").is_err());
        assert!(artwork_url("https://lh3.googleusercontent.com.evil.test/x").is_none());
        assert!(artwork_url("https://lh3.googleusercontent.com@evil.test/x").is_none());
        assert!(artwork_url("http://lh3.googleusercontent.com/x").is_none());
        assert!(artwork_url("https://yt3.ggpht.com/cover").is_some());
        assert!(artwork_url("https://yt3.googleusercontent.com.evil.test/cover").is_none());
        assert_eq!(
            decode(encode(Err(ProviderError::HttpForbidden), None, 0).as_bytes()).unwrap_err(),
            ProviderError::HttpForbidden
        );
    }

    #[cfg(feature = "catalog")]
    #[test]
    fn interactive_cancellation_drops_an_unfinished_provider_future() {
        let cancelled = std::sync::atomic::AtomicBool::new(true);
        let result: Result<()> = collection_runtime().unwrap().block_on(interruptible(
            std::future::pending(),
            &cancelled,
            2,
        ));
        assert_eq!(result, Err(ProviderError::ResolverTimeout));
    }

    #[cfg(feature = "catalog")]
    #[test]
    fn rare_duet_surfaces_without_duplicating_or_displacing_exact_recording() {
        let row = |id: &str, title: &str, artist: &str| Song {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: None,
            duration_ms: Some(200_000),
            artwork: None,
        };
        let terms = search_terms("Wishes BY Talwiinder").to_lowercase();
        assert_eq!(terms, "wishes talwiinder");
        let mut exact = row("aaaaaaaaaaa", "Wishes", "Hasan Raheem, Talwiinder");
        exact.album = Some("Album".into());
        let other = row("bbbbbbbbbbb", "Wishes", "Another Artist");
        let video = row(
            "ccccccccccc",
            "Wishes - Talwiinder (Official Video)",
            "Label",
        );
        let cover = row("ddddddddddd", "Wishes (Talwiinder Cover)", "Channel");
        let tracks = merge_results(&terms, vec![other.clone()], vec![cover, video.clone()], 2);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0], video);
        let tracks = merge_results(
            &terms,
            vec![other, exact.clone()],
            vec![exact.clone(), video],
            20,
        );
        assert_eq!(tracks[0], exact);
        assert_eq!(tracks.len(), 3);
        let alt = row("ffffffffff0", "ভালোবাসা", "Artist");
        let full = (0..20)
            .map(|i| row(&format!("{i:011}"), "Other", "Artist"))
            .collect();
        let tracks = merge_results("bhalobasha", full, vec![alt.clone()], 20);
        assert!(tracks.contains(&alt));
        assert_eq!(tracks.len(), 20);
        assert_eq!(relevance("আলো", &row("eeeeeeeeeee", "আলো", "Artist")), 3);
    }

    #[cfg(feature = "catalog")]
    #[test]
    fn actual_library_model_filters_and_roundtrips() {
        let songs = fixture().unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].artist, "Fixture artist");
        assert_eq!(songs[0].album.as_deref(), Some("Fixture album"));
        assert_eq!(songs[0].duration_ms, Some(180_000));
        let report = decode(encode(Ok(songs.clone()), Some(100), 10).as_bytes()).unwrap();
        assert_eq!(report.songs, songs);
        assert_eq!(report.worker_peak_ws_bytes, Some(100));
    }
}
