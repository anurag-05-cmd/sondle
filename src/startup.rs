//! Numeric playback events for the flight recorder and optional stderr trace.
//! No provider data or user input is included.
use std::{
    cell::Cell,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
static ENABLED: OnceLock<bool> = OnceLock::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
thread_local! { static ACTIVE: Cell<Trace> = const { Cell::new(Trace(0)) }; }

#[derive(Default, Clone, Copy)]
pub struct Trace(u64);
pub struct Scope(Trace);
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}
pub fn micros() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_micros() as u64
}
pub fn tracing() -> bool {
    *ENABLED.get_or_init(|| std::env::var_os("SONDLE_PLAYBACK_TRACE").is_some_and(|v| v == "1"))
}
impl Trace {
    pub fn id(self) -> u64 {
        self.0
    }
    pub fn value(self, stage: &'static str, value: u64) {
        self.write(stage, micros(), value)
    }

    pub fn start(stage: &'static str) -> Self {
        let op = Self(NEXT.fetch_add(1, Ordering::Relaxed));
        op.mark(stage);
        op
    }
    pub fn or_start(self, stage: &'static str) -> Self {
        if self.0 == 0 {
            Self::start(stage)
        } else {
            self
        }
    }
    pub fn current() -> Self {
        ACTIVE.get()
    }
    #[must_use]
    pub fn enter(self) -> Scope {
        Scope(ACTIVE.replace(self))
    }
    pub fn mark(self, stage: &'static str) {
        if self.0 != 0 {
            self.write(stage, micros(), 0)
        }
    }
    fn write(self, stage: &'static str, us: u64, value: u64) {
        crate::diagnostics::record(self.0, stage, us, value);
        if !tracing() {
            return;
        }
        // Only opt-in stderr tracing pays formatting costs. A broken or
        // closed diagnostic pipe must never panic a media worker. Write the
        // complete line together, including on shutdown with tasks in flight.
        stderr_line(format_args!(
            r#"playback_trace={{"op":{},"us":{us},"stage":"{stage}","value":{value}}}"#,
            self.0
        ));
    }
}
pub fn mark(stage: &'static str) {
    ACTIVE.get().mark(stage)
}
pub fn measure(stage: &'static str, value: u64) {
    let op = ACTIVE.get();
    if op.0 != 0 {
        op.write(stage, micros(), value)
    }
}
pub fn active() -> bool {
    ACTIVE.get().0 != 0
}
pub fn at(stage: &'static str, us: u64) {
    let op = ACTIVE.get();
    if op.0 != 0 {
        op.write(stage, us, 0)
    }
}

/// Observational output cannot be allowed to terminate playback when its
/// reader exits. This path is never called by the audio callback.
pub fn stderr_line(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let mut line = args.to_string();
    line.push('\n');
    let _ = std::io::stderr().write_all(line.as_bytes());
}
