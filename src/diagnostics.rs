//! Local-only Audio V2 flight recorder. Producers supply static stage names
//! and integers only. Neither this module nor trace formatting runs in CPAL.
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::*},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
pub fn process_sample() -> serde_json::Value {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessHandleCount, GetProcessTimes},
        },
    };
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&memory) as u32;
    memory.cb = size;
    let mut handles = 0;
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: current process pseudo-handle and correctly sized, live output buffers.
    let ok = unsafe {
        let p = GetCurrentProcess();
        K32GetProcessMemoryInfo(p, (&raw mut memory).cast(), size) != 0
            && GetProcessHandleCount(p, &mut handles) != 0
            && GetProcessTimes(p, &mut creation, &mut exit, &mut kernel, &mut user) != 0
    };
    if !ok {
        return serde_json::Value::Null;
    }
    let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
    let uptime = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|now| {
            (now.as_millis() as u64 + 11_644_473_600_000).checked_sub(ticks(creation) / 10_000)
        });
    serde_json::json!({"process_age_wall_ms":uptime, "cpu_us":(ticks(kernel)+ticks(user))/10,
        "handles":handles, "working_set":memory.WorkingSetSize, "peak_working_set":memory.PeakWorkingSetSize,
        "private_commit":memory.PrivateUsage})
}

#[cfg(not(windows))]
pub fn process_sample() -> serde_json::Value {
    serde_json::Value::Null
}

const LIMIT: usize = 1536;
const AGE: u64 = 60_000_000;
const MAX_FILES: usize = 10;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REPORT: usize = 192 * 1024;
static ENABLED: AtomicBool = AtomicBool::new(false);
static SERIAL: AtomicU64 = AtomicU64::new(0);
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static MODE: OnceLock<(&'static str, &'static str)> = OnceLock::new();
static LOG: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
// Updated under LOG's existing try_lock. No timer, sampler thread or continuous IO.
static HISTORY: Mutex<VecDeque<Bucket>> = Mutex::new(VecDeque::new());
const WINDOW: u64 = 900_000_000;
#[derive(Default, Clone, Copy)]
struct Bucket {
    quarter: u64,
    last_op: u64,
    tracks: u64,
    resolves: u64,
    requests: u64,
    partial: u64,
    denied: u64,
    bytes: u64,
    starves: u64,
    max_wait: u64,
    pages: u64,
}
fn observe(history: &mut VecDeque<Bucket>, event: Event) {
    let quarter = event.us / WINDOW;
    if history.back().is_none_or(|b| b.quarter < quarter) {
        if history.len() == 25 {
            history.pop_front();
        }
        history.push_back(Bucket {
            quarter,
            ..Default::default()
        });
    }
    let Some(b) = history.back_mut() else { return };
    b.last_op = b.last_op.max(event.op);
    match event.kind {
        // "recording" is also emitted by periodic progress snapshots.
        "worker" => b.tracks += 1,
        "resolver_request" => b.resolves += 1,
        "range_start" => b.requests += 1,
        "range_headers" if event.value == 206 => b.partial += 1,
        "range_headers" if event.value == 403 => b.denied += 1,
        "range_ready" => b.bytes += event.value,
        "sink_starved" => b.starves += 1,
        "scheduler_wait_us" => b.max_wait = b.max_wait.max(event.value),
        "reserved_pages" => b.pages = b.pages.max(event.value),
        _ => (),
    }
}
impl Bucket {
    fn json(self) -> serde_json::Value {
        serde_json::json!({"start_us":self.quarter*WINDOW,"last_operation":self.last_op,"tracks":self.tracks,
          "resolver_requests":self.resolves,"media_requests":self.requests,"http206":self.partial,
          "http403":self.denied,"verified_bytes":self.bytes,"starvation_marks":self.starves,
          "peak_wait_us":self.max_wait,"peak_reserved_pages":self.pages})
    }
}
static DISK: Mutex<()> = Mutex::new(());
static WRITER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static LAST: AtomicU64 = AtomicU64::new(0);
static LAST_STARVE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Event {
    us: u64,
    op: u64,
    kind: &'static str,
    value: u64,
}

pub fn init(version: &'static str, desktop: bool) {
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        let path = PathBuf::from(root)
            .join("SondleAudioV2")
            .join("diagnostics");
        let enabled = !path.join("disabled").try_exists().unwrap_or(true);
        let _ = ROOT.set(path);
        let _ = MODE.set((version, if desktop { "desktop" } else { "probe" }));
        ENABLED.store(enabled, Release);
    }
}
pub fn enabled() -> bool {
    ENABLED.load(Acquire)
}
pub fn folder() -> io::Result<PathBuf> {
    let dir = ROOT.get().ok_or_else(|| io::Error::other("no profile"))?;
    fs::create_dir_all(dir)?;
    Ok(dir.clone())
}
pub fn set_enabled(on: bool) -> io::Result<()> {
    let _guard = DISK.lock().unwrap();
    let flag = folder()?.join("disabled");
    if on {
        if flag.try_exists()? {
            fs::remove_file(flag)?;
        }
    } else {
        fs::write(flag, b"")?;
    }
    ENABLED.store(on, Release);
    reset();
    Ok(())
}
fn reset() {
    SERIAL.fetch_add(1, AcqRel);
    LOG.lock().unwrap().clear();
    HISTORY.lock().unwrap().clear();
    LAST.store(0, Release);
    LAST_STARVE.store(0, Release);
}

