//! The window. It only shows state and starts jobs; all work is in the library.
use eframe::egui::{self, Color32, RichText};
use std::{path::{Path, PathBuf}, sync::{Arc, atomic::Ordering, mpsc::{self, Receiver}}, thread, time::Duration};
use unimac_core::{report::Report, rules::{Level, Status, Verdict}};
use unimac_prep::{error::{Error, Result}, evaluate, hw::{self, Disk}, image, job::{Job, log, log_path}, text::{t, tf}, writer::{self, Plan}};

const GREEN: Color32 = Color32::from_rgb(0x2e, 0x7d, 0x32);
const AMBER: Color32 = Color32::from_rgb(0x9a, 0x5b, 0x00);
const RED: Color32 = Color32::from_rgb(0xb7, 0x1c, 0x1c);
/// Apple's current image is 0.96 GB; used only until the real size is known.
const DOWNLOAD_SIZE: u64 = 1 << 30;

#[derive(PartialEq, Clone, Copy)]
enum Choice { Download, File, ProbeOnly }
#[derive(PartialEq, Clone, Copy)]
enum Ask { Nothing, Unverified, Erase }
enum Outcome { Done, Saved, ImageFile(PathBuf), Failed(String) }
#[derive(Clone)]
enum Target { Library, Drive(Disk), ImageFile(PathBuf) }

struct App {
    report: Option<Report>,
    verdict: Option<Verdict>,
    /// Name of an opened report; `None` while showing this computer.
    other: Option<String>,
    problem: Option<String>,
    checking: Option<Receiver<Result<Report>>>,
    this_computer: Option<Report>,
    choice: Choice,
    file: Option<PathBuf>,
    /// Recovery image from an earlier download.
    saved: Option<PathBuf>,
    drives: Vec<Disk>,
    drive: usize,
    ask: Ask,
    /// What the open question is about.
    target: Target,
    running: Option<(Arc<Job>, Receiver<Outcome>)>,
    outcome: Option<Outcome>,
}

