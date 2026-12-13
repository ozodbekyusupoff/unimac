//! Command line: the same operations as the window.
use std::{fs, path::{Path, PathBuf}, sync::Arc, thread, time::Duration};
use unimac_core::{report::Report, rules::Verdict};
use unimac_prep::{error::{Result, fail}, evaluate, hw, image, job::Job, text::t, writer::{self, Plan}};

const HELP: &str = "UniMac preparation tool

  unimac-prep                                  open the window
  unimac-prep check [--save FILE]              check this computer
  unimac-prep evaluate FILE                    check a saved report
  unimac-prep drives                           list USB drives that can be used
  unimac-prep download [DIR]                   download Tahoe Recovery from Apple once; later runs reuse it
  unimac-prep verify BaseSystem.dmg            check Apple's signature
  unimac-prep create --drive PATH [--image DMG] [--unverified] --erase
  unimac-prep create --disk-image FILE --size MIB [--image DMG] [--unverified]";

pub fn run(args: &[String]) -> Result<()> {
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let flag = |name: &str| args.iter().any(|a| a == name);
    let job = Arc::new(Job::default());
    match (args[0].as_str(), args.get(1)) {
        ("check", _) => {
            let r = hw::collect()?;
            if let Some(p) = option("--save") {
                fs::write(p, r.to_json())?;
            }
            print(&evaluate(&r));
        }
        ("evaluate", Some(p)) => match Report::from_json(&fs::read_to_string(p)?) {
            Ok(r) => print(&evaluate(&r)),
            Err(e) => return fail(e.to_string()),
        },
        ("drives", _) => hw::usb_drives()?.iter().for_each(|d| println!("{}  {}", d.path, d.label())),
        ("download", dir) => {
            let dir = dir.map_or_else(image::library, PathBuf::from);
            println!("{}", with_progress(&job, || image::obtain(&dir, &job))?.display());
        }
        ("verify", Some(p)) => {
            let Some(list) = image::chunklist_for(Path::new(p)) else { return fail("no BaseSystem.chunklist next to the image") };
            with_progress(&job, || image::verify(Path::new(p), &list, &job))?;
            println!("signed by Apple");
        }
        ("create", _) => {
            let image = option("--image").map(PathBuf::from);
            if let Some(p) = &image {
                image::check_file(p)?;
                match image::chunklist_for(p) {
                    Some(list) => with_progress(&job, || image::verify(p, &list, &job))?,
                    None if flag("--unverified") => {}
                    None => return fail("no BaseSystem.chunklist next to the image; add --unverified to use it anyway"),
                }
            }
            let plan = Plan { image, report: hw::collect().ok() };
            if let Some(p) = option("--disk-image") {
                let Some(mib) = option("--size").and_then(|s| s.parse::<u64>().ok()) else { return fail("--size in MiB is needed") };
                let f = fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(p)?;
                f.set_len(mib << 20)?;
                with_progress(&job, || writer::create(f, mib << 20, &plan, &job))?;
            } else {
                let Some(path) = option("--drive") else { return fail("--drive or --disk-image is needed") };
                let Some(disk) = hw::usb_drives()?.into_iter().find(|d| d.path == *path) else {
                    return fail(format!("{path} is not a removable USB drive"));
                };
                if !flag("--erase") {
                    return fail(format!("{} would be erased; add --erase to confirm", disk.label()));
                }
                if disk.size < plan.needed()? {
                    return fail("the drive is too small");
                }
                with_progress(&job, || writer::create(hw::open(&disk)?, disk.size, &plan, &job))?;
            }
            println!("{}", t("done"));
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn with_progress<T>(job: &Arc<Job>, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let shown = job.clone();
    thread::spawn(move || {
        let mut last = (String::new(), 0);
        while Arc::strong_count(&shown) > 1 {
            let (step, part) = shown.progress();
            let now = (step.to_owned(), (part * 10.0) as u32);
            if !step.is_empty() && now != last {
                eprintln!("{}: {}%", t(step), now.1 * 10);
                last = now;
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    work()
}

fn print(v: &Verdict) {
    println!("{}\n", t(&format!("level_{:?}", v.level)));
    for f in &v.findings {
        println!("{}: {} - {}\n    {}", f.component.name(), f.name, crate::status_text(f.status), f.note);
    }
    println!("\n{}:", t("requirements"));
    for (text, met) in &v.requirements {
        println!("  {text}: {}", t(match met { Some(true) => "req_met", Some(false) => "req_failed", None => "req_unknown" }));
    }
    for s in &v.steps {
        println!("\n{}: {s}", t("steps"));
    }
}
