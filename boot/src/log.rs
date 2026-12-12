//! Boot log: one JSON object per line, `{"ms":…,"level":"info","step":"pci","msg":"…"}`.
//! Every line is flushed, because the next step may hang the machine.
use crate::disk;
use alloc::{format, string::String};
use core::{arch::x86_64::_rdtsc, cell::RefCell};
use uefi::{println, proto::media::file::{File, RegularFile}};

struct State { file: Option<RegularFile>, start: u64, per_ms: u64 }
struct Global(RefCell<Option<State>>);
// SAFETY: boot services run on one processor and the loader registers no event callbacks.
unsafe impl Sync for Global {}
static LOG: Global = Global(RefCell::new(None));

fn tsc() -> u64 {
    // SAFETY: every x86-64 processor has RDTSC, and firmware runs in ring 0.
    unsafe { _rdtsc() }
}

pub fn init() {
    let t0 = tsc();
    uefi::boot::stall(core::time::Duration::from_millis(10));
    let per_ms = ((tsc() - t0) / 10).max(1);
    let file = disk::root().and_then(|mut r| disk::create(&mut disk::make_dir(&mut r, "UNIMAC")?, "boot.log"));
    let failed = file.as_ref().err().map(|e| e.status());
    *LOG.0.borrow_mut() = Some(State { file: file.ok(), start: t0, per_ms });
    if let Some(s) = failed {
        line("error", "log", &format!("cannot write boot.log: {s}"));
    }
}

pub fn line(level: &str, step: &str, msg: &str) {
    println!("[{step}] {msg}");
    if let Some(s) = LOG.0.borrow_mut().as_mut() {
        let ms = (tsc() - s.start) / s.per_ms;
        let msg = serde_json::to_string(msg).unwrap_or_else(|_| String::from("\"\""));
        let text = format!("{{\"ms\":{ms},\"level\":\"{level}\",\"step\":\"{step}\",\"msg\":{msg}}}\n");
        if let Some(f) = s.file.as_mut() {
            let _ = f.write(text.as_bytes());
            let _ = f.flush();
        }
    }
}

#[macro_export]
macro_rules! info { ($step:literal, $($a:tt)*) => { $crate::log::line("info", $step, &alloc::format!($($a)*)) } }
#[macro_export]
macro_rules! error { ($step:literal, $($a:tt)*) => { $crate::log::line("error", $step, &alloc::format!($($a)*)) } }
