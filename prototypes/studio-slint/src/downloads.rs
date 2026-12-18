// Store direct AAC by stable catalogue identity, never by signed URL.
// The original CC0 WAV catalogue retains its existing filenames and index.
use super::{Entry, Item, ModelRc, OfflineTrack, PlaybackPhase, State, Studio, VecModel};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use veloce::transport::{Cancellation, ResumableReader};

const MAX_SONGS: usize = 10_000;
const LIMITS: [u64; 10] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192];
const MIB: u64 = 1024 * 1024;
const WRITE_ERROR: &str = "Cannot save. Check the Downloads folder and free space.";
const BAD_FILE: &str = "Audio verification failed. Try again.";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Deserialize)]
struct Source {
    id: String,
    title: String,
    artist: String,
    url: String,
    license: String,
    #[serde(skip)]
    song: Option<Item>,
}
impl Source {
    fn youtube(item: Item) -> Option<Self> {
        let Entry::External(id) = &item.entry else {
            return None;
        };
        if !veloce::providers::catalog::valid_id(id) {
            return None;
        }
        Some(Self {
            id: format!("yt:{id}"),
            title: item.title.clone(),
            artist: item.subtitle.clone(),
            url: String::new(),
            license: String::new(),
            song: Some(item),
        })
    }

    fn video(&self) -> Option<&str> {
        self.id.strip_prefix("yt:")
    }
}
fn sources() -> &'static [Source] {
    #[derive(Deserialize)]
    struct Catalog {
        tracks: Vec<Source>,
    }
    static SOURCES: OnceLock<Vec<Source>> = OnceLock::new();
    SOURCES.get_or_init(|| {
        serde_json::from_str::<Catalog>(include_str!("../../../assets/open-music.json"))
            .expect("bundled catalogue")
            .tracks
            .into_iter()
            .filter(|s| {
                s.license == "CC0-1.0"
                    && (1..=64).contains(&s.id.len())
                    && s.id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && s.url
                        .starts_with("https://upload.wikimedia.org/wikipedia/commons/")
                    && s.url.ends_with(".wav")
            })
            .collect()
    })
}

#[derive(Serialize, Deserialize, Clone)]
struct CopyInfo {
    bytes: u64,
    sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seconds: Option<f64>,
    #[serde(default)]
    webm: bool,
}

#[derive(Default)]
struct Progress {
    cancel: Cancellation,
    pause: AtomicBool,
    busy: AtomicBool,
    received: AtomicU64,
    total: AtomicU64,
}
struct Task {
    index: usize,
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Result<Option<CopyInfo>>>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.progress.cancel.cancel();
    }
}
struct Incomplete(PathBuf);
impl Drop for Incomplete {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn verify(path: &Path, info: &CopyInfo) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != info.bytes || info.bytes > 128 * MIB {
        return false;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    std::io::copy(&mut file.take(info.bytes + 1), &mut hash).is_ok_and(|n| n == info.bytes)
        && format!("{:x}", hash.finalize()) == info.sha256
}

fn stage(
    input: impl Read,
    total: u64,
    budget: u64,
    path: &Path,
    progress: &Progress,
) -> Result<CopyInfo> {
    stage_audio(input, total, budget, path, progress, None)
}

fn stage_audio(
    mut input: impl Read,
    total: u64,
    budget: u64,
    path: &Path,
    progress: &Progress,
    expected: Option<(f64, bool)>,
) -> Result<CopyInfo> {
    let webm = expected.is_some_and(|(_, webm)| webm);
    let destination = if webm {
        path.with_extension("webm")
    } else {
        path.to_owned()
    };
    let path = destination.as_path();
    if total > budget {
        return Err("Storage limit reached. Remove a download or increase the limit.");
    }
    if !(44..=128 * MIB).contains(&total) {
        return Err(BAD_FILE);
    }
    let folder = path.parent().ok_or(WRITE_ERROR)?;
    fs::create_dir_all(folder).map_err(|_| WRITE_ERROR)?;
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| WRITE_ERROR)?;
    let part = path.with_extension(format!("{:016x}.part", u64::from_le_bytes(nonce)));
    let file = File::create_new(&part).map_err(|_| WRITE_ERROR)?;
    let part = Incomplete(part);
    let mut out = file;
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buf = [0u8; 32768];
    progress.total.store(total, Ordering::Relaxed);
    while bytes < total {
        while progress.pause.load(Ordering::Relaxed) || progress.busy.load(Ordering::Relaxed) {
            progress.cancel.check().map_err(|_| "Download cancelled.")?;
            std::thread::sleep(Duration::from_millis(150));
        }
        progress.cancel.check().map_err(|_| "Download cancelled.")?;
        let n = (total - bytes).min(buf.len() as u64) as usize;
        input
            .read_exact(&mut buf[..n])
            .map_err(|_| "Download interrupted. Select Download to retry.")?;
        if bytes == 0
            && if webm {
                buf[..4] != [0x1a, 0x45, 0xdf, 0xa3]
            } else if expected.is_some() {
                &buf[4..8] != b"ftyp"
            } else {
                &buf[..4] != b"RIFF" || &buf[8..12] != b"WAVE"
            }
        {
            return Err(BAD_FILE);
        }
        out.write_all(&buf[..n]).map_err(|_| WRITE_ERROR)?;
        hash.update(&buf[..n]);
        bytes += n as u64;
        progress.received.store(bytes, Ordering::Relaxed);
    }
    out.sync_all().map_err(|_| WRITE_ERROR)?;
    drop(out);
    let info = CopyInfo {
        bytes,
        sha256: format!("{:x}", hash.finalize()),
        webm,
        seconds: expected
            .map(|(seconds, _)| {
                crate::session::verify_download(&part.0, seconds, webm, &progress.cancel)
                    .map_err(|_| BAD_FILE)
            })
            .transpose()?,
    };
    if !verify(&part.0, &info) {
        return Err(BAD_FILE);
    }
    progress.cancel.check().map_err(|_| "Download cancelled.")?;
    // Same-volume publish with no overwrite, even if a second instance won a race.
    fs::hard_link(&part.0, path)
        .map_err(|_| "Choose a local NTFS folder without a conflicting file.")?;
    Ok(info)
}

