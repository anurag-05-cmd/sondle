//! Only the bounded Sondle catalogue worker. No playback subprocess.
use super::{ProviderError, Result};
use std::io::{self, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};
struct Gate {
    busy: Mutex<bool>,
    changed: Condvar,
}

struct Permit<'a>(&'a Gate);

impl Gate {
    const fn new() -> Self {
        Self {
            busy: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    fn acquire(&self, timeout: Duration) -> Result<Permit<'_>> {
        let busy = self
            .busy
            .lock()
            .map_err(|_| ProviderError::ResolverProcessControl)?;
        let (mut busy, _) = self
            .changed
            .wait_timeout_while(busy, timeout, |busy| *busy)
            .map_err(|_| ProviderError::ResolverProcessControl)?;
        if *busy {
            return Err(ProviderError::ResolverTimeout);
        }
        *busy = true;
        Ok(Permit(self))
    }
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let gate = self.0;
        *gate.busy.lock().unwrap_or_else(|error| error.into_inner()) = false;
        gate.changed.notify_all();
    }
}

static DISCOVERY_FLIGHT: Gate = Gate::new();
static SEARCH_FLIGHT: Gate = Gate::new();
static SUGGEST_FLIGHT: Gate = Gate::new();
const LIMIT: usize = 32 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
struct Output {
    stdout: Vec<u8>,
    peak_commit: usize,
}

/// Kill-on-close applies to the assigned process and its descendants.
/// Assignment follows std::process spawn; this is not a security sandbox.
struct Job(HANDLE);

impl Job {
    fn new() -> Result<Self> {
        // SAFETY: null attributes/name create a private unnamed job.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(ProviderError::ResolverProcessControl);
        }
        let job = Self(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: buffer and size match the information class.
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        if ok == 0 {
            return Err(ProviderError::ResolverProcessControl);
        }
        Ok(job)
    }

    fn assign(&self, child: &Child) -> Result<()> {
        // SAFETY: both handles are valid while borrowed.
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle().cast()) } == 0 {
            return Err(ProviderError::ResolverProcessControl);
        }
        Ok(())
    }

    fn terminate(&self, code: u32) -> Result<()> {
        // SAFETY: job owns the valid handle; terminate only assigned children.
        if unsafe { TerminateJobObject(self.0, code) } == 0 {
            return Err(ProviderError::ResolverProcessControl);
        }
        Ok(())
    }

    fn peak_commit(&self) -> Result<usize> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: output buffer and information class agree.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(),
                std::mem::size_of_val(&limits) as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(ProviderError::ResolverProcessControl);
        }
        Ok(limits.PeakJobMemoryUsed)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // Monitoring can retain duplicate handles, so kill-on-last-close
        // alone is insufficient for prompt cancellation.
        let _ = self.terminate(1);
        // SAFETY: this owned handle is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

fn drain(input: impl Read) -> io::Result<(Vec<u8>, bool)> {
    drain_bounded(input, LIMIT)
}

fn drain_bounded(mut input: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::new();
    let mut buffer = [0; 4096];
    let mut oversized = false;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            return Ok((output, oversized));
        }
        let keep = n.min(limit.saturating_sub(output.len()));
        output.extend_from_slice(&buffer[..keep]);
        oversized |= n > keep;
    }
}

pub fn search_music(query: &str, fixture: bool) -> Result<super::catalog::CatalogReport> {
    if !super::catalog::valid_query(query) {
        return Err(ProviderError::InvalidInput);
    }
    let exe = std::env::current_exe().map_err(|_| ProviderError::ResolverMissing)?;
    let mut command = Command::new(exe);
    command
        .arg(if fixture {
            "catalog-worker-fixture"
        } else {
            "catalog-worker"
        })
        .arg(query);
    let started = Instant::now();
    let output = execute_with_gate(command, TIMEOUT, &SEARCH_FLIGHT)?;
    let report = super::catalog::decode(&output.stdout)?;
    eprintln!(
        "catalog_resources={}",
        serde_json::json!({
            "elapsed_ms":started.elapsed().as_millis(),
            "worker_elapsed_ms":report.worker_elapsed_ms,
            "worker_peak_ws_bytes":report.worker_peak_ws_bytes,
            "worker_job_peak_commit_bytes":output.peak_commit,
            "songs":report.songs.len(),
        })
    );
    Ok(report)
}

