//! Hardware report of this computer, and the list of USB drives.
use crate::error::Result;
use unimac_core::report::{HdaCodec, PciDevice, Report, UsbDevice};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
#[cfg(windows)]
#[path = "windows.rs"]
mod os;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "unsupported.rs"]
mod os;

pub use os::{collect, disks, open};

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    /// `\\.\PhysicalDrive3` or `/dev/sdb`.
    pub path: String,
    pub name: String,
    pub size: u64,
    /// Drive letters or mount points.
    pub mounts: Vec<String>,
    pub usb: bool,
    pub removable: bool,
    /// Holds the running system.
    pub system: bool,
}

impl Disk {
    /// The only place that decides which disks may be erased.
    pub fn is_allowed(&self) -> bool {
        self.usb && self.removable && !self.system && self.size > 0
    }
    pub fn label(&self) -> String {
        let mounts = if self.mounts.is_empty() { String::new() } else { format!(" [{}]", self.mounts.join(", ")) };
        format!("{}, {:.1} GB{mounts}", self.name, self.size as f64 / 1e9)
    }
}

pub fn usb_drives() -> Result<Vec<Disk>> {
    Ok(disks()?.into_iter().filter(Disk::is_allowed).collect())
}

/// Finds `key` in a Windows hardware ID and reads the hex digits after it.
#[cfg_attr(not(windows), allow(dead_code))]
fn hex_after(id: &str, key: &str, digits: usize) -> Option<u32> {
    let at = id.find(key)? + key.len();
    u32::from_str_radix(id.get(at..at + digits)?, 16).ok()
}

/// Adds one Windows device to the report. `ids` are its hardware and compatible IDs.
#[cfg_attr(not(windows), allow(dead_code))]
fn add_device(r: &mut Report, ids: &[String], name: &str, address: &str) {
    let ids: Vec<String> = ids.iter().map(|i| i.to_ascii_uppercase()).collect();
    let find = |key: &str, digits: usize| ids.iter().find_map(|i| hex_after(i, key, digits));
    let Some(bus) = ids.first().and_then(|i| i.split('\\').next()) else { return };
    let name = name.to_owned();
    match bus {
        "PCI" => {
            let (Some(v), Some(d), Some(class)) = (find("VEN_", 4), find("&DEV_", 4), find("&CC_", 6)) else { return };
            let sub = find("SUBSYS_", 8).unwrap_or(0);
            r.pci.push(PciDevice {
                address: address.into(), vendor: v as u16, device: d as u16,
                subsystem_vendor: sub as u16, subsystem: (sub >> 16) as u16,
                class, revision: find("&REV_", 2).unwrap_or(0) as u8, name,
            });
        }
        // INTELAUDIO is the same codec behind Intel Smart Sound. FUNC_01 is audio, FUNC_02 is a modem.
        "HDAUDIO" | "INTELAUDIO" if find("FUNC_", 2) == Some(1) => {
            if let (Some(v), Some(d)) = (find("VEN_", 4), find("&DEV_", 4)) {
                r.codecs.push(HdaCodec { vendor: v as u16, device: d as u16, name });
            }
        }
        "USB" => {
            let (Some(v), Some(p)) = (find("VID_", 4), find("PID_", 4)) else { return };
            let class = find("CLASS_", 2).unwrap_or(0) << 16 | find("SUBCLASS_", 2).unwrap_or(0) << 8 | find("PROT_", 2).unwrap_or(0);
            r.usb.push(UsbDevice { vendor: v as u16, product: p as u16, class, name });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_removable_usb_drives_are_offered() {
        let stick = Disk { path: "x".into(), name: "Stick".into(), size: 16_000_000_000, mounts: vec!["E:".into()], usb: true, removable: true, system: false };
        assert!(stick.is_allowed());
        assert_eq!(stick.label(), "Stick, 16.0 GB [E:]");
        for bad in [
            Disk { system: true, ..stick.clone() },     // Windows To Go stick
            Disk { usb: false, ..stick.clone() },       // internal card reader or hot-swap bay
            Disk { removable: false, ..stick.clone() }, // external hard disk
            Disk { size: 0, ..stick.clone() },          // empty card reader
        ] {
            assert!(!bad.is_allowed(), "{bad:?}");
        }
    }

    /// Runs on the real computer, so on CI it proves that the system disk is never offered.
    #[test]
    fn system_disk_is_never_offered() {
        let all = disks().unwrap();
        if cfg!(windows) {
            assert!(all.iter().any(|d| d.system), "system disk was not recognised: {all:?}");
        }
        assert!(usb_drives().unwrap().iter().all(|d| !d.system && d.usb));
    }

    #[test]
    fn windows_ids_become_devices() {
        let mut r = Report::default();
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        add_device(&mut r, &s(&["PCI\\VEN_8086&DEV_3E92&SUBSYS_86941043&REV_00", "PCI\\VEN_8086&DEV_3E92&CC_030000"]), "Intel(R) UHD Graphics 630", "0000:00:02.0");
        add_device(&mut r, &s(&["HDAUDIO\\FUNC_01&VEN_10EC&DEV_0892&SUBSYS_10438698&REV_1003"]), "Realtek", "");
        add_device(&mut r, &s(&["HDAUDIO\\FUNC_02&VEN_14F1&DEV_2BFA"]), "Modem", "");
        add_device(&mut r, &s(&["USB\\VID_8087&PID_0029&REV_0001", "USB\\Class_E0&SubClass_01&Prot_01"]), "Bluetooth", "");
        add_device(&mut r, &s(&["ACPI\\PNP0A08"]), "", "");
        add_device(&mut r, &[], "", "");
        let d = &r.pci[0];
        assert_eq!((d.vendor, d.device, d.class, d.subsystem_vendor, d.subsystem), (0x8086, 0x3e92, 0x030000, 0x1043, 0x8694));
        assert_eq!((r.pci.len(), r.codecs.len(), r.codecs[0].device), (1, 1, 0x0892));
        assert_eq!((r.usb[0].vendor, r.usb[0].class), (0x8087, 0xe00101));
    }
}
