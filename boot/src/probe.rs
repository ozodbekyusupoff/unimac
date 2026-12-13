//! Collects the hardware report. A part that fails is listed in `problems`; the rest still runs.
use crate::{disk, hda, info};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::slice;
use uefi::{Handle, Result, boot, cstr16, runtime, system};
use uefi::boot::{MemoryType, OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol};
use uefi::mem::memory_map::MemoryMap;
use uefi::proto::{ProtocolPointer, console::gop::GraphicsOutput, pci::root_bridge::PciRootBridgeIo, usb::io::UsbIo};
use uefi::runtime::VariableVendor;
use uefi::table::cfg::ConfigTableEntry;
use unimac_core::{acpi, cpuid, report::*, smbios};

/// Table bytes to be saved next to the report.
pub type Dump = Vec<(String, Vec<u8>)>;

/// Opens a protocol without taking it away from the firmware driver that uses it.
fn peek<P: ProtocolPointer + ?Sized>(handle: Handle) -> Result<ScopedProtocol<P>> {
    let params = OpenProtocolParams { handle, agent: boot::image_handle(), controller: None };
    // SAFETY: the loader is the only code running and unloads no drivers while probing.
    unsafe { boot::open_protocol(params, OpenProtocolAttributes::GetProtocol) }
}

/// Copies firmware memory.
/// SAFETY: `address` must come from a firmware table; memory is identity mapped (UEFI 2.3.4).
unsafe fn physical(address: u64, len: usize) -> Vec<u8> {
    unsafe { slice::from_raw_parts(address as *const u8, len) }.to_vec()
}

fn u32_at(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 4).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()) as u64)
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    b.get(o..o + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap()))
}

pub fn collect() -> (Report, Dump) {
    let mut r = Report { format: FORMAT, source: "unimac-boot".into(), ..Default::default() };
    let mut dump = Dump::new();

    r.firmware = Firmware {
        uefi: true,
        vendor: system::firmware_vendor().to_string(),
        revision: format!("{:#x}, UEFI {}", system::firmware_revision(), system::uefi_revision()),
        secure_boot: secure_boot(),
    };
    r.cpuid = cpuid::collect(|leaf, sub| {
        let c = core::arch::x86_64::__cpuid_count(leaf, sub);
        [c.eax, c.ebx, c.ecx, c.edx]
    });
    info!("cpu", "{}", r.cpu().brand);

    match smbios_table() {
        Some(t) => (r.board, r.memory_mib) = smbios::parse(&t),
        None => r.problems.push("no SMBIOS table".into()),
    }
    info!("smbios", "{} {}, {} MiB", r.board.board_vendor, r.board.board_product, r.memory_mib);
    tables(&mut r, &mut dump);
    info!("acpi", "{} tables", r.acpi.len());
    if let Err(e) = pci(&mut r) {
        r.problems.push(format!("PCI: {}", e.status()));
    }
    info!("pci", "{} devices, {} audio codecs", r.pci.len(), r.codecs.len());
    usb(&mut r);
    info!("usb", "{} interfaces", r.usb.len());
    displays(&mut r);
    info!("gop", "{} displays", r.displays.len());
    match boot::memory_map(MemoryType::LOADER_DATA) {
        Ok(m) => r.memory_map = m.entries().map(|d| MemoryRegion {
            kind: d.ty.0, start: d.phys_start, pages: d.page_count, attributes: d.att.bits(),
        }).collect(),
        Err(e) => r.problems.push(format!("memory map: {}", e.status())),
    }
    info!("memory", "{} regions", r.memory_map.len());
    (r, dump)
}

fn secure_boot() -> Option<bool> {
    let mut buf = [0u8; 1];
    match runtime::get_variable(cstr16!("SecureBoot"), &VariableVendor::GLOBAL_VARIABLE, &mut buf) {
        Ok((v, _)) => Some(v == [1]),
        Err(e) if e.status() == uefi::Status::NOT_FOUND => Some(false),
        Err(_) => None,
    }
}

fn config_table(guid: uefi::Guid) -> Option<u64> {
    system::with_config_table(|t| t.iter().find(|e| e.guid == guid).map(|e| e.address as u64))
}

/// The raw SMBIOS structure table.
pub fn smbios_table() -> Option<Vec<u8>> {
    // Entry points: DSP0134 3.7, 5.2.1 and 5.2.2.
    let (address, len) = if let Some(p) = config_table(ConfigTableEntry::SMBIOS3_GUID) {
        // SAFETY: the firmware published this entry point; version 3 is 0x18 bytes long.
        let e = unsafe { physical(p, 0x18) };
        (u64_at(&e, 0x10), u32_at(&e, 0x0c) as usize)
    } else if let Some(p) = config_table(ConfigTableEntry::SMBIOS_GUID) {
        // SAFETY: as above; version 2 is 0x1f bytes long.
        let e = unsafe { physical(p, 0x1f) };
        (u32_at(&e, 0x18), (u32_at(&e, 0x14) >> 16) as usize)
    } else {
        return None;
    };
    // SAFETY: address and length come from the entry point.
    Some(unsafe { physical(address, len) })
}

/// Reads a complete ACPI table at a physical address.
fn table(address: u64) -> Option<Vec<u8>> {
    if address == 0 {
        return None;
    }
    // SAFETY: the address comes from another ACPI table.
    let header = unsafe { physical(address, acpi::HEADER_LEN) };
    let len = u32_at(&header, 4) as usize;
    // No real table is near 16 MiB; a larger length means garbage.
    if !(acpi::HEADER_LEN..16 << 20).contains(&len) {
        return None;
    }
    // SAFETY: as above, with the length from the table's own header.
    Some(unsafe { physical(address, len) })
}

