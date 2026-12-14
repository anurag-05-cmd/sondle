use super::{
    ComponentHandle, Duration, Entry, Item, ModelRc, PathBuf, SharedString, State, Studio,
    VecModel, mpsc,
    timeline::{Timeline, matches},
};
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub(super) fn client() -> Option<&'static reqwest::blocking::Client> {
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .https_only(true)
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
fn lookup(item: Item, album: String, duration: u64, online: bool) -> Lookup {
    if let Entry::File(path) = &item.entry {
        let path = PathBuf::from(path).with_extension("lrc");
        let file =
            std::fs::File::open(path).map_err(|_| "No matching .lrc beside the audio file")?;
        return Ok((Timeline::parse(&read(file)?), "Local LRC"));
    }
    if !online {
        return Err("Use Look up to send track details to LRCLIB");
    }
    if item.subtitle.is_empty() || item.title.is_empty() || duration == 0 || album.is_empty() {
        return Err("Missing album, artist or duration for exact match");
    }
    let mut url =
        reqwest::Url::parse("https://lrclib.net/api/get-cached").map_err(|_| "Invalid provider")?;
    url.query_pairs_mut()
        .append_pair("track_name", &item.title)
        .append_pair("artist_name", &item.subtitle)
        .append_pair("album_name", &album)
        .append_pair("duration", &((duration + 500) / 1000).to_string());
    static RETRY: Mutex<Option<Instant>> = Mutex::new(None);
    if RETRY
        .lock()
        .map_err(|_| "Provider unavailable")?
        .is_some_and(|at| at > Instant::now())
    {
        return Err("LRCLIB busy. Try later.");
    }
    let response = client()
        .ok_or("Network unavailable")?
        .get(url)
        .send()
        .map_err(|_| "Offline or timed out")?;
    if response.status().as_u16() == 429 {
        let seconds = response
            .headers()
            .get("Retry-After")
            .and_then(|x| x.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        *RETRY.lock().map_err(|_| "Provider unavailable")? =
            Instant::now().checked_add(Duration::from_secs(seconds.max(1)));
        return Err("LRCLIB busy. Try later.");
    }
    let missing = "No exact LRCLIB match";
    if !response.status().is_success() {
        return Err(missing);
    }
    let v: serde_json::Value = serde_json::from_str(&read(response)?).map_err(|_| missing)?;
    if !matches(&item.title, v["trackName"].as_str().unwrap_or_default())
        || !matches(&item.subtitle, v["artistName"].as_str().unwrap_or_default())
        || !matches(&album, v["albumName"].as_str().unwrap_or_default())
        || v["duration"]
            .as_f64()
            .is_none_or(|n| (n * 1000.0 - duration as f64).abs() > 1800.0)
    {
        return Err(missing);
    }
    let mut timeline = Timeline::parse(v["syncedLyrics"].as_str().unwrap_or_default());
    if timeline.lines.is_empty() {
        timeline = Timeline::parse(v["plainLyrics"].as_str().unwrap_or_default());
    }
    Ok((timeline, "LRCLIB"))
}

#[derive(Default)]
pub(super) struct Panel {
    entry: Option<Entry>,
    job: Option<(Entry, mpsc::Receiver<Lookup>)>,
    timeline: Timeline,
    offset: i32,
    start: usize,
    manual: bool,
    active: i32,
    due: bool,
    online: bool,
}
impl Panel {
    fn publish(&mut self, ui: &Studio, now: u64) {
        let t = &self.timeline;
        let active = t.active(now, self.offset);
        self.active = active;
        if !self.manual {
            self.start = active.saturating_sub(2).max(0) as usize;
        }
        let lines: Vec<SharedString> = t
            .lines
            .iter()
            .skip(self.start)
            .take(7)
            .map(|x| x.1.as_str().into())
            .collect();
        ui.set_verse(ModelRc::new(VecModel::from(lines)));
        ui.set_active_line(active - self.start as i32);
        ui.set_lyric_offset(self.offset);
        ui.set_timed(t.synced);
    }
}
fn lookup_finished(panel: &Panel) -> bool {
    panel
        .job
        .as_ref()
        .is_some_and(|(_, rx)| !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)))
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
                    let pending = p.job.take();
                    *p = Panel {
                        job: pending,
                        ..Panel::default()
                    };
                    ui.set_lyric_status("Choose a song first".into());
                }
            }
            -2 => {
                ui.set_wide_lyrics(!ui.get_wide_lyrics());
                ui.window().set_fullscreen(ui.get_wide_lyrics());
            }
            -3 if p.job.is_none() => {
                p.online = true;
                p.due = true;
            }
            -4 => p.offset = (p.offset - 100).max(-10000),
            -5 => p.offset = (p.offset + 100).min(10000),
            -6 => {
                p.manual = true;
                p.start = p.start.saturating_sub(6);
            }
            -7 => {
                p.manual = true;
                p.start = (p.start + 6).min(p.timeline.lines.len().saturating_sub(1));
            }
            -8 => p.manual = false,
            i if i >= 0 => {
                if let Some(time) = p.timeline.seek(i + p.start as i32, p.offset) {
                    p.manual = false;
                    self.seek_to(time);
                }
                return;
            }
            _ => return,
        }
        p.publish(ui, now);
        self.tick_lyrics(ui);
    }
    pub(super) fn tick_lyrics(&mut self, ui: &Studio) {
        if !ui.get_show_lyrics() {
            if lookup_finished(&self.lyrics) {
                self.lyrics.job = None;
            }
            return;
        }
        let now = self.position_ms();
        let duration = self.duration();
        let p = &mut self.lyrics;
        let current = self.list.current.as_ref();
        if current.map(|i| &i.entry) != p.entry.as_ref()
            || current.is_none() && !p.timeline.lines.is_empty()
        {
            p.entry = current.map(|i| i.entry.clone());
            p.timeline = Timeline::default();
            p.manual = false;
            p.offset = 0;
            p.due = true;
            p.online = false;
            p.publish(ui, now);
            ui.set_lyric_status("Loading lyrics…".into());
        }
        if let Some((entry, rx)) = &p.job {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Lyrics unavailable"),
            };
            if Some(entry) == p.entry.as_ref() && !p.due {
                match result {
                    Ok((t, label)) if !t.lines.is_empty() => {
                        p.timeline = t;
                        ui.set_lyric_status(label.into());
                    }
                    Ok(_) => ui.set_lyric_status("No lyrics found".into()),
                    Err(message) => ui.set_lyric_status(message.into()),
                }
                p.publish(ui, now);
            }
            p.job = None;
        }
        let Some(item) = current else {
            if p.due {
                ui.set_lyric_status("Choose a song first".into());
                p.due = false;
            }
            return;
        };
        if p.due {
            p.due = false;
            let album = self
                .known
                .iter()
                .find(|r| r.item.entry == item.entry)
                .map(|r| r.album.clone())
                .unwrap_or_default();
            let item = item.clone();
            let online = p.online;
            let ms = duration.or(item.duration_ms).unwrap_or_default();
            let (tx, rx) = mpsc::sync_channel(1);
            p.job = Some((item.entry.clone(), rx));
            ui.set_lyric_status("Checking lyrics…".into());
            std::thread::spawn(move || {
                let _ = tx.send(lookup(item, album, ms, online));
            });
        } else if p.active != p.timeline.active(now, p.offset) {
            p.publish(ui, now);
        }
    }
}
