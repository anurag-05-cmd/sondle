mod changelog {
    include!("changelog.rs");
}
pub(super) fn installed_notes() -> String {
    changelog::render(include_str!("../RELEASE.md"))
}
use super::{Duration, Instant, State, Studio, lyrics::client, mpsc};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const REPO: &str = "anurag-05-cmd/sondle";
pub(super) const KEY: Option<&str> = match option_env!("SONDLE_UPDATE_KEY") {
    Some(k) if !k.is_empty() => Some(k),
    _ => Some(include_str!("../publisher.hex")),
};
const MAX: u64 = 96 * 1024 * 1024;
type Outcome<T> = Result<T, &'static str>;
#[derive(Clone)]
struct Release {
    version: Version,
    windows_tag: bool,
    size: u64,
    digest: String,
    notes: String,
}
enum Event {
    Current,
    Available(Release),
    Ready(Release),
}
pub(super) struct Updates {
    pub mode: u8,
    pub preview: bool,
    checked: Option<Instant>,
    task: Option<mpsc::Receiver<Outcome<Event>>>,
    bytes: Arc<AtomicU64>,
    offer: Option<Release>,
    ready: bool,
    pub install: bool,
}
fn decode<const N: usize>(s: &str) -> Outcome<[u8; N]> {
    if s.len() != 2 * N || !s.is_ascii() {
        return Err("Invalid signing data");
    }
    let mut bytes = [0; N];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| "Invalid hex")?;
    }
    Ok(bytes)
}
fn url(v: &Version, windows: bool, file: &str) -> String {
    let prefix = if windows { "windows-" } else { "v" };
    format!("https://github.com/{REPO}/releases/download/{prefix}{v}/{file}")
}
fn channel_version(row: &Value, preview: bool, current: &Version) -> Option<(Version, bool)> {
    let tag = row["tag_name"].as_str()?;
    let windows = tag.starts_with("windows-");
    let version = Version::parse(
        tag.strip_prefix("windows-")
            .or_else(|| tag.strip_prefix('v'))?,
    )
    .ok()?;
    if !version.build.is_empty()
        || version <= *current
        || row["draft"] != false
        || (windows && version.pre.is_empty())
        || (!preview && (row["prerelease"] != false || !version.pre.is_empty()))
    {
        return None;
    }
    let assets = row["assets"].as_array()?;
    let player = if windows { "sondle.exe" } else { "veloce.exe" };
    ["sondle-update.json", player]
        .iter()
        .all(|name| assets.iter().any(|a| a["name"] == *name))
        .then_some((version, windows))
}
fn json(url: &str, limit: u64) -> Outcome<Value> {
    let mut data = Vec::new();
    client()
        .ok_or("No network")?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Release service unavailable")?
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Read failed")?;
    if data.len() as u64 > limit {
        return Err("Release response too large");
    }
    serde_json::from_slice(&data).map_err(|_| "Invalid release data")
}
fn worker_origin(base: &str) -> bool {
    let Some(name) = base
        .strip_prefix("https://sondle-sync.")
        .and_then(|s| s.strip_suffix(".workers.dev"))
    else {
        return false;
    };
    (1..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn verify_service(doc: &Value, key: &VerifyingKey, now: u64) -> Outcome<String> {
    let origin = doc["origin"]
        .as_str()
        .filter(|s| worker_origin(s))
        .ok_or("Invalid sync address")?;
    let expires = doc["expires"]
        .as_u64()
        .filter(|t| *t > now && *t <= now.saturating_add(366 * 86400))
        .ok_or("Expired sync address")?;
    let signature = Signature::from_bytes(&decode(
        doc["signature"].as_str().ok_or("Unsigned sync address")?,
    )?);
    let body = format!("sondle-sync-v1\n{origin}\n{expires}\n");
    key.verify_strict(body.as_bytes(), &signature)
        .map_err(|_| "Sync signature rejected")?;
    Ok(origin.to_owned())
}

// Pin once for the running process. No requests until the user signs in.
// Never change the recipient of a session token on a manifest refresh.
pub(super) fn sync_service() -> Outcome<&'static str> {
    static BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(s) = BASE.get() {
        return Ok(s);
    }
    if let Some(s) = option_env!("SONDLE_SYNC_URL").filter(|s| !s.is_empty()) {
        let url = reqwest::Url::parse(s).map_err(|_| "Invalid sync service")?;
        if url.scheme() != "https" || url.origin().ascii_serialization() != s {
            return Err("Invalid sync service");
        }
        return Ok(s);
    }
    let key = VerifyingKey::from_bytes(&decode(KEY.ok_or("Missing publisher key")?.trim())?)
        .map_err(|_| "Invalid publisher key")?;
    let doc = json(
        &format!("https://raw.githubusercontent.com/{REPO}/main/cloud/service.json"),
        2048,
    )
    .map_err(|_| "Cloud service not published or unreachable. Library stays local.")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "Check system clock")?
        .as_secs();
    let origin = verify_service(&doc, &key, now)?;
    Ok(BASE.get_or_init(|| origin))
}

