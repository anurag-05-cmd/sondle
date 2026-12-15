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
        let path = PathBuf::from(path).with_extension("lrc");
        let file =
            std::fs::File::open(path).map_err(|_| "No matching .lrc beside the audio file")?;
        return Ok((Timeline::parse(&read(file)?), "Local LRC"));
    }
    if cancelled.load(Ordering::Acquire) {
        return Err("Lookup cancelled");
    }
    let result = recording_lookup(&item, &album, cancelled, |candidate| {
        lrclib(candidate, &album, duration)
    });
    with_captions(result, &item.entry, cancelled, |id| {
        captions::lookup(id, duration, cancelled, false)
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
    Ok((timeline, "LRCLIB"))
}

#[derive(Default)]
pub(super) struct Panel {
    entry: Option<Entry>,
    job: Option<(Entry, mpsc::Receiver<Lookup>)>,
    timeline: Timeline,
    english: Option<Timeline>,
    english_selected: bool,
    request_english: bool,
    original_source: &'static str,
    offset: i32,
    start: usize,
    manual: bool,
    active: i32,
    due: bool,
    online: bool,
    cancelled: Arc<AtomicBool>,
}
impl Panel {
    fn publish(&mut self, ui: &Studio, now: u64) {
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
        } else if !t.lines.is_empty()
            && matches!(self.entry, Some(Entry::External(_)))
            && self.online
            && !self.request_english
        {
            "Find English"
        } else {
            ""
        };
        ui.set_lyric_switch(switch.into());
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
                    p.cancelled.store(true, Ordering::Release);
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
            -3 if p.job.is_none() || p.cancelled.load(Ordering::Acquire) => {
                p.request_english = false;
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
            -9 if p.job.is_none() => {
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
                    p.timeline.toggle();
                } else if matches!(p.entry, Some(Entry::External(_))) && p.online {
                    p.request_english = true;
                    p.due = true;
                }
                p.start = 0;
                p.manual = false;
            }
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
            p.cancelled.store(true, Ordering::Release);
            p.entry = current.map(|i| i.entry.clone());
            p.timeline = Timeline::default();
            p.english = None;
            p.english_selected = false;
            p.request_english = false;
            p.original_source = "";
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
                Err(mpsc::TryRecvError::Empty) => {
                    if p.active != p.timeline.active(now, p.offset) {
                        p.publish(ui, now);
                    }
                    return;
                }
                Err(_) => Err("Lyrics unavailable"),
            };
            if Some(entry) == p.entry.as_ref() && !p.due && !p.cancelled.load(Ordering::Acquire) {
                match result {
                    Ok((t, label)) if !t.lines.is_empty() => {
                        p.manual = false;
                        p.start = 0;
                        if p.request_english {
                            p.english = Some(std::mem::replace(&mut p.timeline, t));
                            p.english_selected = true;
                        } else {
                            p.english = None;
                            p.english_selected = false;
                            p.original_source = label;
                            p.timeline = t;
                        }
                        ui.set_lyric_status(label.into());
                    }
                    Ok(_) => ui.set_lyric_status("No lyrics found".into()),
                    Err(message) => ui.set_lyric_status(message.into()),
                }
                p.request_english = false;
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
            if !p.online && !matches!(item.entry, Entry::File(_)) {
                ui.set_lyric_status(
                    if matches!(item.entry, Entry::External(_)) {
                        "Look up lyrics on LRCLIB, then YouTube captions if needed."
                    } else {
                        "Look up lyrics on LRCLIB."
                    }
                    .into(),
                );
                return;
            }
            let album = self
                .known
                .iter()
                .find(|r| r.item.entry == item.entry)
                .map(|r| r.album.clone())
                .unwrap_or_default();
            let item = item.clone();
            p.cancelled = Arc::new(AtomicBool::new(false));
            let cancelled = p.cancelled.clone();
            let ms = duration.or(item.duration_ms).unwrap_or_default();
            let (tx, rx) = mpsc::sync_channel(1);
            p.job = Some((item.entry.clone(), rx));
            let english = p.request_english;
            ui.set_lyric_status(
                if english {
                    "Checking English captions…"
                } else {
                    "Checking lyrics…"
                }
                .into(),
            );
            std::thread::spawn(move || {
                let _ = tx.send(if english && let Entry::External(id) = &item.entry {
                    captions::lookup(id, ms, &cancelled, true)
                } else {
                    lookup(item, album, ms, &cancelled)
                });
            });
        } else if p.active != p.timeline.active(now, p.offset) {
            p.publish(ui, now);
        }
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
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