fn forget(s: &Source) {
    if let Some(id) = s.video()
        && let Ok(mut saved) = crate::media::SAVED.write()
    {
        saved.remove(id);
    }
}
fn provider_message(reason: veloce::providers::ProviderError) -> &'static str {
    use veloce::providers::ProviderError::*;
    match reason {
        MediaForbidden | HttpForbidden | HttpUnauthorized => "YouTube refused this download.",
        BotVerificationRequired | LoginRequired | AgeVerificationRequired => {
            "YouTube requires verification for this recording."
        }
        RateLimited => "YouTube rate limit reached. Try later.",
        ProtectedAudio | CipheredAudio | NoDirectAudio => {
            "No supported unprotected audio for this recording."
        }
        MediaGone | Unplayable => "Recording unavailable.",
        _ => "Could not retrieve audio. Retry later.",
    }
}
fn copy_song(
    prepared: crate::media::Prepared,
    remaining: u64,
    path: &Path,
    state: &Progress,
) -> Result<CopyInfo> {
    let crate::media::Completion::Http(reader, Some(seconds)) = prepared.completion else {
        return Err(BAD_FILE);
    };
    let total = prepared.byte_len.ok_or(BAD_FILE)?;
    reader.lock().map_err(|_| BAD_FILE)?.disable_history();
    let result = stage_audio(
        prepared.reader,
        total,
        remaining,
        path,
        state,
        Some((seconds, prepared.hint == Some("webm"))),
    );
    if result.is_err()
        && let Some(reason) = reader.lock().map_err(|_| BAD_FILE)?.denial()
    {
        return Err(provider_message(reason));
    }
    result
}

#[derive(Default)]
pub(super) struct Downloads {
    pub offline: bool,
    downloaded_only: bool,
    folder: PathBuf,
    limit: u64,
    files: BTreeMap<String, CopyInfo>,
    // Keep stable catalogue IDs for interrupted requests. Never auto-resume
    // after restart or store a media URL from the user's library.
    requested: BTreeSet<String>,
    songs: Vec<Source>,
    by_video: BTreeMap<String, usize>,
    page: usize,
    queue: VecDeque<usize>,
    task: Option<Task>,
    showing: bool,
    confirming: Option<usize>,
    status: String,
    paused: bool,
    last_percent: u64,
}

impl Downloads {
    fn source(&self, i: usize) -> &Source {
        if i < sources().len() {
            &sources()[i]
        } else {
            &self.songs[i - sources().len()]
        }
    }