pub(crate) fn record(op: u64, kind: &'static str, us: u64, value: u64) {
    if !enabled() {
        return;
    }
    if let Ok(mut events) = LOG.try_lock() {
        if !enabled() {
            return;
        }
        let event = Event {
            op,
            kind,
            us,
            value,
        };
        if let Ok(mut history) = HISTORY.try_lock() {
            observe(&mut history, event);
        }
        append(&mut events, event);
    }
}
fn append(events: &mut VecDeque<Event>, event: Event) {
    if events.capacity() == 0 {
        events.reserve_exact(LIMIT)
    }
    while events.len() >= LIMIT
        || events
            .front()
            .is_some_and(|e| event.us.saturating_sub(e.us) > AGE)
    {
        events.pop_front();
    }
    events.push_back(event);
}

// Directory ownership is limited to this recorder's generated files.
fn files() -> io::Result<Vec<(PathBuf, u64)>> {
    let mut list = Vec::new();
    for item in fs::read_dir(folder()?)? {
        let item = item?;
        let name = item.file_name();
        let Some(stem) = name
            .to_str()
            .and_then(|n| n.strip_prefix("audio-"))
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        if stem.len() != 49
            || !stem.bytes().all(|c| c.is_ascii_digit() || c == b'-')
            || !item.file_type()?.is_file()
        {
            continue;
        }
        list.push((item.path(), item.metadata()?.len()));
    }
    list.sort_unstable();
    Ok(list)
}
pub fn clear() -> io::Result<()> {
    let _guard = DISK.lock().unwrap();
    reset();
    for (path, _) in files()? {
        fs::remove_file(path)?
    }
    Ok(())
}
pub fn latest() -> io::Result<Option<Vec<u8>>> {
    let _guard = DISK.lock().unwrap();
    let Some((file, size)) = files()?.pop() else {
        return Ok(None);
    };
    if size > MAX_REPORT as u64 {
        return Err(io::Error::other("report too large"));
    }
    fs::read(file).map(Some)
}
fn publish(reason: &'static str, at: u64, serial: u64) -> io::Result<()> {
    let mut events = Vec::with_capacity(LIMIT);
    {
        let log = LOG.lock().unwrap();
        events.extend(
            log.iter()
                .filter(|e| at.saturating_sub(e.us) <= AGE)
                .copied(),
        );
    }
    events.sort_unstable_by_key(|e| e.us);
    let (version, mode) = MODE.get().copied().unwrap_or(("unknown", "unknown"));
    let history = HISTORY.lock().unwrap().clone();
    let (queued, active, pages) = crate::transport::resource_counts();
    let mut bytes = serde_json::to_vec(&serde_json::json!({
        "schema":1,"engine":"audio-v2","version":version,
        "direct_backend":crate::transport::direct_backend(),"provider_backend":"native",
        "delivery_versions":{"library":"hyper-util 0.1.22","native":"reqwest 0.12.28"},
        "js_runtime":"absent",
        "build":option_env!("GITHUB_RUN_ID").unwrap_or("local"),
        "process":process_sample(),"pending":queued,"active":active,"reserved_pages":pages,
        "history":history.into_iter().map(Bucket::json).collect::<Vec<_>>(),
        "commit":option_env!("GITHUB_SHA").unwrap_or("local"),
        "trace":crate::startup::tracing(),"launch":mode,"failure_us":at,"trigger":reason,
        "columns":["monotonic_us","operation","event","value"]
    }))?;
    bytes.pop();
    bytes.extend_from_slice(b",\"events\":[");
    for (i, e) in events.iter().enumerate() {
        if i != 0 {
            bytes.push(b',')
        }
        serde_json::to_writer(&mut bytes, &(e.us, e.op, e.kind, e.value))?;
    }
    bytes.extend_from_slice(b"]}\n");
    if bytes.len() > MAX_REPORT {
        return Err(io::Error::other("diagnostic size limit"));
    }
    let _guard = DISK.lock().unwrap();
    if !enabled() || serial != SERIAL.load(Acquire) {
        return Ok(());
    }
    let list = files()?;
    let mut remaining = list.len();
    let mut total = list
        .iter()
        .fold(bytes.len() as u64, |sum, x| sum.saturating_add(x.1));
    for (path, size) in list {
        if remaining < MAX_FILES && total <= MAX_BYTES {
            break;
        }
        fs::remove_file(path)?;
        total = total.saturating_sub(size);
        remaining -= 1;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!("audio-{stamp:020}-{:010}-{at:017}.json", std::process::id());
    let dest = folder()?.join(name);
    let part = dest.with_extension("part");
    let mut file = File::create_new(&part)?;
    let result = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&part, &dest));
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