#[cfg(test)]
#[test]
fn service_is_pinned_expiring_and_bound_to_one_origin() {
    use ed25519_dalek::{Signer, SigningKey};
    let key = SigningKey::from_bytes(&[3; 32]);
    let public = key.verifying_key();
    let origin = "https://sondle-sync.example.workers.dev";
    let sig = key.sign(format!("sondle-sync-v1\n{origin}\n200\n").as_bytes());
    use std::fmt::Write as _;
    let mut signature = String::new();
    for b in sig.to_bytes() {
        write!(&mut signature, "{b:02x}").unwrap();
    }
    let mut doc = serde_json::json!({"origin":origin,"expires":200,"signature":signature});
    assert_eq!(verify_service(&doc, &public, 100).unwrap(), origin);
    assert!(verify_service(&doc, &public, 200).is_err());
    doc["origin"] = "https://sondle-sync.other.workers.dev".into();
    assert!(verify_service(&doc, &public, 100).is_err());
    assert!(!worker_origin("https://sondle-sync.a@b.workers.dev"));
    assert!(!worker_origin("https://sondle-sync.a.workers.dev/redirect"));
}
fn check(preview: bool) -> Outcome<Event> {
    let key = VerifyingKey::from_bytes(&decode(KEY.ok_or("Publisher key not configured")?.trim())?)
        .map_err(|_| "Invalid publisher key")?;
    let rows = json(
        &format!("https://api.github.com/repos/{REPO}/releases?per_page=10"),
        512 * 1024,
    )?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(|_| "Invalid app version")?;
    let Some(((version, windows), row)) = rows
        .as_array()
        .ok_or("No release list")?
        .iter()
        .filter_map(|r| channel_version(r, preview, &current).map(|info| (info, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
    else {
        return Ok(Event::Current);
    };
    let doc = json(&url(&version, windows, "sondle-update.json"), 2048)?;
    validate(&doc, &key, version, windows, row)
}
fn validate(
    doc: &Value,
    key: &VerifyingKey,
    version: Version,
    windows_tag: bool,
    row: &Value,
) -> Outcome<Event> {
    if doc["version"] != version.to_string() {
        return Err("Wrong release version");
    }
    let size = doc["size"]
        .as_u64()
        .filter(|n| (1..=MAX).contains(n))
        .ok_or("Invalid file size")?;
    let digest = doc["sha256"].as_str().ok_or("Missing hash")?;
    decode::<32>(digest)?;
    let signature = Signature::from_bytes(&decode(
        doc["signature"].as_str().ok_or("Missing signature")?,
    )?);
    let body = format!("sondle-windows-x64\n{version}\n{size}\n{digest}\n");
    key.verify_strict(body.as_bytes(), &signature)
        .map_err(|_| "Release signature rejected")?;
    let notes = changelog::render(row["body"].as_str().unwrap_or_default());
    Ok(Event::Available(Release {
        version,
        windows_tag,
        size,
        digest: digest.into(),
        notes,
    }))
}
fn stage(r: &Release) -> Outcome<PathBuf> {
    Ok(std::env::current_exe()
        .map_err(|_| "No app path")?
        .with_file_name(format!(".sondle-{}.part", r.digest)))
}
fn verify(path: &Path, r: &Release) -> Outcome<()> {
    let file = fs::File::open(path).map_err(|_| "Missing download")?;
    let mut hash = Sha256::new();
    let count = std::io::copy(&mut file.take(r.size + 1), &mut hash)
        .map_err(|_| "Verification read failed")?;
    if count != r.size || format!("{:x}", hash.finalize()) != r.digest {
        return Err("Download failed verification");
    }
    Ok(())
}
fn download(r: Release, progress: Arc<AtomicU64>) -> Outcome<Event> {
    let path = stage(&r)?;
    let mut n = match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        _ => return Err("Unsafe partial download"),
    };
    if n == r.size && verify(&path, &r).is_ok() {
        return Ok(Event::Ready(r));
    }
    if n >= r.size || (n == 0 && path.exists()) {
        fs::remove_file(&path).map_err(|_| "Cannot reset partial file")?;
        n = 0;
    }
    let mut request = client()
        .ok_or("Offline")?
        .get(url(
            &r.version,
            r.windows_tag,
            if r.windows_tag {
                "sondle.exe"
            } else {
                "veloce.exe"
            },
        ))
        .timeout(Duration::from_secs(600));
    if n > 0 {
        request = request.header("Range", format!("bytes={n}-"));
    }
    let mut response = request
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Download interrupted. Retry to resume.")?;
    if response.status().as_u16() == 200 && n != 0 {
        fs::remove_file(&path).map_err(|_| "Cannot restart download")?;
        n = 0;
    }
    if n > 0
        && response
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            != Some(format!("bytes {n}-{}/{}", r.size - 1, r.size).as_str())
    {
        return Err("Invalid range");
    }
    let mut file = fs::OpenOptions::new()
        .create_new(n == 0)
        .append(true)
        .open(&path)
        .map_err(|_| "App folder is not writable")?;
    let mut block = [0; 32768];
    while n < r.size {
        let count = response
            .read(&mut block)
            .map_err(|_| "Interrupted. Retry to resume.")?;
        if count == 0 || n + count as u64 > r.size {
            return Err("Incomplete release file");
        }
        file.write_all(&block[..count])
            .map_err(|_| "Disk write failed")?;
        n += count as u64;
        progress.store(n, Ordering::Relaxed);
    }
    file.sync_all().map_err(|_| "Disk sync failed")?;
    drop(file);
    verify(&path, &r)?;
    Ok(Event::Ready(r))
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            mode: 1,
            preview: env!("CARGO_PKG_VERSION").contains('-'),
            checked: None,
            task: None,
            bytes: Arc::default(),
            offer: None,
            ready: false,
            install: false,
        }
    }
}
impl Updates {
    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn switch_channel(&mut self) -> bool {
        if self.task.is_some() || self.ready {
            return false;
        }
        self.preview = !self.preview;
        self.offer = None;
        self.checked = None;
        true
    }
    pub fn begin(&mut self, ui: &Studio, fetch: bool) {
        if self.task.is_some() || self.ready {
            return;
        }
        if experimental_channel() {
            ui.set_update_status("Audio V2 Experimental - Check GitHub prereleases".into());
            return;
        }
        if KEY.is_none() {
            ui.set_update_status("No publisher key in this build".into());
            return;
        }
        let offer = if fetch {
            self.offer.clone()
        } else {
            self.ready = false;
            self.offer = None;
            ui.set_has_update(false);
            ui.set_release_notes(installed_notes().into());
            None
        };
        let preview = self.preview;
        let (tx, rx) = mpsc::sync_channel(1);
        self.task = Some(rx);
        self.checked = Some(Instant::now());
        ui.set_update_busy(true);
        ui.set_update_status(
            if offer.is_some() {
                "Starting download…"
            } else {
                "Checking GitHub Releases…"
            }
            .into(),
        );
        self.bytes.store(0, Ordering::Relaxed);
        let progress = self.bytes.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match offer {
                Some(r) => download(r, progress),
                None => check(preview),
            });
        });
    }
    pub fn finish(&self) -> Outcome<()> {
        if !self.install || !self.ready {
            return Ok(());
        }
        let r = self.offer.as_ref().ok_or("No release")?;
        let app = std::env::current_exe().map_err(|_| "App path unavailable")?;
        let backup = app.with_extension(format!("{}.previous", env!("CARGO_PKG_VERSION")));
        let part = stage(r)?;
        verify(&part, r)?;
        replace(&app, &part, &backup, || {
            verify(&app, r).is_ok()
                && Command::new(&app)
                    .arg("--version")
                    .status()
                    .is_ok_and(|s| s.success())
                && Command::new(&app).spawn().is_ok()
        })
    }
}