    fn count(&self) -> usize {
        sources().len() + self.songs.len()
    }

    fn register(&mut self, item: Item) -> Option<usize> {
        match &item.entry {
            Entry::Http(url) => sources().iter().position(|s| s.url == *url),
            Entry::External(id) => {
                if let Some(index) = self.by_video.get(id) {
                    return Some(*index);
                }
                if self.songs.len() >= MAX_SONGS {
                    return None;
                }
                let index = self.count();
                let key = id.clone();
                self.songs.push(Source::youtube(item)?);
                self.by_video.insert(key, index);
                Some(index)
            }
            Entry::File(_) => None,
        }
    }
    fn index_copy(&self, s: &Source, info: &CopyInfo) {
        if let Some(id) = s.video()
            && let Some(seconds) = info.seconds
            && let Ok(mut saved) = crate::media::SAVED.write()
        {
            saved.insert(
                id.to_owned(),
                crate::media::SavedAudio {
                    path: self.copy_path(s, info),
                    webm: info.webm,
                    bytes: info.bytes,
                    seconds,
                },
            );
        }
    }

    pub fn load(&mut self, root: &Path, v: &serde_json::Value) {
        self.folder = v["folder"]
            .as_str()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with(r"\\"))
            .unwrap_or_else(|| root.join("Downloads"));
        self.limit = v["limit"]
            .as_u64()
            .filter(|n| LIMITS.contains(n))
            .unwrap_or(1024);
        self.downloaded_only = v["downloaded_only"].as_bool().unwrap_or(false);
        self.offline = v["offline"].as_bool().unwrap_or(false);
        if let Some(songs) = v["songs"].as_array() {
            for song in songs.iter().take(MAX_SONGS).filter_map(super::from_json) {
                let _ = self.register(song);
            }
        }
        if let Some(ids) = v["requested"].as_array() {
            for id in ids.iter().take(self.count()).filter_map(|v| v.as_str()) {
                if sources().iter().any(|s| s.id == id)
                    || id
                        .strip_prefix("yt:")
                        .is_some_and(|key| self.by_video.contains_key(key))
                {
                    self.requested.insert(id.to_owned());
                }
            }
        }
        for s in sources().iter().chain(&self.songs) {
            if let Ok(info) = serde_json::from_value::<CopyInfo>(v["files"][&s.id].clone())
                && (44..=128 * MIB).contains(&info.bytes)
                && (s.video().is_none()
                    || info
                        .seconds
                        .is_some_and(|sec| (0.0..=86400.0).contains(&sec) && sec > 0.0))
            {
                if self.present(s, &info) {
                    self.index_copy(s, &info);
                    self.files.insert(s.id.clone(), info);
                    self.requested.remove(&s.id);
                } else {
                    self.requested.insert(s.id.clone());
                }
            }
        }
        crate::media::DOWNLOADED_ONLY.store(self.downloaded_only, Ordering::Release);
        crate::media::OFFLINE.store(self.offline, Ordering::Release);
    }
    pub fn save(&self) -> serde_json::Value {
        let songs: Vec<_> = self
            .songs
            .iter()
            .filter(|s| self.files.contains_key(&s.id) || self.requested.contains(&s.id))
            .filter_map(|s| s.song.as_ref().and_then(super::to_json))
            .collect();
        serde_json::json!({"songs":songs,"folder":self.folder,"limit":self.limit,"files":self.files,"requested":self.requested,"offline":self.offline,"downloaded_only":self.downloaded_only})
    }
    fn path(&self, s: &Source) -> PathBuf {
        if let Some(id) = s.video() {
            // IDs differing only in case must remain distinct on NTFS.
            self.folder
                .join(format!("Sondle-{:x}.m4a", Sha256::digest(id.as_bytes())))
        } else {
            self.folder.join(format!("Sondle-{}.wav", s.id))
        }
    }
    fn copy_path(&self, s: &Source, info: &CopyInfo) -> PathBuf {
        if info.webm && s.video().is_some() {
            self.path(s).with_extension("webm")
        } else {
            self.path(s)
        }
    }
    fn present(&self, s: &Source, info: &CopyInfo) -> bool {
        fs::symlink_metadata(self.copy_path(s, info))
            .is_ok_and(|m| m.is_file() && m.len() == info.bytes)
    }
    fn used(&self) -> u64 {
        self.files.values().map(|v| v.bytes).sum()
    }
    pub fn local(&self, item: &mut Item) {
        if self.files.is_empty() {
            return;
        }
        if let Entry::Http(url) = &item.entry
            && let Some(s) = sources().iter().find(|s| s.url == *url)
            && self
                .files
                .get(&s.id)
                .is_some_and(|info| self.present(s, info))
        {
            item.entry = Entry::File(self.path(s).into_os_string());
            item.title.clone_from(&s.title);
            item.subtitle.clone_from(&s.artist);
        }
    }
    pub(super) fn local_only(&self) -> bool {
        self.offline || self.downloaded_only
    }
    pub(super) fn eligible(&self, entry: &Entry) -> bool {
        if self.offline {
            return false;
        }
        let i = match entry {
            Entry::File(_) => return false,
            Entry::Http(url) => match sources().iter().position(|s| &s.url == url) {
                Some(i) => i,
                None => return false,
            },
            Entry::External(id) => match self.by_video.get(id) {
                Some(i) => *i,
                None => {
                    return veloce::providers::catalog::valid_id(id)
                        && self.songs.len() < MAX_SONGS;
                }
            },
        };
        !self.files.contains_key(&self.source(i).id)
            && !self.queue.contains(&i)
            && self.task.as_ref().is_none_or(|t| t.index != i)
    }

    fn display(&mut self, w: &Studio) {
        let mut rows = Vec::new();
        let count = self.files.len() + self.requested.len();
        let pages = count.div_ceil(32).max(1);
        self.page = self.page.min(pages - 1);
        w.set_download_page(self.page as i32);
        w.set_download_pages(pages as i32);
        let mut skip = self.page * 32;
        for (i, s) in sources().iter().chain(&self.songs).enumerate() {
            let ready = self.files.contains_key(&s.id);
            if !ready && !self.requested.contains(&s.id) {
                continue;
            }
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if rows.len() == 32 {
                break;
            }
            rows.push(OfflineTrack {
                source_index: i as i32,
                title: s.title.as_str().into(),
                artist: s.artist.as_str().into(),
                ready,
                queued: self.queue.contains(&i) || self.task.as_ref().is_some_and(|j| j.index == i),
                confirm: self.confirming == Some(i),
            });
        }
        w.set_offline_tracks(ModelRc::new(VecModel::from(rows)));
        w.set_offline_mode(self.offline);
        w.set_downloaded_only(self.downloaded_only);
        w.set_download_busy(self.task.is_some() || !self.queue.is_empty());
        w.set_download_paused(self.paused);
        w.set_download_storage(
            format!(
                "{:.1} / {} MiB",
                self.used() as f64 / MIB as f64,
                self.limit
            )
            .into(),
        );
        w.set_download_path(self.folder.to_string_lossy().as_ref().into());
        w.set_download_status(self.status.as_str().into());
        self.showing = true;
    }
    fn enqueue(&mut self, i: usize) {
        if self.offline {
            self.status = "Turn off Offline Mode to download music.".into();
            return;
        }
        if !self.files.contains_key(&self.source(i).id)
            && !self.queue.contains(&i)
            && self.task.as_ref().is_none_or(|j| j.index != i)
        {
            self.requested.insert(self.source(i).id.clone());
            self.queue.push_back(i);
            self.status = "Queued. Playback takes priority.".into();
        }
    }
    fn launch(&mut self, index: usize, remove: bool) {
        let source = self.source(index).clone();
        let s = &source;
        let (tx, rx) = mpsc::sync_channel(1);
        let progress = Arc::new(Progress::default());
        let state = progress.clone();
        let path = self
            .files
            .get(&s.id)
            .map_or_else(|| self.path(s), |info| self.copy_path(s, info));
        let remaining = (self.limit * MIB).saturating_sub(self.used());
        let info = self.files.get(&s.id).cloned();
        self.task = Some(Task {
            index,
            rx,
            progress,
        });
        self.status = if remove {
            "Checking local copy…".into()
        } else {
            format!("Starting {}…", s.title)
        };
        self.last_percent = u64::MAX;
        std::thread::spawn(move || {
            let s = &source;
            let result = (|| {
                if remove {
                    if path.try_exists().map_err(|_| WRITE_ERROR)? {
                        if !info.is_some_and(|i| verify(&path, &i)) {
                            return Err(
                                "File changed outside Sondle. The local copy was left untouched.",
                            );
                        }
                        fs::remove_file(path).map_err(|_| WRITE_ERROR)?;
                    }
                    return Ok(None);
                }
                if let Some(id) = s.video() {
                    state.cancel.set_background(true);
                    let prepared =
                        crate::media::native_open(id, state.cancel.clone()).map_err(|error| {
                            if let Some(reason) =
                                error.downcast_ref::<veloce::providers::ProviderError>()
                            {
                                provider_message(*reason)
                            } else {
                                "Could not open the recording. Retry later."
                            }
                        })?;
                    return copy_song(prepared, remaining, &path, &state).map(Some);
                }
                let mut reader = ResumableReader::open(&s.url, state.cancel.clone())
                    .map_err(|_| "Recording unavailable. Select Download to retry.")?;
                reader.disable_history();
                let total = reader.byte_len();
                stage(reader, total, remaining, &path, &state).map(Some)
            })();
            let _ = tx.send(result);
        });
    }
}

