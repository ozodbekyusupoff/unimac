use super::Disk;
use crate::error::{Result, fail};
use std::{fs, path::Path};
use unimac_core::{acpi, cpuid, report::*, smbios};

fn text(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_owned()
}
fn hex(p: impl AsRef<Path>) -> u32 {
    u32::from_str_radix(text(p).trim_start_matches("0x"), 16).unwrap_or(0)
}
fn entries(p: &str) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

pub fn collect() -> Result<Report> {
    let mut r = Report { format: FORMAT, source: "unimac-prep".into(), ..Default::default() };
    r.cpuid = cpuid::collect(|l, s| {
        let c = core::arch::x86_64::__cpuid_count(l, s);
        [c.eax, c.ebx, c.ecx, c.edx]
    });
    match fs::read("/sys/firmware/dmi/tables/DMI") {
        Ok(t) => (r.board, r.memory_mib) = smbios::parse(&t),
        Err(e) => r.problems.push(format!("SMBIOS: {e}")),
    }
    if r.memory_mib == 0 {
        r.memory_mib = text("/proc/meminfo").split_whitespace().nth(1).and_then(|k| k.parse::<u64>().ok()).unwrap_or(0) / 1024;
    }
    let uefi = Path::new("/sys/firmware/efi").exists();
    let secure = fs::read("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c").ok();
    r.firmware = Firmware {
        uefi, vendor: text("/sys/class/dmi/id/bios_vendor"), revision: text("/sys/class/dmi/id/bios_version"),
        // efivarfs puts 4 bytes of attributes before the value.
        secure_boot: secure.and_then(|v| v.get(4).map(|b| *b == 1)).or((!uefi).then_some(false)),
    };
    for d in entries("/sys/bus/pci/devices") {
        r.pci.push(PciDevice {
            address: d.file_name().unwrap().to_string_lossy().into_owned(),
            vendor: hex(d.join("vendor")) as u16, device: hex(d.join("device")) as u16,
            subsystem_vendor: hex(d.join("subsystem_vendor")) as u16, subsystem: hex(d.join("subsystem_device")) as u16,
            class: hex(d.join("class")), revision: hex(d.join("revision")) as u8, name: String::new(),
        });
    }
    for d in entries("/sys/bus/usb/devices") {
        if d.join("bInterfaceClass").exists() {
            let device = d.canonicalize()?.parent().unwrap().to_owned();
            r.usb.push(UsbDevice {
                vendor: hex(device.join("idVendor")) as u16, product: hex(device.join("idProduct")) as u16,
                class: hex(d.join("bInterfaceClass")) << 16 | hex(d.join("bInterfaceSubClass")) << 8 | hex(d.join("bInterfaceProtocol")),
                name: text(device.join("product")),
            });
        }
    }
    for codec in entries("/proc/asound").iter().filter(|p| p.join("id").exists()).flat_map(|p| entries(&p.to_string_lossy())) {
        let t = text(&codec);
        let field = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(str::trim);
        if let Some(id) = field("Vendor Id: 0x").and_then(|v| u32::from_str_radix(v, 16).ok()) {
            r.codecs.push(HdaCodec { vendor: (id >> 16) as u16, device: id as u16, name: field("Codec:").unwrap_or("").into() });
        }
    }
    for p in entries("/sys/firmware/acpi/tables") {
        // Needs root; without it the report simply lists no tables.
        if let Some(t) = fs::read(&p).ok().and_then(|b| acpi::describe(&b)) {
            r.acpi.push(t);
        }
    }
    Ok(r)
}

pub fn disks() -> Result<Vec<Disk>> {
    let mounts = text("/proc/mounts");
    Ok(entries("/sys/block").into_iter().filter_map(|d| {
        let real = d.canonicalize().ok()?;
        let name = d.file_name()?.to_string_lossy().into_owned();
        let path = format!("/dev/{name}");
        let mounted: Vec<String> = mounts.lines().filter_map(|l| l.split_once(' '))
            .filter(|(dev, _)| dev.starts_with(&path)).filter_map(|(_, r)| r.split(' ').next()).map(Into::into).collect();
        Some(Disk {
            size: text(d.join("size")).parse::<u64>().ok()? * 512,
            name: format!("{} {}", text(d.join("device/vendor")), text(d.join("device/model"))).trim().into(),
            usb: real.components().any(|c| c.as_os_str().to_string_lossy().starts_with("usb")),
            removable: text(d.join("removable")) == "1",
            system: mounted.iter().any(|m| m == "/" || m == "/usr" || m == "/home" || m.starts_with("/boot")),
            mounts: mounted, path,
        })
    }).collect())
}

pub fn open(disk: &Disk) -> Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(m) = disk.mounts.first() {
        return fail(format!("{m} is in use; unmount it first"));
    }
    const O_EXCL: i32 = 0o200; // on a block device: fail if it is mounted
    Ok(fs::OpenOptions::new().read(true).write(true).custom_flags(O_EXCL).open(&disk.path)?)
}
