// Playback time is wall time during advancing audio, never a seek delta.
// Only aggregate library history is eligible for cloud backup. The event log stays here.
use super::{Duration, Entry, Instant, Item, PlaybackPhase, State, Studio};
use rusqlite::{Connection, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::PathBuf,
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone)]
struct Recording {
    id: String,
    title: String,
    artist: String,
    album: String,
    source: &'static str,
}
impl Recording {
    fn new(item: &Item, album: &str) -> Self {
        let (id, source) = match &item.entry {
            Entry::External(id) => (id.clone(), "catalogue"),
            Entry::File(path) => (
                format!("{:x}", Sha256::digest(path.as_encoded_bytes())),
                "file",
            ),
            Entry::Http(url) => (
                format!(
                    "{:x}",
                    Sha256::digest(url.split('?').next().unwrap_or_default().as_bytes())
                ),
                "stream",
            ),
        };
        Self {
            id,
            title: item.title.chars().take(256).collect(),
            artist: item.subtitle.chars().take(256).collect(),
            album: album.chars().take(256).collect(),
            source,
        }
    }
}
struct Event {
    at: i64,
    session: i64,
    track: Recording,
    kind: &'static str,
    ms: u64,
}
struct Active {
    entry: Entry,
    track: Recording,
    position: u64,
    heard: u64,
    pending: u64,
    duration: u64,
}
enum Request {
    Batch(Vec<Event>),
    Summary,
    Export(PathBuf),
    Delete,
}
type Work = Result<String, Box<dyn std::error::Error>>;
fn schema(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA cache_size=-512; PRAGMA secure_delete=ON;
    CREATE TABLE IF NOT EXISTS events(at INTEGER,session INTEGER,track TEXT,title TEXT,artist TEXT,album TEXT,source TEXT,event TEXT,ms INTEGER,genre TEXT,language TEXT);
    CREATE INDEX IF NOT EXISTS timeline ON events(at);
    CREATE INDEX IF NOT EXISTS recording ON events(track,at);
    CREATE TABLE IF NOT EXISTS daily(day INTEGER,track TEXT,listen INTEGER,starts INTEGER,finishes INTEGER,skips INTEGER,PRIMARY KEY(day,track));")
}
fn perform(db: &mut Connection, job: Request) -> Work {
    match job {
        Request::Batch(events) => {
            let tx = db.transaction()?;
            for e in events {
                let r = e.track;
                tx.execute("INSERT INTO events(at,session,track,title,artist,album,source,event,ms) VALUES(?,?,?,?,?,?,?,?,?)",params![e.at,e.session,r.id,r.title,r.artist,r.album,r.source,e.kind,e.ms])?;
                tx.execute("INSERT INTO daily VALUES(?,?,?,?,?,?) ON CONFLICT(day,track) DO UPDATE SET listen=listen+excluded.listen, starts=starts+excluded.starts, finishes=finishes+excluded.finishes, skips=skips+excluded.skips",params![e.at/86400,r.id,e.ms,matches!(e.kind,"start"|"repeat"),e.kind=="complete",e.kind=="skip"])?;
            }
            tx.commit()?;
            Ok(String::new())
        }
        Request::Summary => {
            let (ms,count,days):(u64,u64,u64)=db.query_row("SELECT coalesce(sum(listen),0),count(distinct track),count(distinct day) FROM daily WHERE listen>0",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            Ok(format!(
                "{} h {} min   ·   {count} tracks   ·   {days} listening days",
                ms / 3600000,
                ms / 60000 % 60
            ))
        }
        Request::Delete => {
            db.execute_batch("BEGIN; DELETE FROM events; DELETE FROM daily; COMMIT;")?;
            Ok("Local listening history cleared.".to_owned())
        }
        Request::Export(path) => {
            let mut f = std::io::BufWriter::new(std::fs::File::create_new(path)?);
            let mut q=db.prepare("SELECT at,session,track,title,artist,album,source,event,ms,genre,language FROM events ORDER BY at,rowid")?;
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                let text = |i| row.get::<_, String>(i);
                let n = |i| row.get::<_, i64>(i);
                let v = json!({"unix_seconds":n(0)?,"session":n(1)?,"track":text(2)?,"title":text(3)?,"artist":text(4)?,"album":text(5)?,"source":text(6)?,"event":text(7)?,"listened_ms":n(8)?,"genre":row.get::<_,Option<String>>(9)?,"language":row.get::<_,Option<String>>(10)?});
                writeln!(f, "{v}")?;
            }
            f.flush()?;
            Ok("Listening history exported.".to_owned())
        }
    }
}
struct Writer {
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<String>,
    thread: std::thread::JoinHandle<()>,
}
impl Writer {
    fn start(path: PathBuf) -> Self {
        let (tx, requests) = mpsc::sync_channel(8);
        let (replies, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            for request in requests {
                let result = (|| -> Work {
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let mut db = Connection::open(&path)?;
                    db.busy_timeout(Duration::from_secs(2))?;
                    schema(&db)?;
                    perform(&mut db, request)
                })();
                let message = result.unwrap_or_else(|_| {
                    "History operation failed. Check free space and file access.".into()
                });
                if !message.is_empty() {
                    let _ = replies.send(message);
                }
            }
        });
        Self { tx, rx, thread }
    }
}
#[derive(Default)]
pub(super) struct History {
    pub disabled: bool,
    pub preserved: Option<std::collections::VecDeque<Item>>,
    active: Option<Active>,
    events: Vec<Event>,
    writer: Option<Writer>,
    session: i64,
    last: Option<Instant>,
    flush_at: Option<Instant>,
    last_heard: Option<Instant>,
    skip_sample: bool,
}
fn elapsed(before: u64, after: u64, wall: u64) -> u64 {
    if wall == 0 || wall > 2000 || after <= before || after - before > wall * 3 + 80 {
        0
    } else {
        wall.min((after - before) * 2)
    }
}
impl History {
    fn record(&mut self, r: Recording, kind: &'static str, ms: u64) {
        if self.disabled {
            return;
        }
        let at = now();
        if self.session == 0
            || self
                .last_heard
                .is_some_and(|t| t.elapsed() > Duration::from_secs(1800))
        {
            self.session = at;
        }
        self.last_heard = Some(Instant::now());
        self.events.push(Event {
            at,
            session: self.session,
            track: r,
            kind,
            ms,
        });
        self.flush_at.get_or_insert_with(Instant::now);
    }
    pub(super) fn action(&mut self, i: &Item, kind: &'static str) {
        if !self.disabled {
            self.record(Recording::new(i, ""), kind, 0);
        }
    }
    pub(super) fn discontinuity(&mut self) {
        self.skip_sample = true;
    }
    pub(super) fn finish(&mut self, kind: &'static str) {
        if let Some(a) = self.active.take() {
            let completed =
                a.duration > 0 && a.position + 1500 >= a.duration && a.heard >= a.duration / 2;
            self.record(
                a.track,
                if completed { "complete" } else { kind },
                a.pending,
            );
        }
        self.last = None;
    }
    fn queue(&mut self, path: &std::path::Path, job: Request) -> bool {
        let writer = self
            .writer
            .get_or_insert_with(|| Writer::start(path.with_file_name("listening.sqlite3")));
        if let Err(e) = writer.tx.try_send(job) {
            if let mpsc::TrySendError::Full(Request::Batch(rows))
            | mpsc::TrySendError::Disconnected(Request::Batch(rows)) = e
            {
                self.events = rows;
            }
            return false;
        }
        true
    }
    pub(super) fn flush(&mut self, path: &std::path::Path) -> bool {
        if let Some(a) = self.active.as_mut()
            && a.pending > 0
        {
            let row = a.track.clone();
            let ms = std::mem::take(&mut a.pending);
            self.record(row, "listened", ms);
        }
        self.flush_at = Some(Instant::now());
        let rows = std::mem::take(&mut self.events);
        rows.is_empty() || self.queue(path, Request::Batch(rows))
    }
}
impl Drop for History {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            drop(writer.tx);
            let _ = writer.thread.join();
        }
    }
}
impl State {
    pub(super) fn tick_history(&mut self, ui: &Studio) {
        if self.fixture || self.library_blocked {
            return;
        }
        let Some(path) = self.library_path.as_deref() else {
            return;
        };
        let h = &mut self.history_log;
        if let Some(w) = &h.writer {
            while let Ok(msg) = w.rx.try_recv() {
                ui.set_insight_summary(msg.into());
            }
        }
        if h.disabled {
            return;
        }
        let due = h.events.len() >= 128
            || h.flush_at
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(60));
        if due && !h.flush(path) {
            h.disabled = true;
            h.preserved = Some(self.list.history.clone());
            self.cloud.history = false;
            ui.set_history_enabled(false);
            ui.set_sync_history(false);
            ui.set_insight_summary("History paused. Storage is busy.".into());
            return;
        }
        let Some(s) = &self.snapshot else {
            h.last = None;
            return;
        };
        if h.active
            .as_ref()
            .is_some_and(|a| Some(&a.entry) != s.list.current.as_ref().map(|i| &i.entry))
            || matches!(
                s.phase,
                PlaybackPhase::Failed(_) | PlaybackPhase::Finished | PlaybackPhase::Stopping
            )
        {
            h.finish("interrupted");
        }
        if !matches!(s.phase, PlaybackPhase::Playing) || self.seek_pending.is_some() {
            h.last = None;
            return;
        }
        let Some(i) = s.list.current.as_ref() else {
            return;
        };
        let pos = s.played_ms;
        let repeat = !h.skip_sample
            && h.active.as_ref().is_some_and(|a| {
                a.position > 2000 && pos < 750 && a.duration > 0 && a.position + 1500 >= a.duration
            });
        if repeat {
            h.finish("interrupted")
        }
        let stamp = Instant::now();
        let dt = h
            .last
            .replace(stamp)
            .map_or(0, |t| stamp.duration_since(t).as_millis() as u64);
        if h.active.is_none() && pos > 0 {
            let album = self
                .known
                .iter()
                .find(|r| r.item.entry == i.entry)
                .map_or("", |r| r.album.as_str());
            let track = Recording::new(i, album);
            h.record(track.clone(), if repeat { "repeat" } else { "start" }, 0);
            h.active = Some(Active {
                entry: i.entry.clone(),
                track,
                position: pos,
                heard: 0,
                pending: 0,
                duration: 0,
            });
        }
        if let Some(a) = &mut h.active {
            let delta = if h.skip_sample {
                0
            } else {
                elapsed(a.position, pos, dt)
            };
            a.position = pos;
            a.heard += delta;
            a.pending += delta;
            a.duration = s.duration_ms.or(i.duration_ms).unwrap_or_default();
        }
        h.skip_sample = false;
    }
    pub(super) fn insights_action(&mut self, ui: &Studio, n: i32) {
        if self.fixture || self.library_blocked {
            return;
        }
        let Some(path) = self.library_path.clone() else {
            return;
        };
        let h = &mut self.history_log;
        if n == 1 {
            h.finish("interrupted");
            h.flush(&path);
            h.disabled = !h.disabled;
            if h.disabled {
                h.preserved = Some(self.list.history.clone());
            } else if let Some(old) = h.preserved.take() {
                self.edit(false, |q| {
                    q.history = old;
                    true
                });
            }
            let h = &self.history_log;
            if h.disabled {
                self.cloud.history = false;
                ui.set_sync_history(false);
            }
            ui.set_history_enabled(!h.disabled);
            self.save(ui);
            return;
        }
        if n == 4 {
            self.presence.enabled = !self.presence.enabled;
            ui.set_share_discord(self.presence.enabled);
            self.save(ui);
            return;
        }
        let job = match n {
            0 => Request::Summary,
            2 => {
                let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("Sondle-history.jsonl")
                    .save_file()
                else {
                    return;
                };
                Request::Export(dest)
            }
            3 => {
                if let Some(old) = &mut h.preserved {
                    old.clear();
                }
                h.events.clear();
                h.active = None;
                h.last = None;
                self.taste.stats.clear();
                for position in self.taste.episodes.values_mut() {
                    *position = 0;
                }
                self.cloud.history = false;
                ui.set_sync_history(false);
                Request::Delete
            }
            _ => return,
        };
        if !h.flush(&path) || !h.queue(&path, job) {
            ui.set_insight_summary("Storage busy. Try again.".into());
            return;
        }
        if n == 3 {
            self.edit(false, |q| {
                q.history.clear();
                true
            });
            self.list.history.clear();
            self.save(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_forward_playback_counts() {
        assert_eq!(elapsed(100, 225, 125), 125);
        for (a, b, t) in [
            (1, 1, 125),
            (800, 100, 125),
            (1, 25000, 125),
            (1, 4500, 4500),
        ] {
            assert_eq!(elapsed(a, b, t), 0)
        }
    }
    #[test]
    fn daily_counts_and_erase() {
        let mut db = Connection::open_in_memory().unwrap();
        schema(&db).unwrap();
        let row = Recording {
            id: "x".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: "Record".into(),
            source: "catalogue",
        };
        let events = ["start", "listened", "complete"].map(|kind| Event {
            at: 500,
            session: 100,
            track: row.clone(),
            kind,
            ms: if kind == "listened" { 65000 } else { 0 },
        });
        perform(&mut db, Request::Batch(events.into())).unwrap();
        assert!(
            perform(&mut db, Request::Summary)
                .unwrap()
                .contains("1 min")
        );
        perform(&mut db, Request::Delete).unwrap();
        assert!(
            perform(&mut db, Request::Summary)
                .unwrap()
                .contains("0 tracks")
        );
    }
}
