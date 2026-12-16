use super::{
    Duration, Entry, Instant, Item, MAX_PLAYLIST_TRACKS, MAX_PLAYLISTS, PlaybackPhase, SavedList,
    Song, State, Studio, catalog, lyrics, mpsc,
};
mod migration {
    include!("migration.rs");
}
mod copied {
    include!("copied.rs");
}
mod providers {
    include!("providers.rs");
}
use providers::{Choice, Provider, Selection};
pub(super) use providers::{random, wait};
use serde::Deserialize;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::{collections::HashMap, io::Read, path::Path};
use veloce::providers::external;

type Outcome<T> = Result<T, &'static str>;
const FILE_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Export {
    playlists: Vec<Source>,
}
#[derive(Deserialize)]
struct Source {
    name: String,
    items: Vec<Row>,
}
#[derive(Deserialize, Clone)]
struct Row {
    track: Option<Track>,
    #[serde(skip)]
    video: Option<String>,
}
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Track {
    track_name: String,
    artist_name: String,
    album_name: Option<String>,
    #[serde(skip)]
    duration_ms: Option<u64>,
}

fn playlist_id(input: &str) -> Option<String> {
    if input.len() > 2048 || input.chars().any(char::is_control) {
        return None;
    }
    let url = reqwest::Url::parse(input.trim()).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(
            url.host_str()?,
            "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com" | "youtu.be"
        )
    {
        return None;
    }
    let mut ids = url.query_pairs().filter(|(k, _)| k == "list");
    let id = ids.next()?.1.into_owned();
    (ids.next().is_none()
        && catalog::collection_id(&id, false)
        && !catalog::artist_id(&id)
        && id.len() >= 10)
        .then_some(id)
}

fn album_id(input: &str) -> Option<String> {
    if input.len() > 2048 || input.chars().any(char::is_control) || input.contains('\\') {
        return None;
    }
    let url = reqwest::Url::parse(input.trim()).ok()?;
    let id = url.path().strip_prefix("/browse/")?.trim_end_matches('/');
    (url.scheme() == "https"
        && url.host_str() == Some("music.youtube.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && id.len() >= 10
        && catalog::collection_id(id, true))
    .then(|| id.to_owned())
}

fn clean(s: &str, limit: usize) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

mod files {
    include!("files.rs");
}
fn parse(text: &str, file_name: &str) -> Outcome<Vec<Source>> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let mut lists = if text.starts_with('{') {
        // An input full of tiny empty objects can allocate a large Vec<Row>
        // despite the byte cap. Literal braces also count conservatively.
        if text.bytes().filter(|b| *b == b'{').take(32_769).count() > 32_768 {
            return Err("Export contains too many entries. Split it by playlist.");
        }
        serde_json::from_str::<Export>(text)
            .map_err(|_| "Choose Playlist1.json from your Spotify account data.")?
            .playlists
    } else if text
        .lines()
        .next()
        .is_some_and(|h| h.contains("Track Name") && h.contains("Artist Name(s)"))
    {
        vec![files::exportify(text, file_name)?]
    } else {
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let first = |line: &str| {
            line.split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .to_owned()
        };
        if !lines
            .next()
            .is_some_and(|s| first(s).eq_ignore_ascii_case("video id"))
        {
            return Err("Choose a YouTube Takeout playlist CSV with a Video ID column.");
        }
        let items = lines
            .take(MAX_PLAYLIST_TRACKS + 1)
            .map(|line| {
                let id = first(line);
                Row {
                    track: None,
                    video: catalog::valid_id(&id).then_some(id),
                }
            })
            .collect();
        vec![Source {
            name: file_name.into(),
            items,
        }]
    };
    lists.retain(|p| !p.items.is_empty());
    if lists.is_empty() {
        return Err("No playlists with tracks in this export.");
    }
    for list in &mut lists {
        list.name = clean(&list.name, 48);
        if list.name.is_empty() {
            list.name = "Imported playlist".into()
        }
    }
    Ok(lists)
}