pub fn run() -> std::result::Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([660.0, 860.0]).with_min_inner_size([520.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(t("title"), options, Box::new(|cc| {
        cc.egui_ctx.set_theme(egui::Theme::Light);
        Ok(Box::new(App::new(cc.egui_ctx.clone())))
    }))
}

impl App {
    fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(hw::collect());
            ctx.request_repaint();
        });
        let mut app = Self {
            report: None, verdict: None, other: None, problem: None, checking: Some(rx), this_computer: None,
            choice: Choice::Download, file: None, saved: None, drives: Vec::new(), drive: 0, ask: Ask::Nothing, target: Target::Library, running: None, outcome: None,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        self.drive = 0;
        self.saved = image::saved(&image::library());
        self.drives = hw::usb_drives().unwrap_or_else(|e| {
            log(&format!("drives: {e}"));
            self.problem = Some(e.to_string());
            Vec::new()
        });
    }

    fn show_report(&mut self, r: Report, name: Option<String>) {
        self.verdict = Some(evaluate(&r));
        self.report = Some(r);
        self.other = name;
        self.problem = None;
    }

    fn open_report(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("UniMac report", &["json"]).pick_file() else { return };
        let loaded = std::fs::read_to_string(&p).map_err(|e| e.to_string())
            .and_then(|s| Report::from_json(&s).map_err(|e| e.to_string()));
        match loaded {
            Ok(r) => self.show_report(r, Some(p.display().to_string())),
            Err(e) => self.problem = Some(e),
        }
    }

    fn save_report(&mut self) {
        let Some(r) = &self.report else { return };
        let Some(p) = rfd::FileDialog::new().set_file_name("report.json").save_file() else { return };
        if let Err(e) = std::fs::write(p, r.to_json()) {
            self.problem = Some(e.to_string());
        }
    }

    fn plan(&self) -> Plan {
        Plan { image: self.file.clone().filter(|_| self.choice == Choice::File), report: self.this_computer.clone() }
    }
    fn needed(&self) -> u64 {
        self.plan().needed().unwrap_or(0) + if self.choice == Choice::Download { DOWNLOAD_SIZE } else { 0 }
    }

    fn start(&mut self, ctx: &egui::Context, target: Target) {
        let (job, (tx, rx)) = (Arc::new(Job::default()), mpsc::channel());
        let (plan, download) = (self.plan(), self.choice == Choice::Download);
        let (worker, ctx) = (job.clone(), ctx.clone());
        thread::spawn(move || {
            let result = match &target {
                Target::Drive(d) => create(d, plan, download, &worker).map(|()| Outcome::Done),
                Target::ImageFile(p) => create_file(p, plan, download, &worker).map(|()| Outcome::ImageFile(p.clone())),
                Target::Library => image::obtain(&image::library(), &worker).map(|_| Outcome::Saved),
            };
            let outcome = match result {
                Ok(o) => o,
                Err(e) => {
                    log(&format!("error: {e}"));
                    if !matches!(target, Target::Drive(_)) {
                        let _ = tx.send(Outcome::Failed(tf("failed", e)));
                        return ctx.request_repaint();
                    }
                    let state = t(if worker.erased.load(Ordering::Relaxed) { "drive_left_empty" } else { "drive_untouched" });
                    Outcome::Failed(format!("{}\n{state}", tf("failed", e)))
                }
            };
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
        self.outcome = None;
        self.running = Some((job, rx));
    }

    fn poll(&mut self) {
        if let Some(r) = self.checking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.checking = None;
            match r {
                Ok(r) => {
                    self.this_computer = Some(r.clone());
                    self.show_report(r, None);
                }
                Err(e) => self.problem = Some(e.to_string()),
            }
        }
        if let Some(o) = self.running.as_ref().and_then(|(_, rx)| rx.try_recv().ok()) {
            self.running = None;
            self.outcome = Some(o);
            self.refresh();
        }
    }

    fn computer(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.other.as_ref().map_or(t("computer").into(), |n| tf("other_computer", n)));
        if self.checking.is_some() {
            ui.horizontal(|ui| { ui.spinner(); ui.label(t("checking")); });
        }
        if let Some(p) = &self.problem {
            ui.colored_label(RED, p);
        }
        if let Some(v) = &self.verdict {
            let color = match v.level { Level::A | Level::B => GREEN, Level::C | Level::D => AMBER, _ => RED };
            ui.label(RichText::new(t(&format!("level_{:?}", v.level))).size(18.0).strong().color(color));
            ui.add_space(4.0);
            for f in &v.findings {
                let color = match f.status { Status::Works => GREEN, Status::NotWorking => RED, _ => AMBER };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::status_text(f.status)).color(color).strong());
                    ui.label(format!("{}: {}", f.component.name(), f.name));
                });
                ui.indent(&f.name, |ui| ui.label(RichText::new(&f.note).small()));
            }
            if !v.steps.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(t("steps")).strong());
                for s in &v.steps {
                    ui.label(format!("• {s}"));
                }
            }
            ui.collapsing(t("requirements"), |ui| {
                for (text, met) in &v.requirements {
                    let (key, color) = match met { Some(true) => ("req_met", GREEN), Some(false) => ("req_failed", RED), None => ("req_unknown", AMBER) };
                    ui.horizontal_wrapped(|ui| { ui.label(text); ui.colored_label(color, t(key)); });
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(self.report.is_some(), egui::Button::new(t("save_report"))).clicked() {
                self.save_report();
            }
            if ui.button(t("open_report")).clicked() {
                self.open_report();
            }
        });
    }

    fn image(&mut self, ui: &mut egui::Ui) {
        ui.heading(t("image"));
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.choice, Choice::Download, t(if self.saved.is_some() { "image_saved" } else { "image_download" }));
            if self.saved.is_none() && ui.button(t("image_download_only")).clicked() {
                let ctx = ui.ctx().clone();
                self.start(&ctx, Target::Library);
            }
        });
        if let Some(p) = &self.saved {
            ui.indent("saved", |ui| ui.label(RichText::new(p.display().to_string()).small()));
        }
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.choice, Choice::File, t("image_file"));
            if self.choice == Choice::File {
                if ui.button(t("image_choose")).clicked() && let Some(p) = rfd::FileDialog::new().add_filter("BaseSystem.dmg", &["dmg"]).pick_file() {
                    match image::check_file(&p) {
                        Ok(_) => (self.file, self.problem) = (Some(p), None),
                        Err(e) => self.problem = Some(e.to_string()),
                    }
                }
                ui.label(self.file.as_ref().map_or(t("image_none").into(), |p| p.display().to_string()));
            }
        });
        ui.radio_value(&mut self.choice, Choice::ProbeOnly, t("image_probe_only"));
    }

    fn drive(&mut self, ui: &mut egui::Ui) {
        ui.heading(t("drive"));
        ui.horizontal(|ui| {
            if self.drives.is_empty() {
                ui.label(t("drive_none"));
            } else {
                let drives = &self.drives;
                egui::ComboBox::from_id_salt("drive").width(380.0)
                    .show_index(ui, &mut self.drive, drives.len(), |i| drives[i].label());
            }
            if ui.button(t("refresh")).clicked() {
                self.refresh();
            }
        });
        if self.drives.get(self.drive).is_some_and(|d| d.size < self.needed()) {
            ui.colored_label(RED, tf("drive_small", format!("{:.1} GB", self.needed() as f64 / 1e9)));
        }
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        if let Some((job, _)) = &self.running {
            let (step, part) = job.progress();
            if !step.is_empty() {
                ui.label(t(step));
            }
            ui.add(egui::ProgressBar::new(part).show_percentage());
            let stopping = job.check().is_err();
            if ui.add_enabled(!stopping, egui::Button::new(t(if stopping { "cancelling" } else { "cancel" }))).clicked() {
                job.cancel();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        match &self.outcome {
            Some(Outcome::Done) => {
                ui.colored_label(GREEN, RichText::new(t("done")).strong());
                for k in ["next_1", "next_2", "next_3"] { ui.label(t(k)); }
            }
            Some(Outcome::Saved) => { ui.colored_label(GREEN, tf("image_saved_to", image::library().display())); }
            Some(Outcome::ImageFile(p)) => {
                ui.colored_label(GREEN, RichText::new(tf("image_file_done", p.display())).strong());
                ui.label(t("image_file_hint"));
            }
            Some(Outcome::Failed(m)) => { ui.colored_label(RED, m); }
            None => {}
        }
        let has_image = self.choice != Choice::File || self.file.is_some();
        let drive = self.drives.get(self.drive).filter(|d| d.size >= self.needed()).cloned();
        ui.horizontal(|ui| {
            let create = egui::Button::new(RichText::new(t("create")).size(18.0));
            if ui.add_enabled(has_image && drive.is_some(), create).clicked() && let Some(d) = drive {
                self.request(ui.ctx(), Target::Drive(d));
            }
            if ui.add_enabled(has_image, egui::Button::new(t("create_file"))).clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("Disk image", &["img"]).set_file_name("UniMac.img").save_file() {
                self.request(ui.ctx(), Target::ImageFile(p));
            }
            if ui.button(t("show_log")).clicked() {
                open_file(&log_path());
            }
        });
    }

    /// Asks what must be asked, then starts.
    fn request(&mut self, ctx: &egui::Context, target: Target) {
        let unsigned = self.choice == Choice::File && self.file.as_deref().and_then(image::chunklist_for).is_none();
        self.target = target;
        if unsigned { self.ask = Ask::Unverified } else { self.confirmed(ctx) }
    }

    /// The image is accepted. Only a drive needs one more question.
    fn confirmed(&mut self, ctx: &egui::Context) {
        if let Target::Drive(_) = self.target {
            self.ask = Ask::Erase;
        } else {
            self.ask = Ask::Nothing;
            self.start(ctx, self.target.clone());
        }
    }

    fn dialog(&mut self, ctx: &egui::Context) {
        let (title, body, yes, no) = match (self.ask, &self.target) {
            (Ask::Unverified, _) => ("unverified_title", t("unverified_body").into(), "unverified_yes", "cancel"),
            (Ask::Erase, Target::Drive(d)) => ("confirm_title", tf("confirm_body", d.label()), "confirm_yes", "confirm_no"),
            _ => return,
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("ask")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(t(title));
            ui.label(body);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(t(no)).clicked() { answer = Some(false); }
                if ui.button(RichText::new(t(yes)).color(RED)).clicked() { answer = Some(true); }
            });
        });
        if modal.should_close() {
            answer = Some(false);
        }
        match (answer, self.ask) {
            (Some(true), Ask::Unverified) => self.confirmed(ctx),
            (Some(true), _) => { self.ask = Ask::Nothing; self.start(ctx, self.target.clone()); }
            (Some(false), _) => self.ask = Ask::Nothing,
            (None, _) => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.poll();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.colored_label(AMBER, t("not_bootable_yet"));
                ui.separator();
                ui.add_enabled_ui(self.running.is_none(), |ui| { self.image(ui); ui.separator(); self.drive(ui); });
                ui.separator();
                ui.heading(t("start"));
                self.actions(ui);
                ui.separator();
                self.computer(ui);
            });
        });
        let ctx = ui.ctx().clone();
        self.dialog(&ctx);
    }
}

