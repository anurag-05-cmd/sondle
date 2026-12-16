// Personal backups never pass through Sondle's shared GitHub service.
use super::{
    Document, Duration, Reply, Result, Rows, State, Studio, Value, accounts, fingerprint, json,
    playlist_key, private, records,
};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
mod d1 {
    include!("personal_d1.rs");
}

const LIMIT: usize = 1_048_576;
const FILE: &str = "Sondle.backup.json";
pub(super) fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
// Gregorian calendar from Unix days (civil_from_days by Howard Hinnant).
fn display_time(t: u64) -> String {
    if t == 0 || t > 253402300799 {
        return "No completed backup".into();
    }
    let z = t / 86400 + 719468;
    let era = z / 146097;
    let doe = z % 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = (mp + 2) % 12 + 1;
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}  {:02}:{:02} UTC",
        t / 3600 % 24,
        t / 60 % 60
    )
}

fn project(doc: &Value, history: bool) -> Rows {
    let mut rows = records(doc, history, &mut Default::default());
    rows.insert("prefs:zoom".into(), doc["ui_zoom"].clone());
    rows.insert(
        "prefs:order".into(),
        Value::Array(
            doc["playlists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["name"].as_str().map(|s| Value::String(playlist_key(s))))
                .collect(),
        ),
    );
    // Use the full personal store limit, not the legacy Worker's per-playlist cap.
    for list in doc["playlists"].as_array().into_iter().flatten() {
        if let Some(name) = list["name"].as_str() {
            let items = list["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(super::from_json)
                .filter_map(|i| super::encode(&i))
                .collect::<Vec<_>>();
            rows.insert(playlist_key(name), json!({"name":name,"items":items}));
        }
    }
    if doc["audio"].is_object() {
        rows.insert(
            "prefs:audio".into(),
            json!({"profile":doc["audio"]["profile"],"saved":doc["audio"]["saved"]}),
        );
    }
    rows
}

fn load_folder(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    match fs::File::open(path) {
        Ok(f) => {
            f.take(6_291_457)
                .read_to_end(&mut bytes)
                .map_err(|_| "Cannot read the backup.")?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({"version":"sondle/1","rev":0,"current":"{}"}));
        }
        Err(_) => return Err("Backup folder unavailable."),
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| "Corrupt backup. File preserved.")?;
    if v["version"] != "sondle/1" || !v["rev"].is_u64() || !v["current"].is_string() {
        return Err("Unrecognized backup. File preserved.");
    }
    Ok(v)
}
enum Store {
    Folder(PathBuf),
    Cloud(d1::Database),
}
impl Store {
    fn read(&self, previous: bool) -> Result<(u64, String)> {
        match self {
            Self::Cloud(db) => db.load(previous),
            Self::Folder(path) => {
                let v = load_folder(path)?;
                let rev = v["rev"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_sub(u64::from(previous));
                let data = v[if previous { "previous" } else { "current" }]
                    .as_str()
                    .unwrap_or("{}");
                Ok((rev, data.to_owned()))
            }
        }
    }
    fn write(&self, rev: u64, patch: &Rows, data: &str, now: u64) -> Result<()> {
        match self {
            Self::Cloud(db) => db.write(rev, &json!(patch).to_string(), now),
            Self::Folder(path) => {
                let old = load_folder(path)?;
                if old["rev"] != rev {
                    return Err("The backup changed on another device. Retry.");
                }
                let next = rev.checked_add(1).ok_or("Invalid revision.")?;
                let v = json!({"version":"sondle/1","rev":next,"saved":now,"current":data,"previous":old["current"]});
                let bytes = serde_json::to_vec(&v).map_err(|_| "Cannot encode backup.")?;
                if bytes.len() > 6_291_456 {
                    return Err("Backup exceeds file limit.");
                }
                Document::Library
                    .save(path, &bytes)
                    .map_err(|_| "Could not save to this folder.")
            }
        }
    }
}
pub(super) struct Saved {
    meta: Value,
    incoming: Rows,
    restored: bool,
    conflict: bool,
}
fn revision(
    local: Rows,
    mut remote: Rows,
    base: &Value,
    restore: bool,
    history: bool,
) -> (Rows, Rows, Rows, bool) {
    let mut patch = Rows::new();
    let mut incoming = Rows::new();
    let mut conflict = false;
    let keys = local
        .keys()
        .chain(remote.keys())
        .chain(base.as_object().into_iter().flat_map(|v| v.keys()))
        .cloned()
        .collect::<BTreeSet<_>>();
    for key in keys {
        if !history && private(&key) {
            continue;
        }
        let now = local.get(&key);
        let cloud = remote.get(&key);
        let prior = base.get(&key).and_then(Value::as_str);
        if now == cloud {
            continue;
        }
        if restore {
            // Restore is read-only on the service and keeps newer local-only items.
            if let Some(v) = cloud {
                incoming.insert(key, v.clone());
            }
            continue;
        }
        let uploaded = cloud.map(fingerprint);
        let edited = now.map(fingerprint);
        if uploaded.as_deref() != prior {
            conflict |= edited.as_deref() != prior && prior.is_some();
            incoming.insert(key, cloud.cloned().unwrap_or(Value::Null));
        } else {
            let value = now.cloned().unwrap_or(Value::Null);
            if value.is_null() {
                remote.remove(&key);
            } else {
                remote.insert(key.clone(), value.clone());
            }
            patch.insert(key, value);
        }
    }
    (remote, patch, incoming, conflict)
}

fn run(path: PathBuf, mut meta: Value, action: i32, history: bool) -> Result<Reply> {
    let store = if let Some(folder) = meta["folder"].as_str() {
        let dir = Path::new(folder);
        if !dir.is_absolute() || !dir.is_dir() {
            return Err("Backup folder unavailable.");
        }
        Store::Folder(dir.join(FILE))
    } else {
        let db = d1::Database::open(&meta["d1"], action == 20)?;
        meta["d1"] = db.binding.clone();
        Store::Cloud(db)
    };
    if action == 26 {
        match store {
            Store::Cloud(db) => {
                db.clear(meta["rev"].as_u64().ok_or("Missing backup revision.")?)?
            }
            Store::Folder(dest) => {
                let current = load_folder(&dest)?;
                if current["rev"] != meta["rev"] || current["rev"] == 0 {
                    return Err("Backup changed. Review it before deleting.");
                }
                fs::remove_file(dest).map_err(|_| "Could not delete the backup file.")?;
            }
        }
        return Ok(Reply::PersonalDeleted);
    }
    let restore = matches!(action, 23 | 24);
    let (rev, raw) = store.read(action == 24)?;
    if rev == 0 && (restore || meta["rev"].as_u64().unwrap_or_default() > 0) {
        return Err("Backup version missing. Reconnect or check folder sync.");
    }
    if raw.len() > LIMIT {
        return Err("Backup larger than 1 MiB.");
    }
    let remote: Rows = serde_json::from_str(&raw).map_err(|_| "Could not read backup data.")?;
    if remote.len() > 15000 {
        return Err("Backup exceeds 15,000 records.");
    }
    if fs::metadata(&path)
        .map_err(|_| "Cannot open library.")?
        .len()
        > 4_194_304
    {
        return Err("Local library exceeds 4 MiB.");
    }
    let doc = Document::Library
        .load(&path, false)
        .ok()
        .flatten()
        .ok_or("Cannot load library.")?;
    let local = project(&doc, history);
    drop(doc);
    let (rows, patch, incoming, conflict) =
        revision(local, remote, &meta["hashes"], restore, history);
    let data = serde_json::to_string(&rows).map_err(|_| "Cannot encode backup.")?;
    if data.len() > LIMIT || rows.len() > 15000 {
        return Err("Personal backup exceeds 1 MiB or 15,000 records.");
    }
    let now = stamp();
    if !patch.is_empty() {
        store.write(rev, &patch, &data, now)?;
    }
    if !restore {
        meta["hashes"] = Value::Object(
            rows.iter()
                .filter(|(k, _)| history || !private(k))
                .map(|(k, v)| (k.clone(), Value::String(fingerprint(v))))
                .collect(),
        );
        meta["rev"] = json!(rev.saturating_add(u64::from(!patch.is_empty())));
        meta["at"] = json!(now);
        meta["bytes"] = json!(data.len());
    }
    Ok(Reply::Personal(Saved {
        meta,
        incoming,
        restored: restore,
        conflict,
    }))
}

impl State {
    pub(in super::super) fn refresh_backup(&self, ui: &Studio) {
        let m = &self.cloud.personal;
        ui.set_cf_ready(d1::configured());
        ui.set_backup_linked(m.is_object());
        ui.set_legacy_linked(self.cloud.metadata["account"].is_string());
        ui.set_backup_auto(!self.cloud.manual);
        ui.set_backup_kind(
            if m["d1"].is_object() {
                "Personal Cloudflare D1"
            } else if m["folder"].is_string() {
                "Personal folder"
            } else {
                "Your backup"
            }
            .into(),
        );
        let info = if m.is_object() {
            format!(
                "{}   ·   v{}   ·   {:.1} KiB / 1 MiB",
                display_time(m["at"].as_u64().unwrap_or_default()),
                m["rev"].as_u64().unwrap_or_default(),
                m["bytes"].as_u64().unwrap_or_default() as f64 / 1024.
            )
        } else if self.cloud.metadata["account"].is_string() {
            format!(
                "Legacy backup   ·   {}",
                display_time(self.cloud.metadata["at"].as_u64().unwrap_or_default())
            )
        } else {
            "Choose a private folder, including one already synced by your storage provider."
                .to_owned()
        };
        ui.set_backup_info(info.into());
    }
    pub(super) fn personal_action(&mut self, ui: &Studio, action: i32) {
        if self.fixture || self.library_blocked || self.cloud.job.is_some() {
            return;
        }
        if action == 27 {
            self.cloud.manual = !self.cloud.manual;
            if self.cloud.manual && self.cloud.device.is_empty() {
                self.cloud.due = None
            }
            self.save(ui);
            self.refresh_backup(ui);
            return;
        }
        if action == 25 {
            if self.cloud.personal["d1"].is_object() {
                d1::disconnect();
            }
            self.cloud.personal = Value::Null;
            self.cloud.due = None;
            self.save(ui);
            self.refresh_backup(ui);
            ui.set_cloud_status("Disconnected. Your backup was kept.".into());
            return;
        }
        if !self.cloud.token.is_empty() || !self.cloud.device.is_empty() {
            ui.set_cloud_status(
                "Sign out of legacy sync before connecting your own storage.".into(),
            );
            return;
        }
        let mut meta = self.cloud.personal.clone();
        if action == 21 {
            let Some(dir) = rfd::FileDialog::new()
                .set_title("Choose a private Sondle backup folder")
                .pick_folder()
            else {
                return;
            };
            meta = json!({"folder":dir});
        } else if action == 20 {
            meta = json!({});
        } else if !meta.is_object() {
            return;
        }
        if !meta["folder"].is_string() && self.downloads.offline {
            ui.set_cloud_status("Offline mode. Cloud changes stay on this PC.".into());
            return;
        }
        let Some(path) = self.library_path.clone() else {
            return;
        };
        if self.save_library().is_err() {
            ui.set_cloud_status("Could not save before backing up.".into());
            self.cloud.due = None;
            return;
        }
        let history = self.cloud.history;
        ui.set_cloud_status(
            if action == 20 {
                "Authorize exactly one Workers Free account in your browser."
            } else {
                "Checking backup…"
            }
            .into(),
        );
        self.cloud.start(move || run(path, meta, action, history));
    }
    pub(super) fn apply_personal(&mut self, ui: &Studio, saved: Saved) {
        if self.cloud.revision != self.cloud.submitted {
            ui.set_cloud_status("Library changed during backup. Retry to reconcile.".into());
            if self.cloud.personal.is_object() && !self.cloud.manual {
                self.cloud.due = Some(super::Instant::now() + Duration::from_secs(5))
            }
            return;
        }
        let mut incoming = saved.incoming;
        let order = incoming.remove("prefs:order");
        if let Some(z) = incoming
            .remove("prefs:zoom")
            .and_then(|v| v.as_i64())
            .filter(|n| matches!(*n, 90 | 100 | 110 | 120 | 130 | 140 | 150))
        {
            self.ui_zoom = z as i32;
            ui.set_ui_zoom(self.ui_zoom);
        }
        if let Some(v) = incoming.remove("prefs:audio")
            && v["profile"].is_object()
        {
            let mut data = self.audio.document();
            data["profile"] = v["profile"].clone();
            data["saved"] = v["saved"].clone();
            self.audio.load(&data);
            self.refresh_audio(ui);
        }
        for (key, value) in incoming {
            self.merge_cloud(&json!({"key":key,"value":value}));
        }
        if let Some(arr) = order.as_ref().and_then(Value::as_array) {
            let positions = arr
                .iter()
                .enumerate()
                .filter_map(|(i, v)| Some((v.as_str()?, i)))
                .collect::<std::collections::HashMap<_, _>>();
            self.playlists.sort_by_cached_key(|p| {
                positions
                    .get(playlist_key(&p.name).as_str())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
            self.detail = None;
        }
        self.cloud.personal = saved.meta;
        self.deferred_render = true;
        ui.set_volume(self.volume);
        if let Some(playback) = &self.playback {
            playback.set_volume(self.volume);
        }
        self.refresh_backup(ui);
        let status = if self.save_library().is_err() {
            "Backup state could not be saved."
        } else if saved.restored {
            "Restored matching records. Local-only items were kept."
        } else if saved.conflict {
            "Synced. The remote version won conflicting edits."
        } else {
            "Personal backup up to date."
        };
        ui.set_cloud_status(status.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delta_and_restore() {
        let base = json!({"a":fingerprint(&json!(1)),"b":fingerprint(&json!(2))});
        let local = Rows::from([("a".into(), json!(4)), ("c".into(), json!(9))]);
        let remote = Rows::from([("a".into(), json!(3)), ("b".into(), json!(2))]);
        let (_, patch, diff, conflict) =
            revision(local.clone(), remote.clone(), &base, false, false);
        assert!(conflict);
        assert_eq!(diff["a"], 3);
        assert_eq!(patch["c"], 9);
        assert!(patch["b"].is_null());
        let (_, patch, diff, _) = revision(local, remote, &base, true, false);
        assert!(patch.is_empty() && !diff.contains_key("c"));
        assert_eq!(diff["b"], 2);
        assert_eq!(display_time(1704067200), "2024-01-01  00:00 UTC");
    }
    #[test]
    fn backup_projection_never_includes_paths_tokens_or_activity_without_opt_in() {
        let doc = json!({"cloud":{"account":"private"},"audio":{"profile":{},"saved":[],"devices":{"private":{}}},"history":[{"id":"AAAAAAAAAAA","title":"private"}],"playlists":[{"name":"Ordered","cover":"private","items":[{"id":"BBBBBBBBBBB","title":"A"}]}],"recent_searches":["private"]});
        let data = project(&doc, false);
        assert!(!json!(data).to_string().contains("private"));
        assert!(project(&doc, true).contains_key("history:AAAAAAAAAAA"));
    }
    #[test]
    fn versions_round_trip() {
        let root = std::env::temp_dir().join(format!(
            "sondle-personal-{}-{}",
            std::process::id(),
            stamp()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join(FILE);
        let store = Store::Folder(path.clone());
        store.write(0, &Rows::new(), "{}", 1).unwrap();
        store.write(1, &Rows::new(), r#"{"key":1}"#, 2).unwrap();
        assert_eq!(store.read(true).unwrap(), (1, "{}".into()));
        assert_eq!(store.read(false).unwrap().0, 2);
        assert!(store.write(1, &Rows::new(), "{}", 3).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