impl State {
    pub(super) fn download_items(&mut self, w: &Studio, items: Vec<Item>) {
        if self.fixture || self.library_blocked || self.downloads.offline {
            return;
        }
        let d = &mut self.downloads;
        let total = items.len();
        let before = d.queue.len();
        for item in items {
            if d.eligible(&item.entry)
                && let Some(index) = d.register(item)
            {
                d.enqueue(index);
            }
        }
        let added = d.queue.len() - before;
        if added == 0 {
            self.notice(w, "No new songs to download");
            return;
        }
        d.status = if added < total {
            format!(
                "{added} queued. {} already saved, queued or unavailable.",
                total - added
            )
        } else {
            format!("{added} queued. Playback takes priority.")
        };
        w.set_downloads_open(true);
        d.page = (d.files.len() + d.requested.len()).saturating_sub(1) / 32;
        if self.save_library().is_err() {
            self.downloads.status = "Could not save the download queue.".into();
        }
        self.downloads.display(w);
    }

    pub(super) fn downloads_action(&mut self, w: &Studio, action: i32, index: i32) {
        if self.fixture || self.library_blocked {
            return;
        }
        let position = self.position_ms();
        let d = &mut self.downloads;
        let was_local = d.local_only();
        let confirmed = d.confirming.take();
        match action {
            12 => {
                d.downloaded_only = !d.downloaded_only;
                crate::media::DOWNLOADED_ONLY.store(d.downloaded_only, Ordering::Release);
                if d.downloaded_only { crate::media::cancel_warmup(); }
                d.status = if d.offline {
                    "Offline Mode is on."
                } else if d.downloaded_only {
                    "Play saved audio only. Search and artwork stay online."
                } else {
                    "Streaming enabled."
                }
                .into();
            }
            0 => {
                d.offline = !d.offline;
                crate::media::OFFLINE.store(d.offline, Ordering::Release);
                if d.offline { crate::media::cancel_warmup(); }
                if d.offline {
                    d.queue.clear();
                    d.paused = false;
                    if let Some(task) = &d.task {
                        task.progress.cancel.cancel()
                    }
                    self.search_cancel.store(true, Ordering::Release);
                    self.suggest_cancel.store(true, Ordering::Release);
                    self.wanted_query = None;
                    self.remote_pending = None;
                    self.suggest_due = None;
                }
                d.status = if d.offline {
                    "Offline Mode on. Play downloaded music or local files."
                } else if d.downloaded_only {
                    "Online services enabled. Playing saved audio only."
                } else {
                    "Online Mode on."
                }
                .into();
            }
            2 => {
                d.paused = !d.paused;
                if let Some(task) = &d.task {
                    task.progress.pause.store(d.paused, Ordering::Relaxed)
                }
                d.last_percent = u64::MAX;
                d.status = if d.paused {
                    "Queue paused."
                } else {
                    "Resuming…"
                }
                .into();
            }
            3 => {
                d.paused = false;
                d.queue.clear();
                if let Some(task) = &d.task {
                    task.progress.cancel.cancel()
                }
                d.status = "Queue cancelled.".into()
            }
            4 if d.task.is_none() && d.queue.is_empty() => {
                let choices = LIMITS;
                d.limit = choices
                    .into_iter()
                    .filter(|n| *n > d.limit)
                    .chain(choices)
                    .find(|n| *n * MIB >= d.used())
                    .unwrap_or(8192);
            }
            5 if d.files.is_empty() && d.task.is_none() && d.queue.is_empty() => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a local folder for Sondle Downloads")
                    .pick_folder()
                {
                    if path.to_string_lossy().starts_with(r"\\") {
                        d.status = "Choose a folder on this PC.".into()
                    } else {
                        d.folder = path.join("Sondle V2 Downloads");
                        d.status = "Download folder changed.".into()
                    }
                }
            }
            5 => {
                d.status =
                    "Remove existing downloads and clear the queue before changing folders.".into()
            }
            10 => d.page = d.page.saturating_sub(1),
            11 => d.page += 1,
            6..=9 if (index as usize) < d.count() => {
                let i = index as usize;
                let source = d.source(i).clone();
                let s = &source;
                match action {
                    6 => d.enqueue(i),
                    9 if !d.files.contains_key(&s.id) => {
                        if let Some(task) = d.task.as_ref().filter(|t| t.index == i) {
                            task.progress.cancel.cancel();
                            d.status = "Cancelling…".into();
                        } else if d.queue.contains(&i) {
                            d.queue.retain(|n| *n != i);
                            d.status = "Cancelled.".into();
                        } else {
                            d.requested.remove(&s.id);
                            d.status.clear();
                        }
                        if d.queue.is_empty() && d.task.is_none() {
                            d.paused = false;
                        }
                    }
                    7 if d.files.contains_key(&s.id) => {
                        if !d.present(s, &d.files[&s.id]) {
                            forget(s);
                            d.files.remove(&s.id);
                            d.requested.insert(s.id.clone());
                            d.status="File missing or changed. Check the folder before downloading again.".into();
                        } else {
                            let item = s.song.clone().unwrap_or_else(|| Item {
                                entry: Entry::File(d.path(s).into_os_string()),
                                title: s.title.clone(),
                                subtitle: s.artist.clone(),
                                duration_ms: None,
                                artwork: None,
                            });
                            self.play_item(item);
                            w.set_downloads_open(false);
                            return;
                        }
                    }
                    8 if d.task.is_none() && d.queue.is_empty() && d.files.contains_key(&s.id) => {
                        if confirmed == Some(i) {
                            d.launch(i, true)
                        } else {
                            d.confirming = Some(i);
                            d.status = "Confirm removal of this local audio file.".into()
                        }
                    }
                    _ => d.status = "Finish or cancel downloads first.".into(),
                }
            }
            _ => d.status = "Finish or cancel downloads first.".into(),
        }
        if !was_local
            && d.local_only()
            && self
                .list
                .current
                .as_ref()
                .is_some_and(|i| !matches!(i.entry, Entry::File(_)))
        {
            self.resume_ms = position;
            self.playback.take();
            self.snapshot = None;
            self.seek_pending = None;
        }
        if matches!(action, 0 | 4..=7 | 9 | 12) && self.save_library().is_err() {
            self.downloads.status = "Could not save download preferences.".into()
        }
        self.downloads.display(w);
    }

    pub(super) fn poll_downloads(&mut self, w: &Studio) {
        let d = &mut self.downloads;
        let visible = w.get_downloads_open();
        if !visible {
            d.showing = false;
            d.confirming = None;
        }
        if d.task.is_none() && d.queue.is_empty() && (!visible || d.showing) {
            return;
        }
        let busy = self.snapshot.as_ref().is_some_and(|p| {
            matches!(
                p.phase,
                PlaybackPhase::Opening | PlaybackPhase::Seeking | PlaybackPhase::Recovering
            )
        }) || (self.playback.is_some()
            && self
                .list
                .current
                .as_ref()
                .is_some_and(|i| matches!(i.entry, Entry::Http(_))));
        let mut refresh = visible && !d.showing;
        if let Some(task) = &d.task {
            task.progress.busy.store(busy, Ordering::Relaxed);
            let result = match task.rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Download interrupted.")),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            let source = d.source(task.index);
            if let Some(result) = result {
                let source = source.clone();
                match result {
                    Ok(Some(info)) => {
                        d.index_copy(&source, &info);
                        d.requested.remove(&source.id);
                        d.files.insert(source.id.clone(), info);
                        d.status = format!("{} is available offline.", source.title)
                    }
                    Ok(None) => {
                        forget(&source);
                        d.files.remove(&source.id);
                        d.status = "Local copy removed.".into()
                    }
                    Err(msg) => {
                        if task.progress.cancel.check().is_err() {
                            d.status = "Cancelled.".into();
                        } else {
                            // Avoid hammering a refusing provider on a bulk request.
                            d.paused = !d.queue.is_empty();
                            d.status = if d.paused {
                                format!("{msg} Queue paused.")
                            } else {
                                msg.into()
                            };
                        }
                    }
                }
                d.task = None;
                if d.queue.is_empty() {
                    d.paused = false
                }
                if self.save_library().is_err() {
                    self.downloads.status = "Could not save download index.".into()
                }
                if visible {
                    self.downloads.display(w)
                }
                w.set_can_download_current(
                    self.list
                        .current
                        .as_ref()
                        .is_some_and(|item| self.downloads.eligible(&item.entry)),
                );
                return;
            }
            let total = task.progress.total.load(Ordering::Relaxed);
            if visible && total > 0 && !d.paused {
                let pct = if busy {
                    101
                } else {
                    100 * task.progress.received.load(Ordering::Relaxed) / total
                };
                if pct != d.last_percent {
                    let title = source.title.clone();
                    d.last_percent = pct;
                    d.status = if busy {
                        "Waiting for playback…".into()
                    } else {
                        format!("{}   ·   {}%   ·   {} queued", title, pct, d.queue.len())
                    };
                    w.set_download_status(d.status.as_str().into());
                }
            }
        } else if !d.offline
            && !d.paused
            && !busy
            && let Some(i) = d.queue.pop_front()
        {
            d.launch(i, false);
            refresh = true;
        }
        if visible && refresh {
            d.display(w)
        }
    }
}

