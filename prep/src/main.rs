#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod cli;

use std::process::ExitCode;
use unimac_core::rules::Status;
use unimac_prep::{job::log, text::t};

pub fn status_text(s: Status) -> &'static str {
    t(match s {
        Status::Works => "status_works",
        Status::Limited => "status_limited",
        Status::NoAcceleration => "status_no_acceleration",
        Status::NotWorking => "status_not_working",
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    log(&format!("start {} {args:?}", env!("CARGO_PKG_VERSION")));
    if args.is_empty() {
        return match app::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                log(&format!("window: {e}"));
                rfd::MessageDialog::new().set_title("UniMac").set_description(e.to_string()).show();
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(windows)]
    // SAFETY: no pointers. A window program has no console of its own; this borrows the caller's.
    unsafe { windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS) };
    match cli::run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log(&format!("error: {e}"));
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