/// Fills in the downloaded image, or checks the signature of a chosen one.
fn prepare(plan: &mut Plan, download: bool, job: &Job) -> Result<()> {
    if download {
        plan.image = Some(image::obtain(&image::library(), job)?);
    } else if let Some(p) = &plan.image && let Some(list) = image::chunklist_for(p) {
        image::verify(p, &list, job)?;
    }
    Ok(())
}

/// A drive image for any computer, so it does not name this one.
fn create_file(path: &Path, mut plan: Plan, download: bool, job: &Job) -> Result<()> {
    plan.report = None;
    prepare(&mut plan, download, job)?;
    // Whole MiB, as drives have; the extra one is for the rounding.
    let size = (plan.needed()? >> 20).saturating_add(1) << 20;
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
    let result = file.set_len(size).map_err(Error::from).and_then(|()| writer::create(file, size, &plan, job));
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

fn create(disk: &Disk, mut plan: Plan, download: bool, job: &Job) -> Result<()> {
    prepare(&mut plan, download, job)?;
    if disk.size < plan.needed()? {
        return Err(Error::Message("the drive is too small".into()));
    }
    // The drive may have been swapped while the image was downloading.
    if !hw::usb_drives()?.contains(disk) {
        return Err(Error::Message("the drive was removed or changed".into()));
    }
    writer::create(hw::open(disk)?, disk.size, &plan, job)
}

fn open_file(p: &Path) {
    let program = if cfg!(windows) { "notepad" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    if let Err(e) = std::process::Command::new(program).arg(p).spawn() {
        log(&format!("cannot open the log: {e}"));
    }
}
