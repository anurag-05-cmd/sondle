mod personal {
    include!("personal.rs");
}
use super::accounts;
use super::{
    CollectionRef, Document, Duration, Entry, Instant, Item, MAX_LIKES, MAX_PLAYLIST_TRACKS,
    MAX_PLAYLISTS, MAX_SAVED_COLLECTIONS, SavedList, State, Studio, catalog, from_json,
    lyrics::client, mpsc,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;

type Result<T> = std::result::Result<T, &'static str>;
type Rows = BTreeMap<String, Value>;

fn call(route: &str, token: &str, body: Value) -> Result<Value> {
    let base = super::updates::sync_service()?;
    let mut req = client()
        .ok_or("No network")?
        .post(format!("{base}/v1/{route}"))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    if !token.is_empty() {
        req = req.bearer_auth(token);
    }
    let response = req.send().map_err(|_| "Offline")?;
    let status = response.status();
    let mut bytes = Vec::new();
    response
        .take(512 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| "Interrupted")?;
    let row: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid response")?;
    if !status.is_success() {
        return Err(match row["error"].as_str() {
            Some("authorization_pending") => "Pending",
            Some("slow_down") => "Slow down",
            Some("expired_token") => "Code expired. Sign in again.",
            Some("access_denied") => "GitHub authorization declined.",
            _ if status.as_u16() == 401 => "Sign in again",
            _ if status.as_u16() == 429 => "Rate limited",
            _ if status.as_u16() == 413 => "Storage limit",
            _ if status.is_server_error() => "Server unavailable",
            _ => "Request rejected",
        });
    }
    Ok(row)
}
fn fingerprint(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string().as_bytes()))
}
fn playlist_key(name: &str) -> String {
    format!("list:{:x}", Sha256::digest(name.as_bytes()))
}
fn encode(item: &Item) -> Option<Value> {
    let Entry::External(id) = &item.entry else {
        return None;
    };
    Some(
        json!({"id":id,"title":item.title,"artist":item.subtitle,"ms":item.duration_ms.unwrap_or(0)}),
    )
}
fn decode(v: &Value) -> Option<Item> {
    let mut item = from_json(v)?;
    item.duration_ms = v["ms"].as_u64().filter(|x| (1..=86400000).contains(x));
    Some(item)
}
fn records(v: &Value, history: bool, skipped: &mut std::collections::BTreeSet<String>) -> Rows {
    let mut rows = Rows::new();
    for (field, key) in [("likes", "like"), ("history", "history")] {
        if key == "history" && !history {
            continue;
        }
        for item in v[field]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .filter_map(from_json)
        {
            if let Some(value) = encode(&item) {
                rows.insert(
                    format!("{key}:{}", value["id"].as_str().unwrap_or_default()),
                    value,
                );
            }
        }
    }
    'lists: for list in v["playlists"].as_array().into_iter().flatten() {
        let Some(name) = list["name"].as_str() else {
            continue;
        };
        let mut items = Vec::new();
        for item in list["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(from_json)
        {
            if let Some(track) = encode(&item) {
                items.push(track);
            }
            if items.len() > 256 {
                skipped.insert(playlist_key(name));
                continue 'lists;
            }
        }
        let value = json!({"name":name,"items":items});
        if value.to_string().len() > 16384 {
            skipped.insert(playlist_key(name));
            continue;
        }
        rows.insert(playlist_key(name), value);
    }
    for c in v["collections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(CollectionRef::from_json)
    {
        if c.album || c.is_artist() {
            let kind = if c.album { "album" } else { "artist" };
            rows.insert(
                format!("{kind}:{}", c.id),
                json!({"title":c.title,"artist":c.artist}),
            );
        }
    }
    for id in v["hidden"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        rows.insert(format!("hidden:{id}"), json!(true));
    }
    if history && let Some(stats) = v["listening"].as_object() {
        for (id, s) in stats {
            rows.insert(format!("stats:{id}"), s.clone());
        }
    }
    for key in ["volume", "autoplay"] {
        rows.insert(format!("settings:{key}"), v[key].clone());
    }
    rows
}

fn projected_changes(
    doc: &Value,
    history: bool,
) -> (Vec<Value>, std::collections::BTreeSet<String>) {
    let mut skipped = std::collections::BTreeSet::new();
    let rows = records(doc, history, &mut skipped);
    let mut mirror = doc["cloud"]["mirror"].clone();
    // An oversized local playlist is still present. Do not synthesize a deletion.
    if let Some(m) = mirror.as_object_mut() {
        m.retain(|key, _| !skipped.contains(key));
    }
    (changes(rows, &mirror, history), skipped)
}

fn private(key: &str) -> bool {
    key.starts_with("history:") || key.starts_with("stats:")
}

fn changes(mut rows: Rows, mirror: &Value, history: bool) -> Vec<Value> {
    if let Some(values) = mirror.as_object() {
        for (key, old) in values {
            if !old[1].is_null() && (history || !private(key)) {
                rows.entry(key.clone()).or_insert(Value::Null);
            }
        }
    }
    let mut size = 0;
    rows.into_iter()
        .filter_map(|(key, value)| {
            let prior = &mirror[key.as_str()];
            if prior[1].as_str() == Some(fingerprint(&value).as_str()) {
                return None;
            }
            let base = prior[0].as_u64().unwrap_or(0);
            Some(json!({"key":key,"value":value,"base":base}))
        })
        .take(16)
        .take_while(|v| {
            size += v.to_string().len() + 1;
            size < 63000
        })
        .collect()
}

pub(super) fn probe(doc: Value) -> usize {
    changes(
        records(&doc, false, &mut Default::default()),
        &Value::Null,
        false,
    )
    .len()
}

fn vault(account: &str) -> String {
    format!("SondleAudioV2/Sync/{}", fingerprint(&json!(account)))
}
fn session(v: &Value) -> Option<(&str, &str, &str)> {
    let token = v["token"].as_str()?;
    let login = v["login"].as_str()?;
    let id = v["account"].as_str()?;
    (token.len() == 64
        && token.bytes().all(|b| b.is_ascii_hexdigit())
        && !id.is_empty()
        && !login.is_empty())
    .then_some((token, login, id))
}
enum Reply {
    Personal(personal::Saved),
    PersonalDeleted,
    Device(Value),
    Session(Value),
    Batch(Value, std::collections::BTreeSet<String>),
    Logout,
    Deleted,
    Exported,
}
#[derive(Default)]
pub(super) struct Cloud {
    token: String,
    account: String,
    device: String,
    interval: u64,
    expires: Option<Instant>,
    job: Option<mpsc::Receiver<Result<Reply>>>,
    due: Option<Instant>,
    failures: u8,
    pub history: bool,
    pub metadata: Value,
    pub personal: Value,
    pub manual: bool,
    revision: u64,
    submitted: u64,
}
impl Cloud {
    pub fn changed(&mut self) {
        self.revision += 1;
        if !self.manual && (!self.token.is_empty() || self.personal.is_object()) {
            self.due = Some(Instant::now() + Duration::from_secs(15));
        }
    }
    fn start(&mut self, task: impl FnOnce() -> Result<Reply> + Send + 'static) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.job = Some(rx);
        self.submitted = self.revision;
        self.due = None;
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
    }
    fn remember(&mut self, key: &str, seq: u64, value: &Value) {
        self.metadata["mirror"][key] = json!([
            seq,
            if value.is_null() {
                None
            } else if key == "settings:volume" {
                // Compare the value in the same representation as the saved f32.
                value.as_f64().map(|n| fingerprint(&json!(n as f32)))
            } else {
                Some(fingerprint(value))
            }
        ]);
    }
}

impl State {
    pub(super) fn restore_cloud(&mut self, ui: &Studio) {
        if self.fixture || self.library_blocked {
            return;
        }
        let c = &mut self.cloud;
        if c.personal.is_object() {
            ui.set_cloud_status("Personal storage connected.".into());
            if !c.manual {
                c.due = Some(Instant::now() + Duration::from_secs(10));
            }
            return;
        }
        let Some(id) = c.metadata["account"].as_str() else {
            return;
        };
        let Some(v) =
            accounts::read(&vault(id)).and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            return;
        };
        let Some((token, login, account)) = session(&v) else {
            return;
        };
        if account != id {
            return;
        }
        c.token = token.to_owned();
        c.account = account.to_owned();
        ui.set_account_name(login.into());
        if c.manual {
            ui.set_cloud_status("Manual backup enabled.".into());
        } else {
            ui.set_cloud_status("Checking your backup…".into());
            c.due = Some(Instant::now());
        }
    }
    fn merge_cloud(&mut self, row: &Value) {
        let Some((kind, id)) = row["key"].as_str().and_then(|s| s.split_once(':')) else {
            return;
        };
        let v = &row["value"];
        if !self.cloud.history && private(row["key"].as_str().unwrap_or_default()) {
            return;
        }
        match kind {
            "like" | "history" if catalog::valid_id(id) => {
                let e = Entry::External(id.into());
                if kind == "like" {
                    if v.is_null() {
                        self.likes.retain(|i| i.entry != e);
                    } else if !self.likes.iter().any(|i| i.entry == e)
                        && self.likes.len() < MAX_LIKES
                        && let Some(i) = decode(v)
                    {
                        self.likes.push(i);
                    }
                } else {
                    self.list.history.retain(|i| i.entry != e);
                    if let Some(i) = decode(v) {
                        self.list.history.push_front(i);
                        self.list.history.truncate(crate::playlist::LIMIT);
                    }
                }
            }
            "list" => {
                let key = format!("list:{id}");
                let index = self
                    .playlists
                    .iter()
                    .position(|l| playlist_key(&l.name) == key);
                if v.is_null() {
                    if let Some(n) = index {
                        self.playlists.remove(n);
                        self.detail = None;
                    }
                    return;
                }
                let Some(name) = v["name"].as_str().filter(|s| playlist_key(s) == key) else {
                    return;
                };
                let items = v["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(decode)
                    .take(MAX_PLAYLIST_TRACKS)
                    .collect();
                if let Some(n) = index {
                    self.playlists[n].items = items;
                } else if self.playlists.len() < MAX_PLAYLISTS {
                    self.playlists.push(SavedList {
                        name: name.into(),
                        description: String::new(),
                        cover: None,
                        items,
                    });
                }
            }
            "album" | "artist" => {
                self.saved_collections.retain(|r| r.id != id);
                if self.saved_collections.len() < MAX_SAVED_COLLECTIONS
                    && let Some(c) = CollectionRef::from_json(&json!({
                    "id":id,"album":kind=="album","title":v["title"],"artist":v["artist"]}))
                {
                    self.saved_collections.push(c);
                }
            }
            "stats" if catalog::valid_id(id) => {
                if v.is_null() {
                    self.taste.stats.remove(id);
                } else if let Ok(stats) = serde_json::from_value(v.clone()) {
                    self.taste.stats.insert(id.into(), stats);
                }
            }
            "hidden" if catalog::valid_id(id) => {
                if v == true {
                    self.taste.hidden.insert(id.into());
                } else {
                    self.taste.hidden.remove(id);
                }
            }
            "settings" if id == "volume" => {
                if let Some(n) = v.as_f64() {
                    self.volume = n.clamp(0., 1.) as f32;
                }
            }
            "settings" if id == "autoplay" => {
                if let Some(b) = v.as_bool() {
                    self.autoplay = b;
                }
            }
            _ => {}
        }
    }
    pub(super) fn cloud_action(&mut self, ui: &Studio, action: i32) {
        if (20..=27).contains(&action) {
            self.personal_action(ui, action);
            return;
        }
        if action == 17 && !self.cloud.device.is_empty() {
            self.cloud.job = None;
            self.cloud.device.clear();
            self.cloud.due = None;
            ui.set_device_code("".into());
            ui.set_cloud_status("Sign-in cancelled".into());
            return;
        }
        if self.cloud.job.is_some() || self.fixture {
            return;
        }
        if self.library_blocked {
            ui.set_cloud_status("Library is read-only".into());
            return;
        }
        if action == 15 && self.history_log.disabled {
            ui.set_cloud_status("Enable local listening history before backing it up.".into());
            return;
        }
        if action == 15 {
            self.cloud.history = !self.cloud.history;
            if self.cloud.history {
                self.cloud.metadata["cursor"] = json!(0);
            }
            ui.set_sync_history(self.cloud.history);
            self.save(ui);
            return;
        }
        if self.downloads.offline || self.cloud.personal.is_object() {
            ui.set_cloud_status(
                "Legacy backup unavailable in offline mode or with personal backup.".into(),
            );
            return;
        }
        if action == 11 && self.save_library().is_err() {
            self.cloud.due = None;
            ui.set_cloud_status("Could not save before syncing".into());
            return;
        }
        let c = &mut self.cloud;
        let token = c.token.clone();
        let account = c.account.clone();
        match action {
            10 if token.is_empty() => {
                if !c.device.is_empty() {
                    accounts::browser("https://github.com/login/device");
                    return;
                }
                ui.set_cloud_status("Requesting device code…".into());
                c.start(|| call("login", "", json!({})).map(Reply::Device));
            }
            16 if !c.device.is_empty() => {
                let code = c.device.clone();
                c.start(move || call("login", "", json!({"code":code})).map(Reply::Session));
            }
            11 if !token.is_empty() => {
                let Some(path) = self.library_path.clone() else {
                    return;
                };
                let history = c.history;
                ui.set_cloud_status("Syncing library…".into());
                c.start(move || {
                    if std::fs::metadata(&path).map_err(|_| "Storage error")?.len()
                        > 4 * 1024 * 1024
                    {
                        return Err("Library exceeds local sync limit");
                    }
                    let doc = Document::Library
                        .load(&path, false)
                        .ok()
                        .flatten()
                        .ok_or("Storage error")?;
                    let metadata = &doc["cloud"];
                    let cursor = metadata["cursor"].as_u64().unwrap_or(0);
                    let (batch, skipped) = projected_changes(&doc, history);
                    let sent = batch.len();
                    drop(doc);
                    let mut reply = call("sync", &token, json!({"cursor":cursor,"changes":batch}))?;
                    reply["sent"] = json!(sent);
                    Ok(Reply::Batch(reply, skipped))
                });
            }
            12 if !token.is_empty() => {
                c.start(move || call("logout", &token, json!({})).map(|_| Reply::Logout))
            }
            13 if !token.is_empty() => c.start(move || {
                call("delete", &token, json!({"confirm":account})).map(|_| Reply::Deleted)
            }),
            14 if !token.is_empty() => {
                let Some(path) = rfd::FileDialog::new()
                    .set_file_name("Sondle-export.json")
                    .save_file()
                else {
                    return;
                };
                c.start(move || {
                    let mut cursor = 0;
                    use std::io::Write;
                    let file = std::fs::File::create_new(&path)
                        .map_err(|_| "Choose a new export filename")?;
                    let mut out = std::io::BufWriter::new(file);
                    out.write_all(b"[").map_err(|_| "Export failed")?;
                    let mut first = true;
                    loop {
                        let doc = call("sync", &token, json!({"cursor":cursor,"changes":[]}))?;
                        let page = doc["page"].as_array().ok_or("Missing page")?;
                        for row in page {
                            if !first {
                                out.write_all(b",").map_err(|_| "Export failed")?;
                            }
                            first = false;
                            serde_json::to_writer(&mut out, row).map_err(|_| "Export failed")?;
                        }
                        if doc["more"] != true {
                            break;
                        }
                        cursor = doc["cursor"]
                            .as_u64()
                            .filter(|v| *v > cursor)
                            .ok_or("Invalid cursor")?;
                        std::thread::sleep(Duration::from_millis(1200));
                    }
                    out.write_all(b"]")
                        .and_then(|()| out.flush())
                        .map_err(|_| "Export failed")?;
                    Ok(Reply::Exported)
                });
            }
            _ => {}
        }
    }
    pub(super) fn poll_cloud(&mut self, ui: &Studio) {
        let c = &mut self.cloud;
        let Some(rx) = &c.job else {
            if c.due.is_some_and(|t| Instant::now() >= t) {
                if self.downloads.offline && !c.personal["folder"].is_string() {
                    return;
                }
                if !c.device.is_empty() {
                    if c.expires.is_some_and(|t| Instant::now() >= t) {
                        c.device.clear();
                        c.due = None;
                        ui.set_device_code("".into());
                        ui.set_cloud_status("Code expired".into());
                    } else {
                        self.cloud_action(ui, 16);
                    }
                } else if (!c.token.is_empty() || c.personal.is_object())
                    && self.search.is_none()
                    && self.remote_job.is_none()
                    && !matches!(
                        self.snapshot.as_ref().map(|s| &s.phase),
                        Some(
                            super::PlaybackPhase::Opening
                                | super::PlaybackPhase::Seeking
                                | super::PlaybackPhase::Recovering
                        )
                    )
                {
                    if c.personal.is_object() {
                        self.personal_action(ui, 22);
                    } else {
                        self.cloud_action(ui, 11);
                    }
                }
            }
            return;
        };
        let answer = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Sync worker stopped"),
        };
        c.job = None;
        if answer.is_ok() {
            c.failures = 0;
        }
        match answer {
            Ok(Reply::Personal(result)) => self.apply_personal(ui, result),
            Ok(Reply::PersonalDeleted) => {
                c.personal = Value::Null;
                self.save(ui);
                self.refresh_backup(ui);
                ui.set_cloud_status("Personal backup deleted. This library is unchanged.".into());
            }
            Ok(Reply::Device(v)) => {
                c.interval = v["interval"].as_u64().unwrap_or(5).clamp(5, 60);
                c.device = v["code"].as_str().unwrap_or_default().into();
                let display = v["display"].as_str().unwrap_or_default();
                if c.device.is_empty() || display.is_empty() {
                    c.device.clear();
                    ui.set_cloud_status("GitHub did not issue a code. Try again.".into());
                    return;
                }
                ui.set_device_code(display.into());
                c.expires = Some(
                    Instant::now()
                        + Duration::from_secs(v["expires"].as_u64().unwrap_or(900).min(900)),
                );
                c.due = Some(Instant::now() + Duration::from_secs(c.interval));
                ui.set_cloud_status(
                    if accounts::browser("https://github.com/login/device") {
                        "Enter this code in GitHub. Sondle will continue automatically."
                    } else {
                        "Open github.com/login/device and enter this code."
                    }
                    .into(),
                );
            }
            Ok(Reply::Session(v)) => {
                c.device.clear();
                ui.set_device_code("".into());
                let Some((token, login, id)) = session(&v) else {
                    ui.set_cloud_status("Invalid session. Sign in again.".into());
                    return;
                };
                c.account = id.into();
                if c.metadata["account"]
                    .as_str()
                    .is_some_and(|id| id != c.account)
                {
                    ui.set_cloud_status("This library is linked to a different account".into());
                    return;
                }
                c.token = token.into();
                ui.set_session_saved(accounts::store(&vault(id), v.to_string().as_bytes()));
                c.metadata["account"] = json!(c.account);
                ui.set_account_name(login.into());
                c.due = Some(Instant::now());
            }
            Ok(Reply::Batch(v, skipped)) => {
                if c.revision != c.submitted {
                    c.due = Some(Instant::now() + Duration::from_secs(2));
                    return;
                }
                let mut again = v["more"] == true || v["sent"].as_u64().unwrap_or(0) > 0;
                let mut conflict = false;
                if let Some(accepted) = v["accepted"].as_array() {
                    conflict = accepted.iter().any(Value::is_null);
                }
                for row in v["page"].as_array().into_iter().flatten() {
                    let Some(key) = row["key"].as_str() else {
                        return;
                    };
                    let seq = row["seq"].as_u64().unwrap_or(0);
                    if !self.cloud.history && private(key) {
                        continue;
                    }
                    if self.cloud.metadata["mirror"][key][0]
                        .as_u64()
                        .is_some_and(|previous| seq <= previous)
                    {
                        continue;
                    }
                    if !skipped.contains(key) {
                        self.merge_cloud(row);
                    }
                    self.cloud.remember(key, seq, &row["value"]);
                }
                self.cloud.metadata["cursor"] = v["cursor"].clone();
                if conflict && v["more"] != true && v["page"].as_array().is_some_and(Vec::is_empty)
                {
                    again = false;
                    ui.set_cloud_status("Conflict. Check library before retrying".into());
                } else {
                    ui.set_cloud_status(
                        if again {
                            "Syncing changes…"
                        } else if !skipped.is_empty() {
                            "Partial backup. Split playlists above 256 tracks or 16 KiB."
                        } else {
                            self.cloud.metadata["at"] = json!(personal::stamp());
                            self.refresh_backup(ui);
                            "Library synced"
                        }
                        .into(),
                    );
                }
                if self.save_library().is_err() {
                    ui.set_cloud_status("Could not save sync state".into());
                    return;
                }
                if again {
                    self.cloud.due = Some(Instant::now() + Duration::from_millis(1200));
                }
                ui.set_volume(self.volume);
                self.deferred_render = true;
            }
            Ok(result @ (Reply::Logout | Reply::Deleted)) => {
                if matches!(result, Reply::Deleted) {
                    c.metadata = Value::Null;
                }
                accounts::forget(&vault(&c.account));
                c.token.clear();
                c.account.clear();
                c.due = None;
                ui.set_account_name("".into());
                ui.set_cloud_status("Signed out".into());
                self.save(ui);
                self.refresh_backup(ui);
            }
            Ok(Reply::Exported) => ui.set_cloud_status("Export saved".into()),
            Err(msg @ ("Pending" | "Slow down")) => {
                if msg == "Slow down" {
                    c.interval += 5;
                }
                c.due = Some(Instant::now() + Duration::from_secs(c.interval));
            }
            Err(e) => {
                let retry = matches!(
                    e,
                    "Rate limited" | "Offline" | "Interrupted" | "Server unavailable"
                );
                if !c.device.is_empty() && !retry {
                    c.device.clear();
                    ui.set_device_code("".into());
                }
                if e == "Sign in again" && !c.token.is_empty() {
                    accounts::forget(&vault(&c.account));
                    c.token.clear();
                    c.device.clear();
                    ui.set_account_name("".into());
                }
                if retry && ((!c.token.is_empty() && !c.manual) || !c.device.is_empty()) {
                    c.failures = (c.failures + 1).min(8);
                    c.due = Some(
                        Instant::now()
                            + Duration::from_secs(if e == "Rate limited" {
                                65
                            } else {
                                (5 << c.failures).max(c.interval)
                            }),
                    );
                }
                if c.personal.is_object() && !c.manual && c.due.is_none() {
                    c.due = Some(Instant::now() + Duration::from_secs(600));
                }
                ui.set_cloud_status(e.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_session_identity() {
        let mut v = json!({"account":"profile","login":"listener","token":"a".repeat(64)});
        assert!(session(&v).is_some());
        v["token"] = json!("broken");
        assert!(session(&v).is_none());
        assert_ne!(vault("one"), vault("two"));
    }
    #[test]
    fn incremental_diff_handles_opt_out_and_delete() {
        let mirror = json!({"settings:volume":[1,fingerprint(&json!(0.5))],"like:AAAAAAAAAAA":[2,"old"],"history:BBBBBBBBBBB":[3,"old"]});
        let rows = Rows::from([("settings:volume".into(), json!(0.5))]);
        assert_eq!(
            changes(rows.clone(), &mirror, false),
            vec![json!({"key":"like:AAAAAAAAAAA","base":2,"value":null})]
        );
        assert_eq!(changes(rows, &mirror, true).len(), 2);
    }
    #[test]
    fn unchanged_volume_settles_after_json_round_trip() {
        let key = "settings:volume";
        for (wire, stored) in [(json!(0), 0.0_f32), (json!(1), 1.0), (json!(0.375), 0.375)] {
            let mut cloud = Cloud::default();
            cloud.remember(key, 12, &wire);
            let rows = Rows::from([(key.into(), json!(stored))]);
            assert!(changes(rows, &cloud.metadata["mirror"], false).is_empty());
            let edited = Rows::from([(key.into(), json!(0.25))]);
            assert_eq!(
                changes(edited, &cloud.metadata["mirror"], false),
                vec![json!({"key":key,"base":12,"value":0.25})]
            );
        }
    }
    #[test]
    fn oversized_import_never_deletes_cloud_copy_or_blocks_other_changes() {
        let key = playlist_key("Large");
        for (count, title) in [(257, "A".to_string()), (100, "a".repeat(200))] {
            let track = json!({"id":"AAAAAAAAAAA","title":title,"artist":"Artist"});
            let doc = json!({"cloud":{"mirror":{(key.clone()):[2,"old"]}},"volume":0.3,"autoplay":true,"playlists":[{"name":"Large","items":vec![track;count]}]});
            let (batch, skipped) = projected_changes(&doc, false);
            assert!(skipped.contains(&key));
            assert_eq!(batch.len(), 2);
            assert!(
                batch
                    .iter()
                    .all(|r| r["key"].as_str().unwrap().starts_with("settings:"))
            );
        }
    }
    #[test]
    fn excludes_urls_and_local_files() {
        let doc = json!({"likes":[{"id":"AAAAAAAAAAA","title":"Song","artist":"Artist","artwork":"https://example.org/private"},{"path":"C:/local"}],"history":[{"id":"BBBBBBBBBBB","title":"Other"}],"autoplay":true,"volume":0.5});
        let rows = records(&doc, false, &mut Default::default());
        assert_eq!(rows.len(), 3);
        assert!(!format!("{rows:?}").contains("private"));
    }
}
