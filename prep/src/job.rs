//! Progress, cancellation and the log file, shared by the window and the command line.
use crate::{error::{Error, Result}, text::t};
use std::{fs::OpenOptions, io::Write, path::PathBuf, sync::{Mutex, atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}}, time::SystemTime};

#[derive(Default)]
pub struct Job {
    cancel: AtomicBool,
    /// Set just before the first write to the drive.
    pub erased: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
    step: Mutex<&'static str>,
}

impl Job {
    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }
    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
    }
    /// `step` is a key in the locale file.
    pub fn start(&self, step: &'static str, total: u64) -> Result<()> {
        log(t(step));
        *self.step.lock().unwrap() = step;
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.check()
    }
    pub fn advance(&self, bytes: u64) -> Result<()> {
        self.done.fetch_add(bytes, Relaxed);
        self.check()
    }
    /// (step key, fraction).
    pub fn progress(&self) -> (&'static str, f32) {
        let total = self.total.load(Relaxed).max(1);
        (*self.step.lock().unwrap(), (self.done.load(Relaxed) as f32 / total as f32).min(1.0))
    }
}

pub fn log_path() -> PathBuf {
    std::env::temp_dir().join("unimac-prep.log")
}

pub fn log(msg: &str) {
    let secs = SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path()) {
        let _ = writeln!(f, "{secs} {msg}");
    }
}
