use super::{
    ComponentHandle, Duration, Entry, Item, ModelRc, PathBuf, SharedString, State, Studio,
    VecModel, mpsc,
    timeline::{Timeline, matches},
};
use std::io::Read;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
mod captions {
    include!("captions.rs");
}
use std::time::Instant;

pub(super) fn client() -> Option<&'static reqwest::blocking::Client> {
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    // A signed timedtext URL must never leave the validated endpoint.
                    if attempt.previous().first().is_some_and(|u| {
                        u.path() == "/api/timedtext"
                            || u.path().starts_with("/v1/")
                            || u.path() == "/oembed"
                            || u.host_str() == Some("lrclib.net")
                    }) || attempt.previous().len() >= 10
                    {
                        attempt.stop()
                    } else {
                        attempt.follow()
                    }
                }))
                .user_agent(concat!(
                    "Sondle/",
                    env!("CARGO_PKG_VERSION"),
                    " (https://github.com/anurag-05-cmd/sondle)"
                ))
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(15))
                .build()
                .ok()
        })
        .as_ref()
}

const MAX: u64 = 256 * 1024;
type Lookup = Result<(Timeline, &'static str), &'static str>;
fn read(reader: impl Read) -> Result<String, &'static str> {
    let mut text = String::new();
    reader
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Could not read UTF-8 text")?;
    if text.len() as u64 > MAX {
        return Err("Lyrics exceed 256 KB");
    }
    Ok(text)
}
fn lookup(item: Item, album: String, duration: u64, cancelled: &AtomicBool) -> Lookup {
    if let Entry::File(path) = &item.entry {
        for (ext, label) in [("lrc", "Local LRC"), ("lyrics.txt", "Local text")] {
            let filename = PathBuf::from(path).with_extension(ext);
            if let Ok(file) = std::fs::File::open(filename) {
                let t = Timeline::parse(&read(file)?);
                if !t.lines.is_empty() {
                    return Ok((t, label));
                }
            }
        }
        return Err("Add a matching .lrc or .lyrics.txt beside this file");
    }
    if cancelled.load(Ordering::Acquire) {
        return Err("Lookup cancelled");
    }
    recording_lookup(&item, &album, cancelled, |candidate| {
        lrclib(candidate, &album, duration)
    })
}

fn with_captions(
    primary: Lookup,
    entry: &Entry,
    cancelled: &AtomicBool,
    fetch: impl FnOnce(&str) -> Lookup,
) -> Lookup {
    if let Entry::External(id) = entry
        && !cancelled.load(Ordering::Acquire)
        && primary
            .as_ref()
            .ok()
            .is_none_or(|(t, _)| t.lines.is_empty())
    {
        return fetch(id);
    }
    primary
}

const NO_RECORDING: &str = "No exact LRCLIB match";

// Catalog song credits are joined with ", ". Some provider records index
// only the lead performer. Never relax the album, version or duration checks.
fn recording_lookup(
    item: &Item,
    album: &str,
    cancelled: &AtomicBool,
    mut get: impl FnMut(&Item) -> Lookup,
) -> Lookup {
    let first = get(item);
    if !matches!(first, Err(NO_RECORDING))
        || cancelled.load(Ordering::Acquire)
        || !matches!(item.entry, Entry::External(_))
        || album.trim().is_empty()
        || matches(album, "Unknown")
    {
        return first;
    }
    let Some((lead, others)) = item.subtitle.split_once(", ") else {
        return first;
    };
    if lead.trim().is_empty() || others.trim().is_empty() {
        return first;
    }
    let mut candidate = item.clone();
    candidate.subtitle = lead.trim().into();
    get(&candidate)
}