pub fn collection_request(mode: &str, value: &str, fixture: bool) -> Result<Vec<u8>> {
    let mode = if mode == "station" { "radio" } else { mode };
    let background = matches!(mode, "discover" | "radio");
    if !matches!(
        mode,
        "albums"
            | "playlists"
            | "artists"
            | "album-tracks"
            | "playlist-tracks"
            | "artist-tracks"
            | "song-search"
            | "radio"
            | "discover"
            | "song-album"
            | "suggestions"
    ) || !super::catalog::valid_query(value)
    {
        return Err(ProviderError::InvalidInput);
    }
    let mut command =
        Command::new(std::env::current_exe().map_err(|_| ProviderError::ResolverMissing)?);
    command
        .arg(if fixture {
            "collection-worker-fixture"
        } else {
            "collection-worker"
        })
        .arg(mode)
        .arg(value);
    let limit = if matches!(
        mode,
        "album-tracks" | "playlist-tracks" | "artist-tracks" | "song-search"
    ) {
        super::catalog::MAX_COLLECTION_WIRE_BYTES
    } else {
        LIMIT
    };
    if background {
        return Ok(execute_bounded(
            command,
            Duration::from_secs(8),
            &DISCOVERY_FLIGHT,
            96 * 1024,
        )?
        .stdout);
    }
    if mode == "suggestions" {
        return Ok(
            execute_bounded(command, Duration::from_secs(6), &SUGGEST_FLIGHT, limit)?.stdout,
        );
    }
    Ok(execute_bounded(command, TIMEOUT, &SEARCH_FLIGHT, limit)?.stdout)
}

// Block on Windows' process signal instead of waking every 10 ms. Callers
// keep ownership of the job and reap the child on timeout or failure.
fn wait_for_child(child: &mut Child, timeout: Duration) -> Result<ExitStatus> {
    let millis = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
    // SAFETY: the exclusive Child borrow keeps its process handle open
    // throughout the wait. The process was created by this module.
    match unsafe { WaitForSingleObject(child.as_raw_handle().cast(), millis) } {
        WAIT_OBJECT_0 => child
            .wait()
            .map_err(|_| ProviderError::ResolverProcessControl),
        WAIT_TIMEOUT => Err(ProviderError::ResolverTimeout),
        _ => Err(ProviderError::ResolverProcessControl),
    }
}

fn execute_with_gate(command: Command, timeout: Duration, gate: &Gate) -> Result<Output> {
    execute_bounded(command, timeout, gate, LIMIT)
}

fn execute_bounded(
    command: Command,
    timeout: Duration,
    gate: &Gate,
    limit: usize,
) -> Result<Output> {
    let _flight = gate.acquire(timeout)?;
    supervise(command, timeout, limit)
}

fn supervise(mut command: Command, timeout: Duration, limit: usize) -> Result<Output> {
    let job = Job::new()?;
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                ProviderError::ResolverMissing
            } else {
                ProviderError::ResolverFailed
            }
        })?;
    if let Err(error) = job.assign(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        drop(job);
        let _ = child.kill();
        let _ = child.wait();
        return Err(ProviderError::ResolverProcessControl);
    };
    let (out_tx, out_rx) = mpsc::sync_channel(1);
    let (err_tx, err_rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = out_tx.send(drain_bounded(stdout, limit));
    });
    std::thread::spawn(move || {
        let _ = err_tx.send(drain(stderr));
    });
    let status = wait_for_child(&mut child, timeout);
    let peak_commit = job.peak_commit();
    // Close even on errors: kill remaining assigned descendants before draining pipes.
    drop(job);
    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let stdout = out_rx
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| ProviderError::ResolverProcessControl)?
        .map_err(|_| ProviderError::ResolverFailed)?;
    let stderr = err_rx
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| ProviderError::ResolverProcessControl)?
        .map_err(|_| ProviderError::ResolverFailed)?;
    let status = status?;
    if stdout.1 || stderr.1 {
        return Err(ProviderError::ResolverOutputTooLarge);
    }
    if !status.success() {
        return Err(ProviderError::ResolverFailed);
    }
    Ok(Output {
        stdout: stdout.0,
        peak_commit: peak_commit?,
    })
}
