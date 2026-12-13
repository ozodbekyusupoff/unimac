#![no_std]
#![no_main]
extern crate alloc;

mod apfs;
mod disk;
mod dmg;
mod hda;
mod hfs;
mod log;
mod probe;
mod protocols;
mod start;

use alloc::{string::String, vec::Vec};
use core::time::Duration;
use uefi::{Status, boot, entry, helpers, proto::console::text::{Key, ScanCode}, runtime::{self, ResetType}, system};
use unimac_core::{report::Report, rules::{RuleSet, Verdict}, smbios::{DESKTOP, LAPTOP}};

const WAIT_SECONDS: u32 = 10;

#[entry]
fn main() -> Status {
    if helpers::init().is_err() {
        return Status::ABORTED;
    }
    // The firmware resets the computer after 5 minutes otherwise.
    let _ = boot::set_watchdog_timer(0, 0x10000, None);
    let _ = system::with_stdout(|o| o.clear());
    log::init();
    info!("start", "unimac-boot {}", env!("CARGO_PKG_VERSION"));

    let (report, dump) = probe::collect();
    for p in &report.problems {
        error!("probe", "{p}");
    }
    match evaluate(&report) {
        Ok(v) => {
            for f in &v.findings {
                info!("rules", "{:?}: {} - {:?} ({})", f.component, f.name, f.status, f.rule);
            }
            info!("verdict", "level {:?}", v.level);
            for s in &v.steps {
                info!("step", "{s}");
            }
        }
        Err(e) => error!("rules", "{e}"),
    }
    info!("boot", "saving a hardware report; starting macOS is experimental");

    uefi::println!("\nP - save the report now, Esc - restart without saving. Saving in {WAIT_SECONDS} s.");
    if ask() {
        match probe::save(&report, &dump) {
            Ok(path) => info!("saved", "{path}"),
            Err(e) => error!("saved", "cannot write the report: {}", e.status()),
        }
        // After the report: a driver from a damaged disk may hang, and the report must survive that.
        match dmg::open() {
            Ok(Some(_)) => {}
            Ok(None) => info!("dmg", "no macOS image on this drive"),
            Err(e) => error!("dmg", "cannot open BaseSystem.dmg: {}", e.status()),
        }
        hfs::publish();
        apfs::start_drivers();
        let found = apfs::find_boot_efi();
        for (_, path) in &found {
            info!("boot", "found {path}");
        }
        info!("done", "report finished");
        uefi::println!("\nB - try to start macOS Recovery (experimental, expect a hang or a restart), any other key - restart.");
        let key = loop {
            match read_key() {
                Some(k) => break k,
                None => boot::stall(Duration::from_millis(50)),
            }
        };
        if let (Key::Printable(c), Some((volume, path))) = (key, found.first()) && matches!(char::from(c), 'b' | 'B') {
            if let Err(e) = protocols::install_all(if report.board.is_laptop() { &LAPTOP } else { &DESKTOP }).and_then(|()| start::boot_efi(*volume, path)) {
                error!("start", "boot.efi returned: {}", e.status());
            }
            boot::stall(Duration::from_secs(10));
        }
    }
    runtime::reset(ResetType::COLD, Status::SUCCESS, None);
    Status::SUCCESS
}

fn evaluate(report: &Report) -> Result<Verdict, String> {
    let files = disk::root().and_then(|mut r| disk::read_all(&mut r, "UNIMAC\\rules", ".toml"))
        .map_err(|e| alloc::format!("cannot read UNIMAC\\rules: {}", e.status()))?;
    let texts: Vec<String> = files.into_iter().map(String::from_utf8).collect::<Result<_, _>>()
        .map_err(|_| String::from("a rule file is not UTF-8"))?;
    Ok(RuleSet::parse(texts.iter().map(String::as_str))?.evaluate(report))
}

fn read_key() -> Option<Key> {
    system::with_stdin(|i| i.read_key()).ok().flatten()
}

/// `false` only when the user pressed Esc.
fn ask() -> bool {
    for _ in 0..WAIT_SECONDS * 20 {
        match read_key() {
            Some(Key::Special(ScanCode::ESCAPE)) => return false,
            Some(Key::Printable(c)) if matches!(char::from(c), 'p' | 'P') => return true,
            _ => boot::stall(Duration::from_millis(50)),
        }
    }
    true
}
