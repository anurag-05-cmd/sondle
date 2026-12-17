// Offline copies are available only for the audited CC0 catalogue. A stream,
// a provider login or a user-supplied URL is never a download entitlement.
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

const MIB: u64 = 1024 * 1024;
const WRITE_ERROR: &str = "Cannot save. Check the Downloads folder and free space.";
const BAD_FILE: &str = "Audio verification failed. Try again.";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
struct Source {
    id: String,
    title: String,
    artist: String,
    url: String,
    license: String,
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
    mut input: impl Read,
    total: u64,
    budget: u64,
    path: &Path,
    progress: &Progress,
) -> Result<CopyInfo> {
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
        if bytes == 0 && (&buf[..4] != b"RIFF" || &buf[8..12] != b"WAVE") {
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

#[derive(Default)]
pub(super) struct Downloads {
    pub offline: bool,
    folder: PathBuf,
    limit: u64,
    files: BTreeMap<String, CopyInfo>,
    // Keep stable catalogue IDs for interrupted requests. Never auto-resume
    // after restart or store a media URL from the user's library.
    requested: BTreeSet<String>,
    queue: VecDeque<usize>,
    task: Option<Task>,
    showing: bool,
    confirming: Option<usize>,
    status: String,
    paused: bool,
    last_percent: u64,
}

impl Downloads {
    pub fn load(&mut self, root: &Path, v: &serde_json::Value) {
        self.folder = v["folder"]
            .as_str()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with(r"\\"))
            .unwrap_or_else(|| root.join("Downloads"));
        self.limit = v["limit"]
            .as_u64()
            .filter(|n| matches!(n, 16 | 32 | 64 | 128))
            .unwrap_or(64);
        self.offline = v["offline"].as_bool().unwrap_or(false);
        if let Some(ids) = v["requested"].as_array() {
            for id in ids.iter().take(sources().len()).filter_map(|v| v.as_str()) {
                if sources().iter().any(|s| s.id == id) {
                    self.requested.insert(id.to_owned());
                }
            }
        }
        for s in sources() {
            if let Ok(info) = serde_json::from_value::<CopyInfo>(v["files"][&s.id].clone())
                && info.bytes <= 128 * MIB
            {
                if self.present(s, &info) {
                    self.files.insert(s.id.clone(), info);
                    self.requested.remove(&s.id);
                } else {
                    self.requested.insert(s.id.clone());
                }
            }
        }
        crate::media::OFFLINE.store(self.offline, Ordering::Release);
    }
    pub fn save(&self) -> serde_json::Value {
        serde_json::json!({"folder":self.folder,"limit":self.limit,"files":self.files,"requested":self.requested,"offline":self.offline})
    }
    fn path(&self, s: &Source) -> PathBuf {
        self.folder.join(format!("Sondle-{}.wav", s.id))
    }
    fn present(&self, s: &Source, info: &CopyInfo) -> bool {
        fs::symlink_metadata(self.path(s)).is_ok_and(|m| m.is_file() && m.len() == info.bytes)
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
    pub(super) fn eligible(&self, entry: &Entry) -> Option<usize> {
        let Entry::Http(url) = entry else {
            return None;
        };
        if self.offline {
            return None;
        }
        sources()
            .iter()
            .position(|s| &s.url == url && !self.files.contains_key(&s.id))
            .filter(|i| !self.queue.contains(i) && self.task.as_ref().is_none_or(|t| t.index != *i))
    }
    fn display(&mut self, w: &Studio) {
        let mut rows = Vec::new();
        for (i, s) in sources().iter().enumerate() {
            let ready = self.files.contains_key(&s.id);
            if !ready && !self.requested.contains(&s.id) {
                continue;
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
        if !self.files.contains_key(&sources()[i].id)
            && !self.queue.contains(&i)
            && self.task.as_ref().is_none_or(|j| j.index != i)
        {
            self.requested.insert(sources()[i].id.clone());
            self.queue.push_back(i);
            self.status = "Queued. Playback takes priority.".into();
        }
    }
    fn launch(&mut self, index: usize, remove: bool) {
        let s = &sources()[index];
        let (tx, rx) = mpsc::sync_channel(1);
        let progress = Arc::new(Progress::default());
        let state = progress.clone();
        let path = self.path(s);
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
    pub(super) fn downloads_action(&mut self, w: &Studio, action: i32, index: i32) {
        if self.fixture || self.library_blocked {
            return;
        }
        let d = &mut self.downloads;
        let confirmed = d.confirming.take();
        match action {
            0 => {
                d.offline = !d.offline;
                crate::media::OFFLINE.store(d.offline, Ordering::Release);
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
                    if self
                        .list
                        .current
                        .as_ref()
                        .is_some_and(|i| !matches!(i.entry, Entry::File(_)))
                    {
                        self.playback.take();
                        self.snapshot = None;
                    }
                }
                d.status = if d.offline {
                    "Offline Mode on. Play downloaded music or local files."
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
                let choices = [16, 32, 64, 128];
                d.limit = choices
                    .into_iter()
                    .filter(|n| *n > d.limit)
                    .chain(choices)
                    .find(|n| *n * MIB >= d.used())
                    .unwrap_or(128);
            }
            5 if d.files.is_empty() && d.task.is_none() && d.queue.is_empty() => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a local folder for Sondle Downloads")
                    .pick_folder()
                {
                    if path.to_string_lossy().starts_with(r"\\") {
                        d.status = "Choose a folder on this PC.".into()
                    } else {
                        d.folder = path.join("Sondle Downloads");
                        d.status = "Download folder changed.".into()
                    }
                }
            }
            5 => {
                d.status =
                    "Remove existing downloads and clear the queue before changing folders.".into()
            }
            6..=9 if (index as usize) < sources().len() => {
                let i = index as usize;
                let s = &sources()[i];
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
                            d.files.remove(&s.id);
                            d.requested.insert(s.id.clone());
                            d.status="File missing or changed. Check the folder before downloading again.".into();
                        } else {
                            let item = Item {
                                entry: Entry::File(d.path(s).into_os_string()),
                                title: s.title.clone(),
                                subtitle: s.artist.clone(),
                                duration_ms: None,
                                artwork: None,
                            };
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
        if matches!(action, 0 | 4..=7 | 9) && self.save_library().is_err() {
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
            let source = &sources()[task.index];
            if let Some(result) = result {
                match result {
                    Ok(Some(info)) => {
                        d.requested.remove(&source.id);
                        d.files.insert(source.id.clone(), info);
                        d.status = format!("{} is available offline.", source.title)
                    }
                    Ok(None) => {
                        d.files.remove(&source.id);
                        d.status = "Local copy removed.".into()
                    }
                    Err(msg) => {
                        d.status = if task.progress.cancel.check().is_err() {
                            "Cancelled."
                        } else {
                            msg
                        }
                        .into();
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
                        .is_some_and(|item| self.downloads.eligible(&item.entry).is_some()),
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
                    d.last_percent = pct;
                    d.status = if busy {
                        "Waiting for playback…".into()
                    } else {
                        format!(
                            "{}   ·   {}%   ·   {} queued",
                            source.title,
                            pct,
                            d.queue.len()
                        )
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entitlement_is_limited_to_reviewed_recordings() {
        assert!(!sources().is_empty());
        assert!(sources().iter().all(|s| s.license == "CC0-1.0"));
        let mut library = Downloads::default();
        let last = sources().len() - 1;
        let item = Entry::Http(sources()[last].url.clone());
        assert_eq!(library.eligible(&item), Some(last));
        assert_eq!(
            library.eligible(&Entry::External("AAAAAAAAAAA".into())),
            None
        );
        assert_eq!(
            library.eligible(&Entry::Http(format!("{}?foreign", sources()[last].url))),
            None
        );
        library.enqueue(last);
        library.enqueue(last);
        assert_eq!(library.queue.len(), 1);
        assert_eq!(library.eligible(&item), None);
        assert_eq!(library.save()["requested"][0], sources()[last].id);
        assert!(!library.save().to_string().contains("https://"));
        library.queue.clear();
        assert_eq!(library.eligible(&item), Some(last));
        library.offline = true;
        assert_eq!(library.eligible(&item), None);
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
        assert_eq!(loaded.eligible(&item.entry), None);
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