fn tables(r: &mut Report, dump: &mut Dump) {
    let Some(rsdp) = config_table(ConfigTableEntry::ACPI2_GUID).or_else(|| config_table(ConfigTableEntry::ACPI_GUID)) else {
        r.problems.push("no ACPI tables".into());
        return;
    };
    // ACPI 6.5, table 5.3: revision at 15, RSDT at 16; XSDT at 24 exists from revision 2.
    // SAFETY: the firmware published this address; 20 bytes exist in every revision.
    let first = unsafe { physical(rsdp, 20) };
    let xsdt = if first[15] >= 2 {
        // SAFETY: revision 2 structures are 36 bytes long.
        u64_at(&unsafe { physical(rsdp, 36) }, 24)
    } else { 0 };
    let Some(root) = table(xsdt).or_else(|| table(u32_at(&first, 16))) else {
        r.problems.push("ACPI root table is unreadable".into());
        return;
    };
    let mut all: Vec<Vec<u8>> = acpi::root_entries(&root).into_iter().filter_map(table).collect();
    // The DSDT is reachable only through the FADT: X_DSDT at 140, DSDT at 40 (table 5.9).
    if let Some(dsdt) = all.iter().find(|t| t.starts_with(b"FACP"))
        .and_then(|f| table(u64_at(f, 140)).or_else(|| table(u32_at(f, 40)))) {
        all.insert(0, dsdt);
    }
    all.insert(0, root);
    for (n, bytes) in all.into_iter().enumerate() {
        let Some(mut t) = acpi::describe(&bytes) else { continue };
        if !acpi::is_private(&t.signature) {
            let safe: String = t.signature.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            let file = format!("{n:02}-{safe}.aml");
            dump.push((file.clone(), bytes));
            t.file = Some(file);
        }
        r.acpi.push(t);
    }
}

fn pci(r: &mut Report) -> Result {
    for handle in boot::find_handles::<PciRootBridgeIo>()? {
        let mut rb = peek::<PciRootBridgeIo>(handle)?;
        let segment = rb.segment_nr();
        let devices: Vec<_> = rb.enumerate()?.iter().copied().collect();
        for dev in devices {
            let address = format!("{segment:04x}:{:02x}:{:02x}.{}", dev.bus, dev.dev, dev.fun);
            if r.pci.iter().any(|d| d.address == address) {
                continue;
            }
            // PCI 3.0, 6.1: IDs at 0, revision and class at 8, header type at 0x0e, subsystem at 0x2c.
            let id: u32 = rb.pci().read_one(dev.with_register(0))?;
            let class: u32 = rb.pci().read_one(dev.with_register(8))?;
            let header: u8 = rb.pci().read_one(dev.with_register(0x0e))?;
            let sub: u32 = if header & 0x7f == 0 { rb.pci().read_one(dev.with_register(0x2c))? } else { 0 };
            if class >> 16 == 0x0403 {
                match hda::codecs(&mut rb, dev) {
                    Ok(Some(mut c)) => r.codecs.append(&mut c),
                    Ok(None) => r.problems.push(format!("HDA {address}: controller did not answer")),
                    Err(e) => r.problems.push(format!("HDA {address}: {}", e.status())),
                }
            }
            r.pci.push(PciDevice {
                address, vendor: id as u16, device: (id >> 16) as u16,
                subsystem_vendor: sub as u16, subsystem: (sub >> 16) as u16,
                class: class >> 8, revision: class as u8, name: String::new(),
            });
        }
    }
    Ok(())
}

fn usb(r: &mut Report) {
    // No USB device at all is normal for firmware that connects them lazily.
    for handle in boot::find_handles::<UsbIo>().unwrap_or_default() {
        let Ok(mut io) = peek::<UsbIo>(handle) else { continue };
        let (Ok(d), Ok(i)) = (io.device_descriptor(), io.interface_descriptor()) else { continue };
        r.usb.push(UsbDevice {
            vendor: d.id_vendor, product: d.id_product,
            class: (i.interface_class as u32) << 16 | (i.interface_subclass as u32) << 8 | i.interface_protocol as u32,
            name: String::new(),
        });
    }
}

fn displays(r: &mut Report) {
    for handle in boot::find_handles::<GraphicsOutput>().unwrap_or_default() {
        let Ok(mut gop) = peek::<GraphicsOutput>(handle) else { continue };
        let mode = gop.current_mode_info();
        let (width, height) = mode.resolution();
        let has_framebuffer = mode.pixel_format() != uefi::proto::console::gop::PixelFormat::BltOnly;
        let display = Display {
            width: width as u32, height: height as u32, stride: mode.stride() as u32,
            pixel_format: format!("{:?}", mode.pixel_format()),
            framebuffer: if has_framebuffer { gop.frame_buffer().as_mut_ptr() as u64 } else { 0 },
        };
        // The firmware's console multiplexer shows the same screen a second time.
        if !r.displays.contains(&display) {
            r.displays.push(display);
        }
    }
}

/// Saves the report to the first free `UNIMAC\probes\NNN` and returns that path.
pub fn save(report: &Report, dump: &Dump) -> Result<String> {
    let mut root = disk::root()?;
    disk::make_dir(&mut root, "UNIMAC")?;
    disk::make_dir(&mut root, "UNIMAC\\probes")?;
    let path = (1..1000).map(|n| format!("UNIMAC\\probes\\{n:03}"))
        .find(|p| !disk::exists(&mut root, p)).ok_or(uefi::Status::VOLUME_FULL)?;
    let mut dir = disk::make_dir(&mut root, &path)?;
    for (name, bytes) in dump {
        disk::write(&mut dir, name, bytes)?;
    }
    // Written last: a directory with report.json is complete.
    disk::write(&mut dir, "report.json", report.to_json().as_bytes())?;
    Ok(path)
}