fn lrclib(item: &Item, album: &str, duration: u64) -> Lookup {
    if item.subtitle.is_empty() || item.title.is_empty() || !(500..=3_600_000).contains(&duration) {
        return Err("Missing artist, title or duration");
    }
    let mut url =
        reqwest::Url::parse("https://lrclib.net/api/get").map_err(|_| "Invalid provider")?;
    url.query_pairs_mut()
        .append_pair("track_name", &item.title)
        .append_pair("artist_name", &item.subtitle)
        .append_pair("duration", &((duration + 500) / 1000).to_string());
    if !album.trim().is_empty() {
        url.query_pairs_mut().append_pair("album_name", album);
    }
    static RETRY: Mutex<Option<Instant>> = Mutex::new(None);
    if RETRY
        .lock()
        .map_err(|_| "Provider unavailable")?
        .is_some_and(|at| at > Instant::now())
    {
        return Err("LRCLIB busy. Try later.");
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if let Ok(mut guard) = LAST.lock() {
        if let Some(at) = *guard {
            std::thread::sleep(Duration::from_millis(250).saturating_sub(at.elapsed()));
        }
        *guard = Some(Instant::now());
    }
    let response = client()
        .ok_or("Network unavailable")?
        .get(url)
        .timeout(Duration::from_secs(5))
        .send()
        .map_err(|_| "Offline or timed out")?;
    if matches!(response.status().as_u16(), 429 | 503) {
        let seconds = response
            .headers()
            .get("Retry-After")
            .and_then(|x| x.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        let jitter = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_millis()
            % 300;
        let delay = Duration::from_secs(seconds.max(1))
            .saturating_add(Duration::from_millis(jitter.into()));
        *RETRY.lock().map_err(|_| "Provider unavailable")? = Instant::now()
            .checked_add(delay)
            .or_else(|| Instant::now().checked_add(Duration::from_secs(86400)));
        return Err("LRCLIB busy. Try later.");
    }
    if response.status().as_u16() == 404 {
        return Err(NO_RECORDING);
    }
    if !response.status().is_success() {
        return Err("LRCLIB unavailable");
    }
    parse_lrclib(&read(response)?, item, album, duration)
}

fn parse_lrclib(body: &str, item: &Item, album: &str, duration: u64) -> Lookup {
    let missing = NO_RECORDING;
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| missing)?;
    if !matches(&item.title, v["trackName"].as_str().unwrap_or_default())
        || !matches(&item.subtitle, v["artistName"].as_str().unwrap_or_default())
        || (!album.trim().is_empty()
            && !matches(album, v["albumName"].as_str().unwrap_or_default()))
        || v["duration"]
            .as_f64()
            .is_none_or(|n| (n * 1000.0 - duration as f64).abs() > 1800.0)
    {
        return Err(missing);
    }
    if v["instrumental"] == true {
        return Ok((Timeline::parse("Instrumental"), "LRCLIB"));
    }
    let mut timeline = Timeline::parse(v["syncedLyrics"].as_str().unwrap_or_default());
    if timeline.lines.is_empty() {
        timeline = Timeline::parse(v["plainLyrics"].as_str().unwrap_or_default());
    }
    if v["hasWordSync"] == true
        && let Some(doc) = v["lyricsfile"].as_str()
    {
        timeline.attach_word_times(doc);
    }
    Ok((timeline, "LRCLIB"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Lyrics,
    Prefetch,
    English,
    Captions,
}

struct Job {
    entry: Entry,
    rx: mpsc::Receiver<Lookup>,
    cancelled: Arc<AtomicBool>,
    mode: Mode,
    ms: u64,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Panel {
    entry: Option<Entry>,
    job: Option<Job>,
    timeline: Timeline,
    english: Option<Timeline>,
    english_selected: bool,
    original_source: &'static str,
    offset: i32,
    offsets: Vec<(String, i32)>,
    start: usize,
    manual: bool,
    due: Option<Mode>,
    cached: std::collections::VecDeque<(Entry, Timeline, &'static str, u64)>,
    prefetched: Option<Entry>,
    duration: u64,
    offline: bool,
    displayed: bool,
    last_word: Option<(i32, usize)>,
}

fn key(entry: &Entry) -> String {
    use sha2::{Digest, Sha256};
    let (tag, value): (u8, &[u8]) = match entry {
        Entry::File(p) => (0, p.as_encoded_bytes()),
        Entry::External(id) => (1, id.as_bytes()),
        Entry::Http(url) => (2, url.as_bytes()),
    };
    format!(
        "{:x}",
        Sha256::new()
            .chain_update([tag])
            .chain_update(value)
            .finalize()
    )
}
impl Panel {
    pub(super) fn load_preferences(&mut self, v: &serde_json::Value) {
        self.offsets = v["lyric_offsets"]
            .as_array()
            .into_iter()
            .flatten()
            .take(512)
            .filter_map(|value| {
                let id = value.get(0)?.as_str()?;
                let n = value.get(1)?.as_i64()?;
                (id.len() == 64
                    && id.bytes().all(|c| c.is_ascii_hexdigit())
                    && (-10000..=10000).contains(&n))
                .then(|| (id.to_owned(), n as i32))
            })
            .collect();
    }
    pub(super) fn save_preferences(&self, v: &mut serde_json::Value) {
        v["lyric_offsets"] = serde_json::json!(self.offsets);
    }
    fn adjust(&mut self, delta: i32) {
        let Some(entry) = &self.entry else { return };
        self.offset = if delta == 0 {
            0
        } else {
            (self.offset + delta).clamp(-10000, 10000)
        };
        let id = key(entry);
        self.offsets.retain(|(k, _)| *k != id);
        if self.offset != 0 {
            self.offsets.insert(0, (id, self.offset));
            self.offsets.truncate(512);
        }
    }
    fn cache(&mut self, entry: Entry, mut t: Timeline, label: &'static str, ms: u64) {
        if t.lines.is_empty() || !matches!(label, "LRCLIB" | "Local LRC" | "Local text") {
            return;
        }
        if t.alternate {
            t.toggle()
        }
        self.cached.retain(|c| c.0 != entry);
        self.cached.push_front((entry, t, label, ms));
        self.cached.truncate(3);
    }
    fn change(&mut self, entry: Option<&Entry>, ms: u64, ui: &Studio) {
        if let Some(job) = &mut self.job {
            if job.mode == Mode::Prefetch
                && Some(&job.entry) == entry
                && (ms == 0 || job.ms == 0 || job.ms.abs_diff(ms) <= 1800)
                && !job.cancelled.load(Ordering::Acquire)
            {
                job.mode = Mode::Lyrics;
            } else {
                job.cancelled.store(true, Ordering::Release);
            }
        }
        if self.english_selected
            && let Some(original) = self.english.take()
        {
            self.timeline = original;
        }
        let old = std::mem::take(&mut self.timeline);
        if let Some(prev) = self.entry.take() {
            self.cache(prev, old, self.original_source, self.duration)
        }
        self.entry = entry.cloned();
        self.original_source = "";
        self.english = None;
        self.english_selected = false;
        self.manual = false;
        self.start = 0;
        self.duration = ms;
        self.prefetched = None;
        self.displayed = false;
        self.due = None;
        self.offset = entry
            .map(key)
            .and_then(|id| self.offsets.iter().find(|(k, _)| k == &id))
            .map_or(0, |r| r.1);
        ui.set_lyric_status("Choose a song first".into());
        if let Some(e) = entry {
            if let Some(i) = self
                .cached
                .iter()
                .position(|c| c.0 == *e && (ms == 0 || c.3 == 0 || c.3.abs_diff(ms) <= 1800))
                && let Some((_, t, label, _)) = self.cached.remove(i)
            {
                self.timeline = t;
                self.original_source = label;
                ui.set_lyric_status(label.into());
            } else {
                self.due = Some(Mode::Lyrics);
                ui.set_lyric_status("Loading lyrics…".into());
            }
        }
    }
    fn publish(&mut self, ui: &Studio, now: u64, reset: bool) {
        if !ui.get_show_lyrics() {
            self.displayed = false;
            return;
        }
        let t = &self.timeline;
        let switch = if self.english_selected || t.alternate {
            "Show original"
        } else if t.has_alternate() {
            if t.english {
                "Show English"
            } else {
                "Show alternate"
            }
        } else if self.english.is_some() {
            "Show English"
        } else if matches!(self.entry, Some(Entry::External(_))) && !self.offline {
            if t.lines.is_empty() {
                "Try captions"
            } else {
                "Find English"
            }
        } else {
            ""
        };
        ui.set_lyric_switch(switch.into());
        let active = t.active(now, self.offset);
        const WINDOW: usize = 96;
        let before = self.start;
        if !self.manual {
            let i = active.max(0) as usize;
            if i < self.start || i >= self.start + WINDOW - 4 {
                self.start = i.saturating_sub(8);
            }
        }
        if reset || !self.displayed || before != self.start {
            let end = t.lines.len().min(self.start + WINDOW);
            let range = self.start.min(end)..end;
            let lines: Vec<SharedString> = range
                .clone()
                .map(|i| t.lines[i].1.as_str().into())
                .collect();
            ui.set_verse(ModelRc::new(VecModel::from(lines)));
            ui.set_stanzas(ModelRc::new(VecModel::from(
                range.map(|i| t.stanza(i)).collect::<Vec<_>>(),
            )));
            ui.set_verse_previous(self.start > 0);
            ui.set_verse_more(end < t.lines.len());
            ui.set_verse_revision(ui.get_verse_revision().wrapping_add(1));
            self.displayed = true;
            self.last_word = None;
            ui.set_cue_word("".into());
        }
        ui.set_active_line(active - self.start as i32);
        ui.set_lyric_offset(self.offset);
        ui.set_timed(t.synced);
        ui.set_following(!self.manual);
        let word = t.word(active, now, self.offset);
        let id = word.map(|parts| (active, parts.0.len()));
        if id != self.last_word {
            let (before, word, after) = word.unwrap_or_default();
            ui.set_cue_before(before.into());
            ui.set_cue_word(word.into());
            ui.set_cue_after(after.into());
            self.last_word = id;
        }
    }

    fn launch(&mut self, item: Item, album: String, ms: u64, mode: Mode) {
        let (tx, rx) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            entry: item.entry.clone(),
            rx,
            cancelled: cancelled.clone(),
            mode,
            ms,
        });
        std::thread::spawn(move || {
            let result = if matches!(mode, Mode::English | Mode::Captions)
                && let Entry::External(id) = &item.entry
            {
                with_captions(Err(NO_RECORDING), &item.entry, &cancelled, |_| {
                    captions::lookup(id, ms, &cancelled, mode == Mode::English)
                })
            } else {
                lookup(item, album, ms, &cancelled)
            };
            if !cancelled.load(Ordering::Acquire) {
                let _ = tx.send(result);
            }
        });
    }

    fn receive(&mut self, ui: &Studio) {
        let Some(job) = &self.job else { return };
        let result = match job.rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Lyrics unavailable"),
        };
        let Some(job) = self.job.take() else { return };
        if job.cancelled.load(Ordering::Acquire) {
            return;
        }
        if job.mode == Mode::Prefetch {
            if let Ok((t, source)) = result {
                self.cache(job.entry.clone(), t, source, job.ms);
            }
            return;
        }
        if self.entry.as_ref() != Some(&job.entry) {
            return;
        }
        self.due = None;
        match result {
            Ok((t, source)) if !t.lines.is_empty() => {
                if job.mode == Mode::English {
                    self.english = Some(std::mem::replace(&mut self.timeline, t));
                    self.english_selected = true;
                } else {
                    self.english = None;
                    self.english_selected = false;
                    self.original_source = source;
                    self.timeline = t;
                }
                self.displayed = false;
                self.start = 0;
                self.manual = false;
                ui.set_lyric_status(source.into());
            }
            Ok(_) => ui.set_lyric_status("No lyrics found".into()),
            Err(e) => ui.set_lyric_status(e.into()),
        }
    }
}
impl State {
    pub(super) fn lyric_action(&mut self, ui: &Studio, action: i32) {
        let now = self.position_ms();
        let p = &mut self.lyrics;
        match action {
            -1 => {
                ui.set_show_lyrics(!ui.get_show_lyrics());
                if !ui.get_show_lyrics() {
                    ui.window().set_fullscreen(false);
                    ui.set_wide_lyrics(false);
                    p.displayed = false;
                    p.manual = false;
                    ui.set_verse(ModelRc::default());
                    return;
                }
            }
            -2 => {
                ui.set_wide_lyrics(!ui.get_wide_lyrics());
                ui.window().set_fullscreen(ui.get_wide_lyrics());
            }
            -3 => p.due = Some(Mode::Lyrics),
            -4 | -5 | -10 => p.adjust(match action {
                -4 => -100,
                -5 => 100,
                _ => 0,
            }),
            -6 => {
                p.manual = true;
                p.start = p.start.saturating_sub(88);
            }
            -7 => {
                p.manual = true;
                p.start = (p.start + 88).min(p.timeline.lines.len().saturating_sub(1));
            }
            -8 => p.manual = false,
            -11 => {
                p.manual = true;
                ui.set_following(false);
                return;
            }
            -9 => {
                if let Some(other) = &mut p.english {
                    std::mem::swap(&mut p.timeline, other);
                    p.english_selected = !p.english_selected;
                    ui.set_lyric_status(
                        if p.english_selected {
                            "English • YouTube captions"
                        } else {
                            p.original_source
                        }
                        .into(),
                    );
                } else if p.timeline.has_alternate() {
                    p.timeline.toggle()
                } else if matches!(p.entry, Some(Entry::External(_))) && !p.offline {
                    p.due = Some(if p.timeline.lines.is_empty() {
                        Mode::Captions
                    } else {
                        Mode::English
                    });
                }
                p.start = 0;
                p.manual = false;
            }
            i if i >= 0 => {
                if let Some(time) = p.timeline.seek(i + p.start as i32, p.offset) {
                    p.manual = false;
                    self.seek_to(time);
                    self.tick_lyrics(ui);
                }
                return;
            }
            _ => return,
        }
        if p.due.is_some()
            && let Some(job) = &p.job
            && job.mode == Mode::Prefetch
        {
            job.cancelled.store(true, Ordering::Release);
        }
        p.publish(ui, now, matches!(action, -6 | -7 | -9));
        if matches!(action, -4 | -5 | -10) && self.save_library().is_err() {
            self.notice(ui, "Timing saved only for this session.")
        }
        self.tick_lyrics(ui);
    }

    pub(super) fn tick_lyrics(&mut self, ui: &Studio) {
        let current = self.list.current.as_ref();
        let duration = self.duration().unwrap_or_default();
        let now = self.position_ms();
        let p = &mut self.lyrics;
        let entry = current.map(|i| &i.entry);
        let offline = self.downloads.offline || self.fixture;
        if offline != p.offline {
            if offline
                && let Some(job) = &p.job
                && !matches!(job.entry, Entry::File(_))
            {
                job.cancelled.store(true, Ordering::Release);
            }
            p.offline = offline;
            p.prefetched = None;
            if p.timeline.lines.is_empty() {
                p.due = Some(Mode::Lyrics)
            }
        }
        if entry != p.entry.as_ref()
            || (duration > 0
                && p.duration > 0
                && duration.abs_diff(p.duration) > 1800
                && matches!(entry, Some(Entry::External(_))))
        {
            p.change(entry, duration, ui);
        } else if p.duration == 0 && duration > 0 {
            p.duration = duration;
            if p.timeline.lines.is_empty() && matches!(entry, Some(Entry::External(_))) {
                p.due = Some(Mode::Lyrics)
            }
        }
        if let Some(j) = &p.job
            && j.mode == Mode::Prefetch
            && Some(&j.entry) != self.list.upcoming.front().map(|i| &i.entry)
        {
            j.cancelled.store(true, Ordering::Release)
        }
        p.receive(ui);
        p.publish(ui, now, false);
        if p.job.is_some() {
            return;
        }
        let Some(item) = current else { return };
        let (target, mode, ms) = if let Some(mode) = p.due.take() {
            if !matches!(item.entry, Entry::File(_)) && offline {
                ui.set_lyric_status("Offline · no cached lyrics".into());
                return;
            }
            if matches!(item.entry, Entry::Http(_)) {
                ui.set_lyric_status("No recording metadata for this stream".into());
                return;
            }
            if mode == Mode::Lyrics && matches!(item.entry, Entry::External(_)) && duration == 0 {
                ui.set_lyric_status("Waiting for track duration".into());
                return;
            }
            ui.set_lyric_status(
                if mode == Mode::English || mode == Mode::Captions {
                    "Checking captions…"
                } else {
                    "Loading lyrics…"
                }
                .into(),
            );
            (item, mode, duration)
        } else {
            let Some(next) = self.list.upcoming.front() else {
                return;
            };
            if self.search.is_some()
                || self.remote_job.is_some()
                || now < 3000
                || !self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| matches!(s.phase, super::PlaybackPhase::Playing))
                || next.entry == item.entry
                || Some(&next.entry) == p.prefetched.as_ref()
                || p.cached.iter().any(|c| c.0 == next.entry)
                || matches!(next.entry, Entry::Http(_))
                || matches!(next.entry, Entry::External(_))
                    && (offline || next.duration_ms.is_none())
            {
                return;
            }
            p.prefetched = Some(next.entry.clone());
            (next, Mode::Prefetch, next.duration_ms.unwrap_or_default())
        };
        let album = self
            .known
            .iter()
            .find(|r| r.item.entry == target.entry)
            .map(|r| r.album.as_str())
            .filter(|s| *s != "Unknown")
            .unwrap_or_default();
        p.launch(target.clone(), album.to_owned(), ms, mode);
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
    #[test]
    fn offsets_are_per_recording_and_never_save_paths() {
        let mut p = Panel {
            entry: Some(Entry::File("private.wav".into())),
            ..Default::default()
        };
        p.adjust(-100);
        let mut document = serde_json::json!({});
        p.save_preferences(&mut document);
        assert!(!document.to_string().contains("private"));
        let mut loaded = Panel::default();
        loaded.load_preferences(&document);
        assert_eq!(loaded.offsets, p.offsets);
        p.adjust(0);
        assert!(p.offsets.is_empty());
    }
    #[test]
    fn exact_match_without_album_and_version_guard() {
        let mut item = Item::from(Entry::External("aaaaaaaaaaa".into()));
        item.title = "Test".into();
        item.subtitle = "Artist".into();
        let body = r#"{"trackName":"Test","artistName":"Artist","albumName":"Album","duration":122,"plainLyrics":"Line"}"#;
        let (timeline, label) = parse_lrclib(body, &item, "", 122000).unwrap();
        assert_eq!(label, "LRCLIB");
        assert!(!timeline.synced);
        assert_eq!(timeline.lines[0].1, "Line");
        assert!(parse_lrclib(body, &item, "Other", 122000).is_err());
        assert!(parse_lrclib(body, &item, "Album", 110000).is_err());
        item.title.push_str(" (Live)");
        assert!(parse_lrclib(body, &item, "Album", 122000).is_err());
    }

    #[test]
    fn duet_can_match_a_lead_credit_on_the_same_album_only() {
        let mut item = Item::from(Entry::External("aaaaaaaaaaa".into()));
        item.title = "Song".into();
        item.subtitle = "Lead, Second".into();
        let body = r#"{"trackName":"Song","artistName":"Lead","albumName":"Record","duration":299,"syncedLyrics":"[00:01.00]Line"}"#;
        let stop = AtomicBool::new(false);
        let mut calls = Vec::new();
        let result = recording_lookup(&item, "Record", &stop, |candidate| {
            calls.push(candidate.subtitle.to_string());
            parse_lrclib(body, candidate, "Record", 300000)
        });
        assert!(result.unwrap().0.synced);
        assert_eq!(calls, ["Lead, Second", "Lead"]);
        for album in ["", "Unknown", "Another"] {
            assert!(
                recording_lookup(&item, album, &stop, |c| {
                    parse_lrclib(body, c, album, 300000)
                })
                .is_err()
            );
        }
        for bad in [
            body.replace("Song", "Song (Live)"),
            body.replace("299", "294"),
            body.replace("Lead", "Second"),
        ] {
            assert!(
                recording_lookup(&item, "Record", &stop, |c| {
                    parse_lrclib(&bad, c, "Record", 300000)
                })
                .is_err()
            );
        }
    }

    #[test]
    fn credit_retry_skips_throttling_cancellation_and_success() {
        let mut item = Item::from(Entry::External("aaaaaaaaaaa".into()));
        item.subtitle = "Lead, Second".into();
        for status in [
            Ok(()),
            Err("LRCLIB busy"),
            Err("Timeout"),
            Err(NO_RECORDING),
        ] {
            let stop = AtomicBool::new(false);
            let mut calls = 0;
            let _ = recording_lookup(&item, "Record", &stop, |_| {
                calls += 1;
                if status == Err(NO_RECORDING) {
                    stop.store(true, Ordering::Release);
                }
                status.map(|()| (Timeline::parse("Line"), "LRCLIB"))
            });
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn fallback_only_on_eligible_miss() {
        let entry = Entry::External("aaaaaaaaaaa".into());
        let stop = AtomicBool::new(false);
        let primary = || Ok((Timeline::parse("one line"), "LRCLIB"));
        let never = |_: &str| -> Lookup { panic!("unexpected helper") };
        assert_eq!(
            with_captions(primary(), &entry, &stop, never).unwrap().1,
            "LRCLIB"
        );
        for result in [
            Err("429"),
            Err("offline"),
            Err("no match"),
            Ok((Timeline::default(), "LRCLIB")),
        ] {
            let (timeline, label) = with_captions(result, &entry, &stop, |id| {
                assert_eq!(id, "aaaaaaaaaaa");
                Ok((Timeline::parse("[00:00.55]test"), "YouTube captions"))
            })
            .unwrap();
            assert!(timeline.synced);
            assert_eq!(label, "YouTube captions");
        }
        assert!(
            with_captions(
                Err("missing"),
                &Entry::Http("https://example.invalid".into()),
                &stop,
                never
            )
            .is_err()
        );
        stop.store(true, Ordering::Release);
        assert!(with_captions(Err("missing"), &entry, &stop, never).is_err());
    }
}