#[derive(Clone, Copy)]
pub enum Fault {
    Stopped,
    Skipped,
    Seek,
    Starvation,
    Duration,
}
pub fn trigger(fault: Fault) {
    if !enabled() {
        return;
    }
    let reason = match fault {
        Fault::Stopped => "playback_failed",
        Fault::Skipped => "failure_skip",
        Fault::Seek => "seek_failed",
        Fault::Starvation => "repeated_starvation",
        Fault::Duration => "duration_mismatch",
    };
    let now = crate::startup::micros();
    record(0, reason, now, 0);
    let Ok(mut writer) = WRITER.try_lock() else {
        return;
    };
    let timer = if matches!(fault, Fault::Starvation) {
        &LAST_STARVE
    } else {
        &LAST
    };
    let last = timer.load(Acquire);
    let cooldown = if matches!(fault, Fault::Starvation) {
        60_000_000
    } else {
        3_000_000
    };
    if (last != 0 && now.saturating_sub(last) < cooldown)
        || writer.as_ref().is_some_and(|h| !h.is_finished())
    {
        return;
    }
    let serial = SERIAL.load(Acquire);
    *writer = thread::Builder::new()
        .name("sondle-report".into())
        .spawn(move || {
            thread::sleep(Duration::from_millis(120));
            let _ = publish(reason, now, serial);
        })
        .ok();
    if writer.is_some() {
        timer.store(now.max(1), Release)
    }
}
pub fn finish() {
    if let Some(writer) = WRITER.lock().unwrap().take() {
        let _ = writer.join();
    }
}

#[test]
fn six_hour_history_is_bounded_and_distinguishes_refusals() {
    let mut h = VecDeque::new();
    for i in 0..100 {
        for v in [206, 206, 403] {
            observe(
                &mut h,
                Event {
                    us: i * WINDOW,
                    op: i,
                    kind: "range_headers",
                    value: v,
                },
            );
        }
    }
    assert_eq!(h.len(), 25);
    assert_eq!(h[0].quarter, 75);
    assert_eq!(h[24].partial, 2);
    assert_eq!(h[24].denied, 1);
    for kind in ["worker", "recording", "recording"] {
        observe(
            &mut h,
            Event {
                us: 99 * WINDOW,
                op: 99,
                kind,
                value: 99,
            },
        );
    }
    assert_eq!(h[24].tracks, 1);
}

#[cfg(test)]
#[test]
fn report_age_count_rotation_and_opt_out() {
    let root = std::env::temp_dir().join(format!(
        "sondle-report-test-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    ROOT.set(root.clone()).unwrap();
    set_enabled(true).unwrap();
    {
        // Other library tests also produce transport events. Check exact eviction
        // in isolation before releasing the recorder for the publication test.
        let mut log = LOG.lock().unwrap();
        log.clear();
        let sample = |us| Event {
            op: 1,
            kind: "pcm_blocks",
            us,
            value: 5,
        };
        append(&mut log, sample(1));
        append(&mut log, sample(AGE + 2));
        assert_eq!(log.len(), 1);
        log.clear();
        for i in 0..2000 {
            append(&mut log, sample(i));
        }
        assert_eq!(log.len(), LIMIT);
        assert_eq!(log[0].us, 2000 - LIMIT as u64);
    }
    for i in 0..12 {
        publish("seek_failed", 3000 + i, SERIAL.load(Acquire)).unwrap();
    }
    let list = files().unwrap();
    assert_eq!(list.len(), MAX_FILES);
    assert!(list.iter().map(|(_, size)| *size).sum::<u64>() <= MAX_BYTES);
    let report: serde_json::Value = serde_json::from_slice(&latest().unwrap().unwrap()).unwrap();
    assert_eq!(report["events"].as_array().unwrap().len(), LIMIT);
    let stale = SERIAL.load(Acquire);
    clear().unwrap();
    publish("seek_failed", AGE + 5000, stale).unwrap();
    assert!(latest().unwrap().is_none());
    set_enabled(false).unwrap();
    record(1, "ignored", AGE + 5001, 1);
    assert!(LOG.lock().unwrap().is_empty());
    clear().unwrap();
    fs::remove_file(root.join("disabled")).unwrap();
    fs::remove_dir(root).unwrap();
}
