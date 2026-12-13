//! Rule engine. All compatibility knowledge lives in `/rules/*.toml`; this file only matches.
use crate::{cpuid::{self, Cpu}, report::Report};
use alloc::{collections::BTreeMap, format, string::{String, ToString}, vec::Vec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level { A, B, C, D, E, Unsupported }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component { Firmware, Memory, Cpu, Gpu, Audio, Ethernet, Wifi, Bluetooth, Storage, Usb, Laptop }

impl Component {
    pub fn name(self) -> &'static str {
        match self {
            Self::Firmware => "Firmware",
            Self::Memory => "Memory",
            Self::Cpu => "Processor",
            Self::Gpu => "Graphics",
            Self::Audio => "Sound",
            Self::Ethernet => "Ethernet",
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::Storage => "Storage",
            Self::Usb => "USB",
            Self::Laptop => "Laptop parts",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status { Works, Limited, NoAcceleration, NotWorking }

/// Every condition that is present must hold. Lists match when any entry matches.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct When {
    /// "8086:3e92" or "8086:*". Device conditions make the rule run once per device.
    pub pci: Vec<String>,
    /// Hex prefix of the PCI class: "03", "0106".
    pub class: Vec<String>,
    /// HDA codec, same syntax as `pci`.
    pub codec: Vec<String>,
    /// USB interface class prefix: "e001" is Bluetooth.
    pub usb_class: Vec<String>,
    /// USB device, same syntax as `pci`.
    pub usb: Vec<String>,
    pub cpu_vendor: Option<String>,
    pub cpu_family: Vec<u32>,
    pub cpu_model: Vec<u32>,
    /// Matches when at least one of these CPU features is missing.
    pub cpu_lacks: Vec<String>,
    pub uefi: Option<bool>,
    pub secure_boot: Option<bool>,
    pub memory_below_mib: Option<u64>,
    pub laptop: Option<bool>,
}

/// What the loader does on a match. Names refer to entries of the library on the drive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Actions {
    pub kexts: Vec<String>,
    pub kernel_patches: Vec<String>,
    pub acpi: Vec<String>,
    /// SMBIOS model, e.g. "iMac20,1".
    pub smbios: Option<String>,
    /// Device properties: name to hex bytes, injected on the matched device.
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub component: Component,
    #[serde(default)]
    pub when: When,
    pub status: Status,
    /// Support level; required for `cpu` and `gpu` rules, which decide the total.
    pub level: Option<Level>,
    /// Explanation shown to the user.
    pub note: String,
    /// Manual firmware step the user has to do, if any.
    pub step: Option<String>,
    /// Where the fact comes from.
    pub source: String,
    #[serde(default)]
    pub actions: Actions,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    pub text: String,
    /// The requirement is not met when this matches.
    #[serde(default)]
    pub fails: Option<When>,
    pub source: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    #[serde(default, rename = "rule")]
    pub rules: Vec<Rule>,
    #[serde(default, rename = "requirement")]
    pub requirements: Vec<Requirement>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub component: Component,
    pub name: String,
    pub status: Status,
    pub level: Option<Level>,
    pub note: String,
    pub rule: String,
    pub actions: Actions,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub level: Level,
    pub findings: Vec<Finding>,
    /// (text, met); `None` when this report cannot tell.
    pub requirements: Vec<(String, Option<bool>)>,
    pub steps: Vec<String>,
}

/// One thing a rule can be tested against.
#[derive(Clone, Copy, Default)]
struct Subject { pci: Option<(u16, u16)>, class: Option<u32>, codec: Option<(u16, u16)>, usb: Option<(u16, u16)>, usb_class: Option<u32> }

fn id_matches(patterns: &[String], id: Option<(u16, u16)>) -> bool {
    let Some((v, d)) = id else { return patterns.is_empty() };
    patterns.is_empty() || patterns.iter().any(|p| *p == format!("{v:04x}:{d:04x}") || *p == format!("{v:04x}:*"))
}
fn class_matches(prefixes: &[String], class: Option<u32>) -> bool {
    let Some(c) = class else { return prefixes.is_empty() };
    let c = format!("{c:06x}");
    prefixes.is_empty() || prefixes.iter().any(|p| c.starts_with(p.as_str()))
}

impl When {
    fn per_device(&self) -> bool {
        !(self.pci.is_empty() && self.class.is_empty() && self.codec.is_empty() && self.usb.is_empty() && self.usb_class.is_empty())
    }
    fn matches(&self, s: Subject, r: &Report, cpu: &Cpu) -> bool {
        id_matches(&self.pci, s.pci) && class_matches(&self.class, s.class)
            && id_matches(&self.codec, s.codec) && id_matches(&self.usb, s.usb)
            && class_matches(&self.usb_class, s.usb_class)
            && self.cpu_vendor.as_ref().is_none_or(|v| *v == cpu.vendor)
            && (self.cpu_family.is_empty() || self.cpu_family.contains(&cpu.family))
            && (self.cpu_model.is_empty() || self.cpu_model.contains(&cpu.model))
            && (self.cpu_lacks.is_empty() || self.cpu_lacks.iter().any(|f| !cpu.has(f)))
            && self.uefi.is_none_or(|v| v == r.firmware.uefi)
            && self.secure_boot.is_none_or(|v| Some(v) == r.firmware.secure_boot)
            && self.memory_below_mib.is_none_or(|v| r.memory_mib < v)
            && self.laptop.is_none_or(|v| v == r.board.is_laptop())
    }
}

impl RuleSet {
    /// Parses and validates one or more rule files, keeping their order.
    pub fn parse<'a>(files: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut all = Self::default();
        for text in files {
            let mut set: Self = toml::from_str(text).map_err(|e| e.to_string())?;
            all.rules.append(&mut set.rules);
            all.requirements.append(&mut set.requirements);
        }
        all.validate()?;
        Ok(all)
    }

    fn validate(&self) -> Result<(), String> {
        let mut ids: Vec<&str> = self.rules.iter().map(|r| r.id.as_str()).collect();
        ids.sort_unstable();
        if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
            return Err(format!("duplicate rule id {}", w[0]));
        }
        let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let whens = self.rules.iter().map(|r| (&r.id, &r.when))
            .chain(self.requirements.iter().filter_map(|r| Some((&r.id, r.fails.as_ref()?))));
        for (id, w) in whens {
            for p in w.pci.iter().chain(&w.codec).chain(&w.usb) {
                let ok = p.split_once(':').is_some_and(|(v, d)| hex(v, 4) && (d == "*" || hex(d, 4)));
                if !ok { return Err(format!("{id}: bad device id {p:?}")); }
            }
            for p in w.class.iter().chain(&w.usb_class) {
                if !(1..=6).any(|n| hex(p, n)) { return Err(format!("{id}: bad class {p:?}")); }
            }
            if let Some(f) = w.cpu_lacks.iter().find(|f| !cpuid::is_known_feature(f)) {
                return Err(format!("{id}: unknown CPU feature {f:?}"));
            }
        }
        for r in &self.rules {
            if matches!(r.component, Component::Cpu | Component::Gpu) && r.level.is_none() {
                return Err(format!("{}: cpu and gpu rules need a level", r.id));
            }
            if let Some((k, v)) = r.actions.properties.iter().find(|(_, v)| v.len() % 2 != 0 || !hex(v, v.len())) {
                return Err(format!("{}: property {k} is not hex bytes: {v:?}", r.id));
            }
        }
        Ok(())
    }

    /// First matching rule wins: per device for device rules, per component for the others.
    pub fn evaluate(&self, r: &Report) -> Verdict {
        let cpu = r.cpu();
        let mut findings: Vec<Finding> = Vec::new();
        let mut steps: Vec<String> = Vec::new();
        let mut add = |rule: &Rule, name: String| {
            if let Some(s) = &rule.step && !steps.contains(s) {
                steps.push(s.clone());
            }
            findings.push(Finding {
                component: rule.component, name, status: rule.status, level: rule.level,
                note: rule.note.clone(), rule: rule.id.clone(), actions: rule.actions.clone(),
            });
        };

        let mut done: Vec<Component> = Vec::new();
        for rule in self.rules.iter().filter(|x| !x.when.per_device()) {
            if !done.contains(&rule.component) && rule.when.matches(Subject::default(), r, &cpu) {
                done.push(rule.component);
                add(rule, match rule.component {
                    Component::Cpu => cpu.brand.clone(),
                    Component::Memory => format!("{} GB", r.memory_mib.div_ceil(1024)),
                    Component::Firmware => format!("{} {}", r.firmware.vendor, r.firmware.revision).trim().into(),
                    Component::Laptop => format!("{} {}", r.board.system_vendor, r.board.system_product).trim().into(),
                    _ => String::new(),
                });
            }
        }

        let named = |name: &str, kind: &str, v: u16, d: u16| {
            if name.is_empty() { format!("{kind} {v:04x}:{d:04x}") } else { format!("{name} ({v:04x}:{d:04x})") }
        };
        let pci = r.pci.iter().map(|d| (
            Subject { pci: Some((d.vendor, d.device)), class: Some(d.class), ..Default::default() },
            named(&d.name, "PCI", d.vendor, d.device)));
        let codecs = r.codecs.iter().map(|d| (
            Subject { codec: Some((d.vendor, d.device)), ..Default::default() },
            named(&d.name, "HDA codec", d.vendor, d.device)));
        let usb = r.usb.iter().map(|d| (
            Subject { usb: Some((d.vendor, d.product)), usb_class: Some(d.class), ..Default::default() },
            named(&d.name, "USB", d.vendor, d.product)));
        for (subject, name) in pci.chain(codecs).chain(usb) {
            if let Some(rule) = self.rules.iter().find(|x| x.when.per_device() && x.when.matches(subject, r, &cpu)) {
                add(rule, name);
            }
        }
        findings.sort_by_key(|f| f.component);

        // The worst CPU verdict and the best GPU decide; one usable GPU is enough.
        let of = |c| findings.iter().filter(move |f| f.component == c).filter_map(|f| f.level);
        let cpu_level = of(Component::Cpu).max().unwrap_or(Level::Unsupported);
        let gpu_level = of(Component::Gpu).min().unwrap_or(Level::D);
        let blocked = findings.iter().filter_map(|f| f.level).any(|l| l == Level::Unsupported);
        let level = if blocked { Level::Unsupported } else { cpu_level.max(gpu_level) };
        let requirements = self.requirements.iter()
            .map(|q| (q.text.clone(), q.fails.as_ref().map(|w| !w.matches(Subject::default(), r, &cpu))))
            .collect();
        Verdict { level, findings, requirements, steps }
    }
}
