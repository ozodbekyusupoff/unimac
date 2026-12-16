#![no_std]
#![no_main]
extern crate alloc;

mod apfs;
mod disk;
mod dmg;
mod hda;
mod hfs;
mod log;
mod menu;
mod probe;
mod protocols;
mod start;

use alloc::{format, string::String, vec::Vec};
use probe::Dump;
use uefi::{Handle, Status, boot, entry, helpers, runtime::{self, ResetType}, system};
use unimac_core::{report::Report, rules::{self, RuleSet, Verdict}, smbios::{DESKTOP, LAPTOP, Mac}};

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
    let verdict = match evaluate(&report) {
        Ok(v) => {
            for f in &v.findings {
                info!("rules", "{:?}: {} - {:?} ({})", f.component, f.name, f.status, f.rule);
            }
            info!("verdict", "level {:?}", v.level);
            for s in &v.steps {
                info!("step", "{s}");
            }
            Some(v)
        }
        Err(e) => {
            error!("rules", "{e}");
            None
        }
    };
    let mut session = Session { report, dump, verdict, saved: None, found: Vec::new(), mac: None, verbose: true, safe: false };
    let mut seconds = Some(WAIT_SECONDS);
    loop {
        let items = ["Save a hardware report", "Start macOS Tahoe Recovery (experimental)", "Start options", "Show what was found in this computer", "Restart", "Turn off"];
        match menu::choose("UniMac", &session.summary(), &items.map(String::from), 0, seconds.take()) {
            Some(0) => {
                menu::clear();
                session.save();
                info!("done", "report finished");
                boot::stall(core::time::Duration::from_secs(2));
            }
            Some(1) => session.start(),
            Some(2) => session.options(),
            Some(3) => menu::show("This computer", &session.details()),
            Some(4) => runtime::reset(ResetType::COLD, Status::SUCCESS, None),
            Some(5) => runtime::reset(ResetType::SHUTDOWN, Status::SUCCESS, None),
            _ => {}
        }
    }
}

struct Session {
    report: Report,
    dump: Dump,
    verdict: Option<Verdict>,
    /// What happened to the report, for the menu.
    saved: Option<String>,
    /// Every boot.efi; filled once, because the image stays in memory.
    found: Vec<(Handle, String)>,
    /// `None`: chosen by the chassis type.
    mac: Option<&'static Mac>,
    verbose: bool,
    safe: bool,
}

impl Session {
    fn mac(&self) -> &'static Mac {
        self.mac.unwrap_or(if self.report.board.is_laptop() { &LAPTOP } else { &DESKTOP })
    }

    fn summary(&self) -> Vec<String> {
        let b = &self.report.board;
        let mut text = alloc::vec![
            format!("Computer:  {} {}", b.system_vendor, b.system_product),
            format!("Processor: {}", self.report.cpu().brand),
            format!("Result:    {}", self.verdict.as_ref().map_or("unknown, the rules on this drive cannot be read".into(), |v| format!("level {:?}", v.level))),
        ];
        text.extend(self.saved.clone());
        text
    }

    fn details(&self) -> Vec<String> {
        let mut text = self.summary();
        if let Some(v) = &self.verdict {
            for f in &v.findings {
                let status = match f.status {
                    rules::Status::Works => "compatible",
                    rules::Status::Limited => "limited",
                    rules::Status::NoAcceleration => "no acceleration",
                    rules::Status::NotWorking => "not working",
                };
                text.push(format!("{}: {} - {status}", f.component.name(), f.name));
            }
            text.extend(v.steps.iter().map(|s| format!("To do: {s}")));
        }
        text.extend(self.report.problems.iter().map(|p| format!("Problem: {p}")));
        text
    }

    fn save(&mut self) {
        self.saved = Some(match probe::save(&self.report, &self.dump) {
            Ok(path) => {
                info!("saved", "{path}");
                format!("Report saved on this drive: {path}")
            }
            Err(e) => {
                error!("saved", "cannot write the report: {}", e.status());
                format!("The report was not saved: {}", e.status())
            }
        });
    }

    fn options(&mut self) {
        let mut current = 0;
        loop {
            let on = |b| if b { "on" } else { "off" };
            let items = [
                format!("Mac model: {}{}", self.mac().model, if self.mac.is_none() { " (automatic)" } else { "" }),
                format!("Show text while starting: {}", on(self.verbose)),
                format!("Safe mode: {}", on(self.safe)),
                "Back".into(),
            ];
            let text = ["Enter changes a line. The choice lasts until restart.".into()];
            let chosen = menu::choose("Start options", &text, &items, current, None);
            current = chosen.unwrap_or(0);
            match chosen {
                Some(0) => self.mac = match self.mac {
                    None => Some(&DESKTOP),
                    Some(m) if m.model == DESKTOP.model => Some(&LAPTOP),
                    _ => None,
                },
                Some(1) => self.verbose = !self.verbose,
                Some(2) => self.safe = !self.safe,
                _ => return,
            }
        }
    }

    fn start(&mut self) {
        menu::clear();
        // The report first: whatever follows may hang, and the report must survive that.
        if self.saved.is_none() {
            self.save();
        }
        if self.found.is_empty() {
            info!("dmg", "reading macOS from the drive, this can take a few minutes");
            match dmg::open() {
                Ok(Some(_)) => {}
                Ok(None) => info!("dmg", "no macOS image on this drive"),
                Err(e) => error!("dmg", "cannot open BaseSystem.dmg: {}", e.status()),
            }
            hfs::publish();
            apfs::start_drivers();
            self.found = apfs::find_boot_efi();
            for (_, path) in &self.found {
                info!("boot", "found {path}");
            }
        }
        let chosen = match self.found.len() {
            0 => {
                let text = ["No macOS was found. Make the drive again with a macOS image, not with \"hardware probe only\".".into()];
                return menu::show("Cannot start", &text);
            }
            1 => Some(0),
            _ => {
                let names: Vec<String> = self.found.iter().map(|f| f.1.clone()).collect();
                menu::choose("Which system?", &[], &names, 0, None)
            }
        };
        let Some((volume, path)) = chosen.map(|i| &self.found[i]) else { return };
        menu::clear();
        let args = format!("{}{}keepsyms=1 debug=0x100", if self.verbose { "-v " } else { "" }, if self.safe { "-x " } else { "" });
        if let Err(e) = protocols::install_all(self.mac()).and_then(|()| start::boot_efi(*volume, path, &args)) {
            error!("start", "boot.efi returned: {}", e.status());
            menu::show("macOS did not start", &[format!("boot.efi returned {}. Take a photo of this screen. The computer restarts now.", e.status())]);
            runtime::reset(ResetType::COLD, Status::SUCCESS, None);
        }
    }
}

fn evaluate(report: &Report) -> Result<Verdict, String> {
    let files = disk::root().and_then(|mut r| disk::read_all(&mut r, "UNIMAC\\rules", ".toml"))
        .map_err(|e| alloc::format!("cannot read UNIMAC\\rules: {}", e.status()))?;
    let texts: Vec<String> = files.into_iter().map(String::from_utf8).collect::<Result<_, _>>()
        .map_err(|_| String::from("a rule file is not UTF-8"))?;
    Ok(RuleSet::parse(texts.iter().map(String::as_str))?.evaluate(report))
}