// Exercise the same bounded writer and read-back verification with a local test tone.
pub(super) fn probe(path: PathBuf) -> bool {
    let mut random = [0; 16];
    if getrandom::fill(&mut random).is_err() {
        return false;
    }
    let temp =
        std::env::temp_dir().join(format!("sondle-stage-{:032x}", u128::from_le_bytes(random)));
    if fs::create_dir(&temp).is_err() {
        return false;
    }
    let output = temp.join("fixture.wav");
    let result = File::open(path).ok().is_some_and(|f| {
        let len = f.metadata().map_or(0, |m| m.len());
        stage(f, len, 128 * MIB, &output, &Progress::default())
            .is_ok_and(|info| verify(&output, &info))
    });
    let _ = fs::remove_file(output);
    let _ = fs::remove_dir(temp);
    result
}

// CI-only command. The fixture is always loopback, writes are isolated from
// user profiles and replay goes through the real offline queue and decoder.
pub(crate) fn offline_probe(port: u16) -> crate::Result<()> {
    use crate::media::{self, Completion};
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| WRITE_ERROR)?;
    let root = std::env::temp_dir().join(format!(
        "sondle-verify-{:032x}",
        u128::from_le_bytes(random)
    ));
    fs::create_dir(&root)?;
    let mut library = Downloads {
        folder: root.clone(),
        limit: 64,
        ..Default::default()
    };
    let entry = Entry::External("01234567890".into());
    let index = library.register(entry.clone().into()).ok_or(BAD_FILE)?;
    let source = library.source(index).clone();
    let path = library.path(&source);
    let check = || -> crate::Result<()> {
        let uri = Entry::Http(format!("http://127.0.0.1:{port}/aac"));
        let fixture = |seconds| -> crate::Result<crate::media::Prepared> {
            let mut prepared = media::open(&uri, |_| {})?;
            if let Completion::Http(_, expected) = &mut prepared.completion {
                *expected = Some(seconds);
            }
            Ok(prepared)
        };
        let backup = Entry::Http(format!("http://127.0.0.1:{port}/webm"));
        for ready in [true, false] {
            let cached = ready.then(|| media::open(&backup, |_| {})).transpose()?;
            let start = std::time::Instant::now();
            let alt = media::recover_open(
                Err(veloce::providers::ProviderError::InvalidResponse.into()),
                &Default::default(),
                || Some(cached.map_or_else(|| media::open(&backup, |_| {}), Ok)),
            )?;
            eprintln!(
                "fallback_fixture ready={ready} us={}",
                start.elapsed().as_micros()
            );
            assert_eq!(alt.hint, Some("webm"));
        }
        let progress = Progress::default();
        assert!(copy_song(fixture(360.0)?, 64 * MIB, &path, &progress).is_err());
        assert_eq!(fs::read_dir(&root)?.count(), 0);
        let valid = fixture(191.7)?;
        let info = copy_song(valid, 64 * MIB, &path, &progress)?;
        assert!(verify(&path, &info));
        assert_eq!(progress.received.load(Ordering::Relaxed), info.bytes);
        library.files.insert(source.id.clone(), info);
        library.downloaded_only = true;
        let document = library.save();
        assert!(!document.to_string().contains("127.0.0.1"));
        drop(library);
        let mut restored = Downloads::default();
        restored.load(&root, &document);
        assert!(restored.downloaded_only && media::available_offline(&entry));
        assert!(media::local_only() && !media::OFFLINE.load(Ordering::Acquire));
        assert!(media::open(&uri, |_| panic!("remote audio opened")).is_err());
        assert!(restored.eligible(&Entry::External("abcdefghijk".into())));
        assert!(!restored.eligible(&entry));
        crate::session::queue_probe(
            vec![entry],
            "ready,seek=94000,ready,past=93900,seek=500,ready,100",
            true,
        )?;
        forget(&source);
        Ok(())
    };
    let result = check();
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::remove_dir(root)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queues_catalogue_ids_and_exact_open_tracks_only() {
        let mut library = Downloads::default();
        let last = sources().len() - 1;
        let item = Entry::Http(sources()[last].url.clone());
        assert!(library.eligible(&item));
        assert!(!library.eligible(&Entry::Http(format!("{}?foreign", sources()[last].url))));
        assert!(!library.eligible(&Entry::External("../file.wav".into())));
        let song = Entry::External("AAAAAAAAAAA".into());
        assert!(library.eligible(&song));
        let i = library.register(song.clone().into()).unwrap();
        assert_eq!(library.register(song.clone().into()), Some(i));
        let j = library
            .register(Entry::External("aaaaaaaaaaa".into()).into())
            .unwrap();
        assert_ne!(
            library.path(library.source(i)),
            library.path(library.source(j))
        );
        library.enqueue(i);
        library.enqueue(i);
        library.enqueue(last);
        assert_eq!(library.queue.len(), 2);
        assert!(!library.eligible(&item));
        assert!(!library.eligible(&song));
        let saved = library.save();
        assert_eq!(saved["songs"].as_array().unwrap().len(), 1);
        assert!(!saved.to_string().contains("https://"));
        library.queue.clear();
        assert!(library.eligible(&item));
        library.offline = true;
        assert!(!library.eligible(&song));
    }
    #[test]
    fn bounded_verified_publication() {
        let folder = std::env::temp_dir().join(format!("sondle-copy-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let source = &sources()[sources().len() - 1];
        let path = folder.join(format!("Sondle-{}.wav", source.id));
        let mut body = [0u8; 64];
        body[..4].copy_from_slice(b"RIFF");
        body[8..12].copy_from_slice(b"WAVE");
        let p = Progress::default();
        assert!(stage(&body[..], 64, 63, &path, &p).is_err());
        assert!(stage(&body[..50], 64, 64, &path, &p).is_err());
        assert!(stage(&[0; 64][..], 64, 64, &path, &p).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let a = stage(&body[..], 64, 64, &path, &p).unwrap();
        assert!(verify(&path, &a));
        let mut prior = Downloads {
            folder: folder.clone(),
            limit: 64,
            ..Default::default()
        };
        prior.files.insert(source.id.clone(), a.clone());
        let mut data = prior.save();
        data.as_object_mut().unwrap().remove("requested");
        let mut loaded = Downloads::default();
        loaded.load(&folder, &data);
        let mut item = Item::from(Entry::Http(source.url.clone()));
        assert!(!loaded.eligible(&item.entry));
        loaded.local(&mut item);
        assert_eq!(item.entry, Entry::File(path.clone().into_os_string()));
        assert_eq!(loaded.used(), 64);
        assert!(stage(&body[..], 64, 64, &path, &p).is_err());
        body[12] = 1;
        fs::write(&path, body).unwrap();
        assert!(!verify(&path, &a));
        fs::remove_file(&path).unwrap();
        p.cancel.cancel();
        assert!(stage(&body[..], 64, 64, &path, &p).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir(&folder).unwrap();
    }
}