fn read(path: &Path) -> Outcome<Vec<Source>> {
    let file = std::fs::File::open(path).map_err(|_| "Cannot open this file.")?;
    let mut input = String::new();
    file.take(FILE_LIMIT + 1)
        .read_to_string(&mut input)
        .map_err(|_| "Choose a UTF-8 JSON or CSV file.")?;
    if input.len() as u64 > FILE_LIMIT {
        return Err("Export exceeds 4 MiB. Split it by playlist first.");
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "m3u" | "m3u8" | "txt") {
        let name = clean(
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Song list"),
            48,
        );
        let text = input.trim_start_matches('\u{feff}');
        if ext != "txt" {
            return Ok(vec![files::m3u(text, name)?]);
        }
        return match copied::parse(text, name)? {
            copied::Selection::Songs(list) => Ok(vec![list]),
            _ => Err("Paste Spotify track links in the link field instead."),
        };
    }
    parse(
        &input,
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default(),
    )
}

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .flat_map(char::to_lowercase)
        .collect()
}
fn choose(track: &Track, songs: Vec<Song>) -> Option<Song> {
    let title = key(&track.track_name);
    let artist = key(&track.artist_name);
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    let album = track
        .album_name
        .as_deref()
        .map(key)
        .filter(|a| !a.is_empty());
    let mut matches = songs.into_iter().filter(|song| {
        track
            .duration_ms
            .is_none_or(|a| song.duration_ms.is_some_and(|b| a.abs_diff(b) <= 3500))
            && key(&song.title) == title
            && (key(&song.artist) == artist || song.artist.split(", ").any(|s| key(s) == artist))
            && album
                .as_ref()
                .is_none_or(|a| song.album.as_deref().is_some_and(|b| key(b) == *a))
    });
    let first = matches.next()?;
    matches.all(|s| s.id == first.id).then_some(first)
}
fn item(song: Song) -> Item {
    Item {
        entry: Entry::External(song.id),
        title: song.title,
        subtitle: song.artist,
        artwork: song.artwork,
        duration_ms: song.duration_ms,
    }
}
fn lookup(row: &Row) -> Outcome<Option<Item>> {
    if let Some(track) = &row.track {
        let query = format!("{} {}", track.track_name, track.artist_name);
        if !catalog::valid_query(&query)
            || track.artist_name.trim().is_empty()
            || track.track_name.trim().is_empty()
        {
            return Ok(None);
        }
        let report = external::search_music(&query, false)
            .map_err(|_| "Catalogue unavailable. Try again later.")?;
        return Ok(choose(track, report.songs).map(item));
    }
    let Some(id) = &row.video else {
        return Ok(None);
    };
    let response = lyrics::client()
        .ok_or("Network unavailable.")?
        .get("https://www.youtube.com/oembed")
        .query(&[
            ("url", format!("https://www.youtube.com/watch?v={id}")),
            ("format", "json".into()),
        ])
        .send()
        .map_err(|_| "YouTube unavailable.")?;
    if matches!(response.status().as_u16(), 400 | 401 | 403 | 404) {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err("YouTube unavailable. Try again later.");
    }
    let mut bytes = Vec::new();
    response
        .take(32768)
        .read_to_end(&mut bytes)
        .map_err(|_| "Interrupted response.")?;
    let v: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid recording metadata.")?;
    let title = clean(v["title"].as_str().unwrap_or_default(), 160);
    Ok((!title.is_empty()).then(|| Item {
        entry: Entry::External(id.clone()),
        title,
        subtitle: clean(v["author_name"].as_str().unwrap_or_default(), 160),
        artwork: v["thumbnail_url"].as_str().and_then(catalog::artwork_url),
        duration_ms: None,
    }))
}

enum Loaded {
    Preview(String, providers::SpotifyLink),
    Copied(Vec<Row>),
    Choices(Vec<Choice>),
    Lists(Vec<Source>),
    Public(catalog::CatalogReport),
    Video(Item),
    Manual(Option<Item>),
    One(Option<Item>),
}
#[derive(Default)]
pub(super) struct Import {
    cancelled: Arc<AtomicBool>,
    choices: Vec<Choice>,
    preview: Option<providers::SpotifyLink>,
    migrating: bool,
    copied_ids: Arc<[String]>,
    reading: Option<Arc<AtomicUsize>>,
    lists: Vec<Source>,
    index: usize,
    position: usize,
    items: Vec<Item>,
    positions: Vec<usize>,
    description: String,
    summary: String,
    cursor: usize,
    cache: HashMap<String, Option<usize>>,
    pending: Option<mpsc::Receiver<Outcome<Loaded>>>,
    due: Option<Instant>,
}
impl Drop for Import {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
impl Import {
    fn links(w: &Studio) {
        w.set_spotify_connected(Provider::Spotify.connected());
        w.set_youtube_connected(Provider::YouTube.connected());
        w.set_spotify_configured(Provider::Spotify.configured());
        w.set_youtube_configured(Provider::YouTube.configured());
    }
    fn provider(&mut self, w: &Studio, p: Provider, selection: Option<Selection>) {
        if !p.configured() {
            w.set_transfer_message(if p==Provider::Spotify{
                "Spotify sign-in is unavailable in this build. Public YouTube links and file imports still work."
            }else{"YouTube sign-in is unavailable in this build. Paste a public playlist link instead."}.into());
            return;
        }
        let library = p == Provider::Spotify
            && matches!(
                selection,
                Some(
                    Selection::Likes
                        | Selection::Albums
                        | Selection::Track(_)
                        | Selection::Album(..)
                )
            );
        w.set_transfer_step(2);
        w.set_transfer_message(
            if library {
                "Reading your saved music. If asked, grant read-only library access in your browser."
            } else if p.connected() {
                "Reading your selection…"
            } else if p==Provider::YouTube {
                "Google may restrict this unverified app to testers. If blocked, close this dialog and paste an unlisted or public playlist link."
            }else{"Finish connecting in your browser. This window will update automatically."}
            .into(),
        );
        let stop = self.cancelled.clone();
        self.launch(move || providers::load(p, selection, &stop));
    }
    fn describe_choice(&self, w: &Studio) {
        let choice = &self.choices[self.index];
        w.set_transfer_step(1);
        w.set_transfer_multiple(self.choices.len() > 1);
        w.set_browsing(true);
        w.set_transfer_help(match (&choice.provider,&choice.selection) {
            (Provider::Spotify,Selection::Likes|Selection::Albums)=>"Spotify may request read-only access to saved music. Only the items you select will be matched.",
            (Provider::Spotify,Selection::Track(_)|Selection::Album(..))=>"Only your saved music can be transferred.",
            (Provider::Spotify,_)=>"You can transfer your own Spotify playlists. Only metadata is copied.",
            (Provider::YouTube,Selection::Likes)=>"Includes liked videos from your YouTube account, not just songs. Only public recordings can be matched.",
            (Provider::YouTube,_)=>"Only public recordings can be matched. Private and deleted videos are skipped.",
        }.into());
        let count = choice
            .count
            .map(|n| format!(" • {n} tracks"))
            .unwrap_or_default();
        w.set_transfer_message(
            format!(
                "{} of {}{count}\n{}",
                self.index + 1,
                self.choices.len(),
                choice.name
            )
            .into(),
        );
    }