fn replace(app: &Path, part: &Path, backup: &Path, launch: impl FnOnce() -> bool) -> Outcome<()> {
    if backup.exists() {
        return Err("A previous recovery file still exists");
    }
    fs::rename(app, backup).map_err(|_| "Could not preserve current version")?;
    if fs::rename(part, app).is_err() {
        fs::rename(backup, app).map_err(|_| "Restore failed")?;
        return Err("Could not replace app");
    }
    if !launch() {
        fs::rename(app, part)
            .and_then(|()| fs::rename(backup, app))
            .map_err(|_| "Restore failed")?;
        return Err("Update failed. Previous version restored.");
    }
    let _ = fs::remove_file(backup);
    Ok(())
}

impl State {
    pub(super) fn poll_updates(&mut self, ui: &Studio) {
        if self.fixture {
            return;
        }
        let u = &mut self.updates;
        let Some(task) = &u.task else {
            if !experimental_channel() && KEY.is_some()
                && u.mode > 0
                && !u.ready
                && (self.playback.is_none() || u.mode == 1 && ui.get_playing())
                && self.search.is_none()
                && u.checked
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(86400))
            {
                u.begin(ui, false);
            }
            return;
        };
        let event = match task.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Disconnected) => Err("Update worker stopped"),
            Err(mpsc::TryRecvError::Empty) => {
                if let Some(r) = &u.offer {
                    ui.set_update_status(
                        format!(
                            "Downloading {}%",
                            u.bytes.load(Ordering::Relaxed) * 100 / r.size
                        )
                        .into(),
                    );
                }
                return;
            }
        };
        u.task = None;
        ui.set_update_busy(false);
        match event {
            Ok(Event::Current) => {
                ui.set_update_status(concat!("Up to date • ", env!("CARGO_PKG_VERSION")).into())
            }
            Ok(Event::Available(r)) => {
                ui.set_update_status(format!("Version {} available", r.version).into());
                ui.set_release_notes(r.notes.as_str().into());
                u.offer = Some(r);
                if u.mode == 2 {
                    u.begin(ui, true);
                }
            }
            Ok(Event::Ready(r)) => {
                ui.set_update_status(format!("{} verified • restart to apply", r.version).into());
                u.offer = Some(r);
                u.ready = true;
            }
            Err(e) => ui.set_update_status(e.into()),
        }
        ui.set_update_version(
            u.offer
                .as_ref()
                .map(|r| r.version.to_string())
                .unwrap_or_default()
                .into(),
        );
        ui.set_update_ready(u.ready);
        ui.set_has_update(u.offer.is_some());
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_upgrade_from_either_build() {
        let row = serde_json::json!({"tag_name":"v0.1.0","prerelease":false,"draft":false,
            "assets":[{"name":"veloce.exe"},{"name":"sondle-update.json"}]});
        for old in ["0.1.0-preview.8", "0.1.0-preview.8.innertube.1"] {
            for preview in [true, false] {
                assert_eq!(
                    channel_version(&row, preview, &Version::parse(old).unwrap()),
                    Some((Version::new(0, 1, 0), false))
                );
            }
        }
        assert!(channel_version(&row, true, &Version::new(0, 1, 0)).is_none());
        let mut patch = row;
        patch["tag_name"] = "v0.1.1".into();
        assert_eq!(
            channel_version(&patch, false, &Version::new(0, 1, 0)),
            Some((Version::new(0, 1, 1), false))
        );
    }

    #[test]
    fn preview_channel_and_tamper_checks() {
        use ed25519_dalek::{Signer, SigningKey};
        let old = Version::parse("0.1.0-preview.5").unwrap();
        let next = Version::parse("0.1.0-preview.10").unwrap();
        let mut row = serde_json::json!({"tag_name":"windows-0.1.0-preview.10","draft":false,"prerelease":true,
            "assets":[{"name":"sondle.exe"},{"name":"sondle-update.json"}]});
        assert_eq!(
            channel_version(&row, true, &old),
            Some((next.clone(), true))
        );
        assert!(channel_version(&row, false, &old).is_none());
        assert!(channel_version(&row, true, &next).is_none());
        row["tag_name"] = "v0.1.0".into();
        row["prerelease"] = false.into();
        row["assets"][0]["name"] = "veloce.exe".into();
        assert!(channel_version(&row, false, &old).is_some());
        row["assets"][1] = Value::Null;
        assert!(channel_version(&row, true, &old).is_none());
        let signer = SigningKey::from_bytes(&[7; 32]);
        let digest = "a".repeat(64);
        let sig = signer.sign(format!("sondle-windows-x64\n{next}\n3\n{digest}\n").as_bytes());
        use std::fmt::Write as _;
        let mut signature = String::new();
        for b in sig.to_bytes() {
            write!(&mut signature, "{b:02x}").unwrap();
        }
        let doc = serde_json::json!({"version":next.to_string(),"size":3,"sha256":digest,"signature":signature});
        let check = |d: &Value| validate(d, &signer.verifying_key(), next.clone(), true, &row);
        assert!(matches!(check(&doc), Ok(Event::Available(_))));
        for (field, bad) in [
            ("size", 4.into()),
            ("version", "1.0.0".into()),
            ("sha256", "b".repeat(64).into()),
            ("signature", "0".repeat(128).into()),
        ] {
            let mut tampered = doc.clone();
            tampered[field] = bad;
            assert!(check(&tampered).is_err());
        }
    }
    #[test]
    fn rollback_preserves_data_and_recovers_after_failed_launch() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "sondle-rollback-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let (app, part, backup, data) = (
            dir.join("app"),
            dir.join("part"),
            dir.join("old"),
            dir.join("library"),
        );
        fs::write(&app, b"old")?;
        fs::write(&data, b"preferences")?;
        assert!(replace(&app, &part, &backup, || true).is_err());
        assert_eq!(fs::read(&app)?, b"old");
        fs::write(&part, b"new")?;
        let r = Release {
            version: Version::new(1, 0, 0),
            windows_tag: false,
            size: 3,
            digest: format!("{:x}", Sha256::digest(b"new")),
            notes: String::new(),
        };
        assert!(verify(&part, &r).is_ok());
        assert!(verify(&app, &r).is_err());
        assert!(replace(&app, &part, &backup, || false).is_err());
        assert_eq!(fs::read(&app)?, b"old");
        assert!(replace(&app, &part, &backup, || true).is_ok());
        assert_eq!(fs::read(&app)?, b"new");
        assert_eq!(fs::read(&data)?, b"preferences");
        fs::remove_file(app)?;
        fs::remove_file(data)?;
        fs::remove_dir(dir)
    }
}

// Keep the publisher key for signed cloud discovery only.
fn experimental_channel() -> bool {
    true
}