    fn launch(&mut self, f: impl FnOnce() -> Outcome<Loaded> + Send + 'static) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn read_copied(&mut self, w: &Studio) {
        let progress = Arc::new(AtomicUsize::new(0));
        self.reading = Some(progress.clone());
        let stop = self.cancelled.clone();
        let ids = self.copied_ids.clone();
        w.set_transfer_step(2);
        self.launch(move || providers::batch(&ids, &stop, &progress).map(Loaded::Copied));
    }

    fn describe(&self, w: &Studio) {
        let p = &self.lists[self.index];
        w.set_transfer_message(
            format!(
                "{} of {}    ·    Track count  {}\n{}",
                self.index + 1,
                self.lists.len(),
                p.items.len(),
                p.name
            )
            .into(),
        );
        w.set_transfer_multiple(self.lists.len() > 1);
        w.set_transfer_help(if self.copied_ids.is_empty() {
            "Matching sends track titles and artists or video IDs to YouTube. Review the count before saving.".into()
        } else {
            let n = p.items.iter().filter(|r| r.track.is_some()).count();
            format!("MusicBrainz identified {n} of {} pasted tracks. Check the count against your playlist. Matching uses YouTube.",p.items.len()).into()
        });
        w.set_transfer_step(1);
    }
    fn preview_item(&self, w: &Studio) {
        if let Some(item) = self.items.get(self.cursor) {
            w.set_transfer_message(
                format!(
                    "{}\n{} of {} · {} — {}",
                    self.summary,
                    self.cursor + 1,
                    self.items.len(),
                    clean(&item.title, 44),
                    clean(&item.subtitle, 30)
                )
                .into(),
            );
        } else {
            w.set_transfer_message(self.summary.clone().into());
        }
    }
    fn finish(&mut self, w: &Studio, info: &str) {
        self.due = None;
        w.set_can_finish_transfer(false);
        self.cache.clear();
        let retry = self
            .lists
            .get(self.index)
            .is_some_and(|l| l.items.len() > self.items.len());
        w.set_transfer_retry(retry);
        w.set_transfer_multiple(self.items.len() > 1);
        w.set_transfer_ready(!self.items.is_empty());
        self.cursor = 0;
        self.summary = info.to_owned();
        self.preview_item(w);
        if !retry && self.items.is_empty() {
            *self = Self::default();
            w.set_spotify_preview(false);
            w.set_browsing(false);
            w.set_transfer_step(0);
        } else {
            w.set_transfer_step(3);
        }
    }
    fn missing(&self, start: usize) -> usize {
        let count = self.lists[self.index].items.len();
        (start..count)
            .find(|i| self.positions.binary_search(i).is_err())
            .unwrap_or(count)
    }
    fn review(&mut self, w: &Studio) {
        let list = &self.lists[self.index];
        self.position = self.missing(self.position);
        if self.position == list.items.len() {
            self.progress(w);
            return;
        }
        let row = &list.items[self.position];
        let name = row.track.as_ref().map_or_else(
            || {
                row.video
                    .clone()
                    .or_else(|| {
                        self.copied_ids
                            .get(self.position)
                            .map(|id| format!("spotify:track:{id}"))
                    })
                    .unwrap_or_else(|| "Unavailable entry".into())
            },
            |t| {
                format!(
                    "{} — {}",
                    clean(&t.track_name, 50),
                    clean(&t.artist_name, 40)
                )
            },
        );
        w.set_transfer_step(4);
        w.set_transfer_link("".into());
        w.set_transfer_message(
            format!(
                "Unmatched {} of {} · {name}",
                self.position + 1,
                list.items.len()
            )
            .into(),
        );
    }
    fn progress(&mut self, w: &Studio) {
        let count = self.lists[self.index].items.len();
        self.position = self.missing(self.position);
        // Missing metadata cannot produce a search. Keep its slot for manual resolution.
        while self.position < count {
            let row = &self.lists[self.index].items[self.position];
            if row.video.is_some() || row.track.is_some() {
                break;
            }
            self.position = self.missing(self.position + 1);
        }
        if self.position == count {
            self.finish(
                w,
                &format!(
                    "Matched {} of {count} · {} unresolved",
                    self.items.len(),
                    count - self.items.len()
                ),
            );
        } else {
            w.set_transfer_message(
                format!(
                    "Matching track {} of {count}   ·   {} found",
                    self.position + 1,
                    self.items.len()
                )
                .into(),
            );
            self.due = Some(Instant::now() + Duration::from_millis(650));
        }
    }
    fn identifier(row: &Row) -> String {
        row.track.as_ref().map_or_else(
            || row.video.clone().unwrap_or_default(),
            |t| {
                format!(
                    "{:?}",
                    (&t.artist_name, &t.track_name, &t.album_name, t.duration_ms)
                )
            },
        )
    }
    fn insert_match(&mut self, item: Item) {
        if let Err(at) = self.positions.binary_search(&self.position) {
            self.positions.insert(at, self.position);
            self.items.insert(at, item);
        }
    }
    fn accept(&mut self, w: &Studio, result: Option<Item>) {
        let row = &self.lists[self.index].items[self.position];
        self.cache.insert(
            Self::identifier(row),
            result.as_ref().map(|_| self.position),
        );
        if let Some(item) = result {
            self.insert_match(item)
        }
        w.set_can_finish_transfer(!self.items.is_empty());
        self.position += 1;
        self.progress(w);
    }
}

impl State {
    pub(super) fn transfer(&mut self, w: &Studio, action: i32) {
        let fixture = self.fixture;
        let draft = self
            .library_path
            .as_ref()
            .map(|p| p.with_file_name("transfer.json"));
        let job = &mut self.import;
        if job.pending.is_some() && action != 0 && action != 12 {
            return;
        }
        match action {
            0 => {
                Import::links(w);
                w.set_browsing(false);
                w.set_spotify_preview(false);
                w.set_can_finish_transfer(false);
                *job = Import::default();
                w.set_transfer_message("".into());
                w.set_transfer_link("".into());
                w.set_transfer_step(0);
                w.set_playlist_form(3);
                w.set_transfer_cover(Default::default());
                if let Some((name, links)) = draft.as_deref().and_then(migration::restore) {
                    job.migrating = true;
                    w.set_playlist_name(name.into());
                    w.set_transfer_link(links.into());
                    w.set_transfer_step(6);
                    w.set_transfer_message(migration::GUIDE.into());
                }
            }
            1 | 4 | 6 | 7 | 13 | 15 | 20 | 22 | 23 | 24 if self.downloads.offline => {
                w.set_transfer_message("Turn off Offline Mode to connect or match tracks.".into());
            }
            13 | 14 if w.get_transfer_step() == 3 && w.get_transfer_retry() => {
                job.position = 0;
                if action == 13
                    && !job.copied_ids.is_empty()
                    && job.lists[0].items.iter().any(|r| r.track.is_none())
                {
                    job.read_copied(w);
                } else if action == 13 {
                    w.set_transfer_step(2);
                    job.progress(w);
                } else {
                    job.review(w);
                }
            }
            15 if w.get_transfer_step() == 4 => {
                let Ok(id) = crate::youtube_input::video_id(w.get_transfer_link().trim()) else {
                    w.set_transfer_message("Enter an individual YouTube recording link.".into());
                    return;
                };
                w.set_transfer_message("Checking the selected recording…".into());
                job.launch(move || {
                    lookup(&Row {
                        track: None,
                        video: Some(id),
                    })
                    .map(Loaded::Manual)
                });
            }
            16 if w.get_transfer_step() == 4 => {
                job.position += 1;
                job.review(w);
            }
            17 if w.get_transfer_step() == 4 => {
                job.position = job.lists[job.index].items.len();
                job.progress(w);
            }
            18 | 19 if w.get_transfer_step() == 3 && !job.items.is_empty() => {
                let n = job.items.len();
                job.cursor = (job.cursor + if action == 18 { n - 1 } else { 1 }) % n;
                job.preview_item(w);
            }
            12 if job.position > 0 && !job.items.is_empty() && w.get_transfer_step() == 2 => {
                job.pending = None;
                let n = job.items.len();
                job.finish(
                    w,
                    &format!(
                        "{n} of {} matched · others omitted",
                        job.lists[job.index].items.len()
                    ),
                );
            }
            6 | 7 if !fixture => {
                let p = if action == 6 {
                    Provider::Spotify
                } else {
                    Provider::YouTube
                };
                job.provider(w, p, None);
            }
            8 | 9 if !fixture => {
                let p = if action == 8 {
                    Provider::Spotify
                } else {
                    Provider::YouTube
                };
                p.disconnect();
                Import::links(w);
                w.set_transfer_message(
                    if p.connected() {
                        "Could not remove the saved connection."
                    } else {
                        "Disconnected on this PC. Connect again to choose another account."
                    }
                    .into(),
                );
            }
            22 | 23 if w.get_transfer_step() == 6 && !fixture => {
                let url = if action == 22 {
                    "https://www.tunemymusic.com/transfer/spotify-to-youtube-music"
                } else {
                    "https://soundiiz.com/tutorial/spotify-to-youtube-music"
                };
                if !super::accounts::browser(url) {
                    w.set_transfer_message(
                        "Cannot open the transfer service. Check your default browser.".into(),
                    );
                }
            }
            24 if w.get_transfer_step() == 6 => {
                let ids = match migration::parts(&w.get_transfer_link()) {
                    Ok(ids) => ids,
                    Err(e) => {
                        w.set_transfer_message(e.into());
                        return;
                    }
                };
                let saved = migration::save(draft.as_deref(), &w.get_playlist_name(), &ids);
                w.set_transfer_step(2);
                w.set_transfer_message(
                    if saved {
                        "Reading playlist parts in order…"
                    } else {
                        "Reading playlists. Could not save the draft for restart."
                    }
                    .into(),
                );
                let stop = job.cancelled.clone();
                job.launch(move || migration::read(ids, &stop, fixture).map(Loaded::Public));
            }
            25 if w.get_transfer_step() == 6 => {
                if let Some(p) = draft.as_ref()
                    && p.exists()
                    && std::fs::remove_file(p).is_err()
                {
                    w.set_transfer_message("Could not clear this transfer. Check storage.".into());
                    return;
                }
                *job = Import::default();
                w.set_transfer_step(0);
                w.set_spotify_preview(false);
                w.set_transfer_link("".into());
                w.set_transfer_message("".into());
            }
            26 if w.get_transfer_step() == 6 => {
                w.set_transfer_step(5);
                w.set_transfer_link("".into());
                w.set_transfer_message(
                    "Paste Spotify track links or one Artist - Title per line.".into(),
                );
            }
            21 if w.get_transfer_step() == 0 => {
                w.set_playlist_name("Imported playlist".into());
                w.set_transfer_step(5);
                w.set_transfer_link("".into());
                w.set_transfer_message("Paste Spotify track links or one Artist - Title per line. MusicBrainz checks track links.".into());
            }
            20 | 1
                if w.get_transfer_step() == 5
                    || (action == 1
                        && w.get_transfer_step() == 0
                        && w.get_transfer_link().split_whitespace().nth(1).is_some()
                        && w.get_transfer_link()
                            .split_whitespace()
                            .next()
                            .and_then(providers::address)
                            .is_some()) =>
            {
                if w.get_transfer_step() == 0 {
                    w.set_playlist_name("Imported playlist".into());
                }
                let name = w.get_playlist_name().to_string();
                match copied::parse(&w.get_transfer_link(), name) {
                    Ok(copied::Selection::Links(ids)) if !fixture => {
                        w.set_transfer_link("".into());
                        job.copied_ids = ids.into();
                        job.read_copied(w);
                    }
                    Ok(copied::Selection::Links(_)) => {
                        w.set_transfer_message("Network disabled for fixture.".into())
                    }
                    Ok(copied::Selection::Songs(list)) => {
                        w.set_transfer_link("".into());
                        job.preview = None;
                        w.set_spotify_preview(false);
                        job.lists = vec![list];
                        job.describe(w);
                    }
                    Err(reason) => w.set_transfer_message(reason.into()),
                }
            }
            1 => {
                if !fixture && let Some(addr) = providers::address(w.get_transfer_link().as_str()) {
                    w.set_transfer_step(2);
                    w.set_transfer_message("Reading Spotify link…".into());
                    let stop = job.cancelled.clone();
                    job.launch(move || providers::preview(addr, &stop));
                    return;
                }
                let input = w.get_transfer_link().to_string();
                let input = input.trim();
                let album = album_id(input);
                let mode = if album.is_some() {
                    "album-tracks"
                } else {
                    "playlist-tracks"
                };
                if let Some(id) = album.or_else(|| playlist_id(input)) {
                    w.set_transfer_step(2);
                    w.set_transfer_message("Reading available tracks…".into());
                    job.launch(move || {
                        let report = external::collection_request(mode, &id, fixture)
                            .and_then(|b| catalog::decode_collection_tracks(&b))
                            .map_err(|_| "Could not read collection. Check the link or access.")?;
                        Ok(Loaded::Public(report))
                    });
                } else if !fixture
                    && !input.contains("list=")
                    && let Ok(id) = crate::youtube_input::video_id(input)
                {
                    w.set_transfer_step(2);
                    w.set_transfer_message("Checking recording…".into());
                    job.launch(move || {
                        lookup(&Row {
                            track: None,
                            video: Some(id),
                        })?
                        .map(Loaded::Video)
                        .ok_or("Recording is private or unavailable.")
                    });
                } else {
                    w.set_transfer_message(
                        "Paste a Spotify, YouTube or YouTube Music track, album or playlist link."
                            .into(),
                    );
                }
            }
            10 => {
                if let Some(link) = &job.preview
                    && !super::accounts::browser(&link.url())
                {
                    w.set_transfer_message("Could not open Spotify in your browser.".into());
                }
            }
            4 if job.preview.is_some() => {
                if let Some(link) = job.preview.take() {
                    w.set_spotify_preview(false);
                    job.provider(w, Provider::Spotify, Some(link.selection()));
                }
            }
            2 | 3 if !job.choices.is_empty() => {
                let n = job.choices.len();
                job.index = (job.index + if action == 2 { n - 1 } else { 1 }) % n;
                job.describe_choice(w)
            }
            4 if !job.choices.is_empty() => {
                let choice = job.choices.remove(job.index);
                job.choices.clear();
                job.index = 0;
                w.set_browsing(false);
                job.provider(w, choice.provider, Some(choice.selection));
            }
            2 | 3 if !job.lists.is_empty() => {
                let n = job.lists.len();
                job.index = (job.index + if action == 2 { n - 1 } else { 1 }) % n;
                job.describe(w);
            }
            4 if !job.lists.is_empty() => {
                let p = &job.lists[job.index];
                if p.items.len() > MAX_PLAYLIST_TRACKS {
                    w.set_transfer_message(
                        "Too many tracks. Split this playlist before importing.".into(),
                    );
                    return;
                }
                w.set_playlist_name(p.name.clone().into());
                w.set_transfer_step(2);
                job.progress(w);
            }
            5 | 27 if !job.items.is_empty() && w.get_transfer_step() == 3 => {
                let stem = clean(w.get_playlist_name().as_str(), 48);
                if stem.is_empty() {
                    w.set_transfer_message("Enter a playlist name.".into());
                    return;
                }
                if self.playlists.len() >= MAX_PLAYLISTS {
                    w.set_transfer_message("Playlist limit reached.".into());
                    return;
                }
                let mut name = stem.clone();
                let mut i = 2;
                while self
                    .playlists
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&name))
                {
                    name = format!("{stem} ({i})");
                    i += 1;
                }
                self.playlists.push(SavedList {
                    name,
                    description: job.description.clone(),
                    cover: None,
                    items: std::mem::take(&mut job.items),
                });
                if self.save_library().is_err() {
                    self.import.items = self.playlists.pop().unwrap().items;
                    w.set_transfer_message("Cannot save library. Check storage and retry.".into());
                    return;
                }
                if self.import.migrating
                    && let Some(p) = draft
                {
                    let _ = std::fs::remove_file(p);
                }
                self.import = Import::default();
                self.cloud.changed();
                w.set_playlist_form(0);
                if let Some(g) = self.local_group(self.playlists.len() - 1) {
                    self.open_group(w, g);
                    if action == 27 {
                        let items = self.library_view(7);
                        self.play_items(w, items, false);
                    }
                }
            }
            _ => {}
        }
    }
    pub(super) fn start_export(&mut self, w: &Studio, path: std::path::PathBuf) {
        if w.get_playlist_form() != 3 || w.get_transfer_step() != 0 {
            return;
        }
        w.set_transfer_step(2);
        w.set_transfer_message("Reading your export…".into());
        self.import.launch(move || read(&path).map(Loaded::Lists));
    }
    pub(super) fn poll_import(&mut self, w: &Studio) {
        let job = &mut self.import;
        if w.get_playlist_form() != 3 {
            if !w.get_transfer_link().is_empty() {
                w.set_transfer_link("".into());
            }
            if job.pending.is_some()
                || job.preview.is_some()
                || !job.choices.is_empty()
                || !job.lists.is_empty()
                || !job.items.is_empty()
            {
                *job = Import::default()
            }
            return;
        }
        if w.get_transfer_step() == 3
            && w.get_transfer_cover().size().width == 0
            && !self.fixture
            && !self.downloads.offline
            && let Some(first) = job.items.first()
            && let Some(cover) = self.artwork.get(super::cover_key(first), 96)
        {
            w.set_transfer_cover(cover);
        }
        if self.downloads.offline
            && w.get_transfer_step() == 2
            && (job.pending.is_some() || job.due.is_some())
        {
            *job = Import::default();
            w.set_transfer_step(0);
            w.set_transfer_message("Import stopped in Offline Mode.".into());
            return;
        }
        if let Some(progress) = &job.reading {
            let done = progress.load(Ordering::Relaxed);
            let msg = format!(
                "Identifying songs with MusicBrainz · {done} of {}",
                job.copied_ids.len()
            );
            if w.get_transfer_message().as_str() != msg {
                w.set_transfer_message(msg.into());
            }
        }
        if let Some(rx) = &job.pending {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Import interrupted."),
            };
            job.pending = None;
            job.reading = None;
            if !matches!(result, Ok(Loaded::One(_))) {
                Import::links(w);
            }
            match result {
                Ok(Loaded::Copied(items)) => {
                    job.preview = None;
                    w.set_spotify_preview(false);
                    if job.lists.is_empty() {
                        job.lists.push(Source {
                            name: w.get_playlist_name().to_string(),
                            items,
                        });
                        job.describe(w);
                    } else {
                        for (prior, new) in job.lists[0].items.iter_mut().zip(items) {
                            if prior.track.is_none() {
                                *prior = new;
                            }
                        }
                        job.progress(w);
                    }
                }
                Ok(Loaded::Preview(title, link)) if link.playlist() => {
                    job.preview = Some(link);
                    w.set_playlist_name(clean(&title, 48).into());
                    w.set_spotify_preview(true);
                    w.set_transfer_link("".into());
                    job.migrating = true;
                    w.set_transfer_step(6);
                    let path = self
                        .library_path
                        .as_ref()
                        .map(|p| p.with_file_name("transfer.json"));
                    let saved = migration::save(path.as_deref(), &w.get_playlist_name(), &[]);
                    w.set_transfer_message(if saved {migration::GUIDE}else{"Draft unavailable after restart. Connect Spotify and YouTube Music in the browser, then paste unlisted or public links in order."}.into());
                }
                Ok(Loaded::Preview(title, link)) => {
                    job.preview = Some(link);
                    w.set_spotify_preview(true);
                    w.set_transfer_multiple(false);
                    w.set_transfer_step(1);
                    w.set_transfer_message(title.into());
                    w.set_transfer_help(if Provider::Spotify.configured() {
                        "Continue with Spotify to read your own playlists or saved music. Review tracks before matching."
                    }else{
                        "Link preview only. Library transfers require an approved Spotify app. You can still open this link in Spotify."
                    }.into());
                }
                Ok(Loaded::Choices(choices)) => {
                    job.choices = choices;
                    job.index = 0;
                    job.describe_choice(w)
                }
                Ok(Loaded::Lists(lists)) => {
                    job.index = 0;
                    job.position = 0;
                    job.lists = lists;
                    job.describe(w)
                }
                Ok(Loaded::Public(report)) => {
                    let meta = report.collection;
                    let total = meta["total"].as_u64();
                    let count = report.songs.len();
                    if count == 0 || count > MAX_PLAYLIST_TRACKS {
                        job.finish(w, "No available tracks. Check access.");
                        return;
                    }
                    let title = clean(meta["title"].as_str().unwrap_or("YouTube playlist"), 48);
                    if !job.migrating || w.get_transfer_link().split_whitespace().count() == 1 {
                        w.set_playlist_name(title.into());
                    }
                    job.description = clean(meta["description"].as_str().unwrap_or_default(), 256);
                    job.items = report.songs.into_iter().map(item).collect();
                    if let Some(art) = meta["artwork"].as_str().and_then(catalog::artwork_url) {
                        job.items[0].artwork = Some(art);
                    }
                    let summary = match total {
                        Some(n) if n != count as u64 => {
                            format!("Partial list · {count} available · {n} reported")
                        }
                        _ if meta["complete"] != true => {
                            format!("Partial list · {count} available · more may exist")
                        }
                        None => format!("{count} available · source total unknown"),
                        _ => format!("{count} tracks available"),
                    };
                    job.finish(w, &summary);
                }
                Ok(Loaded::Video(row)) => {
                    w.set_playlist_name(clean(&row.title, 48).into());
                    job.items.push(row);
                    job.finish(w, "YouTube · 1 recording");
                }
                Ok(Loaded::Manual(Some(row))) => {
                    job.insert_match(row);
                    job.position += 1;
                    job.review(w);
                }
                Ok(Loaded::Manual(None)) => {
                    w.set_transfer_message("Unavailable. Try another recording or skip.".into())
                }
                Ok(Loaded::One(found)) => job.accept(w, found),
                Err(e)
                    if job.migrating
                        && w.get_transfer_step() == 2
                        && job.copied_ids.is_empty()
                        && job.lists.is_empty() =>
                {
                    w.set_transfer_step(6);
                    w.set_transfer_message(e.into());
                }
                Err(e) if !job.copied_ids.is_empty() && job.lists.is_empty() => {
                    job.copied_ids = Default::default();
                    w.set_transfer_step(5);
                    w.set_transfer_message(e.into());
                }
                Err(e) => {
                    let info = if job.items.is_empty() {
                        e.into()
                    } else {
                        format!("{e} Save {} matches so far?", job.items.len())
                    };
                    job.finish(w, &info);
                }
            }
        }
        if job.due.is_none_or(|due| Instant::now() < due)
            || self.search.is_some()
            || self.remote_job.is_some()
            || matches!(
                self.snapshot.as_ref().map(|s| &s.phase),
                Some(PlaybackPhase::Opening | PlaybackPhase::Recovering)
            )
        {
            return;
        }
        job.due = None;
        let row = &job.lists[job.index].items[job.position];
        if let Some(hit) = job.cache.get(&Import::identifier(row)) {
            job.accept(
                w,
                hit.and_then(|i| job.positions.binary_search(&i).ok())
                    .map(|at| job.items[at].clone()),
            );
        } else {
            let row = row.clone();
            job.launch(move || lookup(&row).map(Loaded::One));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_reinserts_at_original_positions() {
        let mut job = Import::default();
        for i in [1, 4, 0, 3, 2, 1] {
            job.position = i;
            job.insert_match(Entry::External(format!("{i:011}")).into());
        }
        assert_eq!(job.positions, [0, 1, 2, 3, 4]);
        for (i, item) in job.items.iter().enumerate() {
            assert!(item.entry == Entry::External(format!("{i:011}")));
        }
        assert_eq!(
            album_id("https://music.youtube.com/browse/MPREb_O2gXCdCVGsZ?si=abc").as_deref(),
            Some("MPREb_O2gXCdCVGsZ")
        );
        assert!(album_id("https://music.youtube.com.test/browse/MPREb_O2gXCdCVGsZ").is_none());
    }
    #[test]
    fn only_youtube_list_ids() {
        let id = "PL0123456789";
        assert_eq!(
            playlist_id(&format!(
                "https://music.youtube.com/watch?v=example&list={id}&si=x"
            ))
            .as_deref(),
            Some(id)
        );
        for bad in [
            "https://youtube.com.example.org/playlist?list=PL0123456789",
            "https://youtube.com/playlist?list=PL0123456789&list=PL9876543210",
            "https://youtube.com/playlist?list=PL0123456789%2f",
        ] {
            assert!(playlist_id(bad).is_none())
        }
    }
    #[test]
    fn duration_rejects_different_recordings() {
        let t = Track {
            track_name: "Track".into(),
            artist_name: "Artist".into(),
            album_name: None,
            duration_ms: Some(95000),
        };
        let song = |ms| Song {
            id: "0123456789a".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            album: None,
            duration_ms: Some(ms),
            artwork: None,
        };
        assert!(choose(&t, vec![song(150000)]).is_none());
        assert!(choose(&t, vec![song(95100)]).is_some());
        let mut other = song(95001);
        other.id = "abcdefghijk".into();
        assert!(choose(&t, vec![song(95000), other]).is_none());
        let mut remix = song(95000);
        remix.album = Some("Remixes".into());
        assert!(
            choose(
                &Track {
                    album_name: Some("Original".into()),
                    ..t
                },
                vec![remix]
            )
            .is_none()
        );
    }
    #[test]
    fn exports_preserve_order_and_avoid_wrong_versions() {
        let lists=parse(r#"{"playlists":[{"name":"আমার গান","items":[{"track":{"trackName":"Wishes","artistName":"Talwiinder","albumName":"Wishes"}},{"episode":{}}]}]}"#,"unused").unwrap();
        let track = lists[0].items[0].track.as_ref().unwrap();
        let song = |title: &str, artist: &str| Song {
            id: "0123456789a".into(),
            title: title.into(),
            artist: artist.into(),
            album: Some("Wishes".into()),
            duration_ms: None,
            artwork: None,
        };
        assert!(
            choose(
                track,
                vec![song("Wishes (Live)", "Talwiinder"), song("Wishes", "Other")]
            )
            .is_none()
        );
        assert!(choose(track, vec![song("Wishes", "Hasan Raheem, Talwiinder")]).is_some());
        assert!(lists[0].items[1].track.is_none());
        let csv = parse(
            "\u{feff}Video ID,Time Added\r\n\"0123456789a\",date\r\nbad,date\r\n0123456789a,date",
            "Test",
        )
        .unwrap();
        assert!(parse(&"{".repeat(32_769), "unused").is_err());
        assert_eq!(csv[0].items.len(), 3);
        assert!(csv[0].items[1].video.is_none());
        assert_eq!(csv[0].items[0].video, csv[0].items[2].video);
    }
}
