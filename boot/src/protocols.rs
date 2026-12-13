//! Protocols that Mac firmware has, PC firmware lacks, and boot.efi asks for.
//! Layouts and GUIDs: Include/Apple and Include/Intel in OpenCorePkg (headers studied, not copied).
//! Which ones are needed: docs/apple-efi-requirements.md.
use crate::info;
use alloc::{boxed::Box, vec::Vec};
use core::{ffi::{c_char, c_void}, ptr, sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed}};
use unimac_core::smbios::{Mac, present};
use uefi::{Guid, Result, Status, boot, guid, table::cfg::ConfigTableEntry, proto::console::gop::GraphicsOutput};

fn install<T>(guid: Guid, protocol: T) -> Result {
    if boot::locate_handle_buffer(boot::SearchType::ByProtocol(&guid)).is_ok() {
        return Ok(()); // the firmware has its own
    }
    // SAFETY: the structure is leaked and has the layout that belongs to this GUID.
    unsafe { boot::install_protocol_interface(None, &guid, ptr::from_ref(Box::leak(Box::new(protocol))).cast()) }.map(|_| ())
}

// --- EFI_CONSOLE_CONTROL_PROTOCOL: text or graphics screen ---

#[repr(C)]
struct ConsoleControl {
    get: extern "efiapi" fn(*const c_void, *mut u32, *mut u8, *mut u8) -> Status,
    set: extern "efiapi" fn(*const c_void, u32) -> Status,
    lock: extern "efiapi" fn(*const c_void, *const u16) -> Status,
}
static SCREEN_MODE: AtomicU32 = AtomicU32::new(0);
extern "efiapi" fn console_get(_: *const c_void, mode: *mut u32, has_graphics: *mut u8, locked: *mut u8) -> Status {
    // SAFETY: the pointers are null or valid by the protocol's definition.
    unsafe {
        if let Some(m) = mode.as_mut() { *m = SCREEN_MODE.load(Relaxed); }
        if let Some(g) = has_graphics.as_mut() { *g = 1; }
        if let Some(l) = locked.as_mut() { *l = 0; }
    }
    Status::SUCCESS
}
extern "efiapi" fn console_set(_: *const c_void, mode: u32) -> Status {
    SCREEN_MODE.store(mode, Relaxed);
    Status::SUCCESS
}
extern "efiapi" fn console_lock(_: *const c_void, _: *const u16) -> Status { Status::DEVICE_ERROR }

// --- EFI_OS_INFO_PROTOCOL ---

#[repr(C)]
struct OsInfo {
    revision: usize,
    name: extern "efiapi" fn(*const c_char),
    vendor: extern "efiapi" fn(*const c_char),
    set_vtd: extern "efiapi" fn(*const usize),
    get_vtd: extern "efiapi" fn(*mut usize),
    force_vtd: extern "efiapi" fn(*const usize),
}
static VTD: AtomicUsize = AtomicUsize::new(0);
extern "efiapi" fn os_text(_: *const c_char) {}
extern "efiapi" fn os_set_vtd(v: *const usize) { if let Some(v) = unsafe { v.as_ref() } { VTD.store(*v, Relaxed) } }
extern "efiapi" fn os_get_vtd(v: *mut usize) { if let Some(v) = unsafe { v.as_mut() } { *v = VTD.load(Relaxed) } }

// --- EFI_DEVICE_PATH_PROPERTY_DATABASE_PROTOCOL: empty until rules inject properties ---

#[repr(C)]
struct Properties {
    revision: u64,
    get: extern "efiapi" fn(*const c_void, *const c_void, *const u16, *mut c_void, *mut usize) -> Status,
    set: extern "efiapi" fn(*const c_void, *const c_void, *const u16, *const c_void, usize) -> Status,
    remove: extern "efiapi" fn(*const c_void, *const c_void, *const u16) -> Status,
    buffer: extern "efiapi" fn(*const c_void, *mut c_void, *mut usize) -> Status,
}
extern "efiapi" fn property_get(_: *const c_void, _: *const c_void, _: *const u16, _: *mut c_void, _: *mut usize) -> Status { Status::NOT_FOUND }
extern "efiapi" fn property_set(_: *const c_void, _: *const c_void, _: *const u16, _: *const c_void, _: usize) -> Status { Status::SUCCESS }
extern "efiapi" fn property_remove(_: *const c_void, _: *const c_void, _: *const u16) -> Status { Status::NOT_FOUND }
extern "efiapi" fn property_buffer(_: *const c_void, _: *mut c_void, size: *mut usize) -> Status {
    // SAFETY: a required output of the protocol.
    unsafe { *size = 0 };
    Status::SUCCESS
}

// --- EFI_DATA_HUB_PROTOCOL: facts about the computer ---

#[repr(C)]
struct DataHub {
    log: extern "efiapi" fn(*const DataHub, *const Guid, *const Guid, u64, *const c_void, u32) -> Status,
    next: extern "efiapi" fn(*const DataHub, *mut u64, *const c_void, *mut *const u8) -> Status,
    register: extern "efiapi" fn(*const DataHub, *const c_void, usize, u64, *const Guid) -> Status,
    unregister: extern "efiapi" fn(*const DataHub, *const c_void) -> Status,
    /// Complete records, EFI_DATA_RECORD_HEADER included.
    records: Vec<Vec<u8>>,
}
const CLASS_DATA: u64 = 4;
const HEADER: usize = 72;

impl DataHub {
    fn add(&mut self, kind: Guid, key: &str, value: &[u8]) {
        const PRODUCER: Guid = guid!("64517cc8-6561-4051-b03c-5964b60f4c7a");
        let key: Vec<u8> = key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        // EFI_DATA_RECORD_HEADER, then an empty 16-byte subclass header, key size, value size, key, value.
        let size = HEADER + 24 + key.len() + value.len();
        let mut r = Vec::with_capacity(size);
        r.extend([0x00, 0x01, HEADER as u8, 0]);
        r.extend((size as u32).to_le_bytes());
        r.extend(kind.to_bytes());
        r.extend(PRODUCER.to_bytes());
        r.extend(CLASS_DATA.to_le_bytes());
        r.extend([0; 16]); // time
        r.extend((self.records.len() as u64 + 1).to_le_bytes());
        r.extend([0; 16]);
        r.extend((key.len() as u32).to_le_bytes());
        r.extend((value.len() as u32).to_le_bytes());
        r.extend(key);
        r.extend(value);
        self.records.push(r);
    }
}
extern "efiapi" fn hub_log(_: *const DataHub, _: *const Guid, _: *const Guid, _: u64, _: *const c_void, _: u32) -> Status { Status::SUCCESS }
extern "efiapi" fn hub_next(this: *const DataHub, count: *mut u64, _: *const c_void, out: *mut *const u8) -> Status {
    // SAFETY: `this` is the leaked structure; the outputs are required by the protocol.
    let (hub, count, out) = unsafe { (&*this, &mut *count, &mut *out) };
    // Counts start at 1; 0 asks for the first record and is returned after the last.
    let i = count.saturating_sub(1) as usize;
    let Some(r) = hub.records.get(i) else { return Status::NOT_FOUND };
    *out = r.as_ptr();
    *count = if i + 1 < hub.records.len() { i as u64 + 2 } else { 0 };
    Status::SUCCESS
}
extern "efiapi" fn hub_register(_: *const DataHub, _: *const c_void, _: usize, _: u64, _: *const Guid) -> Status { Status::SUCCESS }
extern "efiapi" fn hub_unregister(_: *const DataHub, _: *const c_void) -> Status { Status::NOT_FOUND }

fn data_hub(id: &Mac) -> DataHub {
    const MISC: Guid = guid!("772484b2-7482-4b91-9f9a-ad43f81c5881");
    const PROCESSOR: Guid = guid!("26fdeb7e-b8af-4ccf-aa97-02633ce48ca7");
    let mut h = DataHub { log: hub_log, next: hub_next, register: hub_register, unregister: hub_unregister, records: Vec::new() };
    let model: Vec<u8> = id.model.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    h.add(MISC, "name", b"platform\0");
    h.add(MISC, "Model", &model);
    h.add(MISC, "board-id", &[id.board.as_bytes(), b"\0"].concat());
    h.add(MISC, "board-rev", &[1]);
    h.add(MISC, "StartupPowerEvents", &0u64.to_le_bytes());
    h.add(MISC, "DevicePathsSupported", &1u32.to_le_bytes());
    h.add(PROCESSOR, "InitialTSC", &0u64.to_le_bytes());
    // 100 MHz on every supported processor (Intel SDM vol. 4, MSR_PLATFORM_INFO since Sandy Bridge).
    h.add(PROCESSOR, "FSBFrequency", &100_000_000u64.to_le_bytes());
    h
}

// --- APPLE_SECURE_BOOT_PROTOCOL: reports that Apple's own secure boot is off ---

#[repr(C)]
struct SecureBoot {
    revision: usize,
    set_available: extern "efiapi" fn(*const c_void, u8),
    unsupported: [extern "efiapi" fn() -> Status; 2],
    policy: extern "efiapi" fn(*const c_void, *mut u8) -> Status,
    /// Failure reasons of the boot loader and the kernel: get, set, get, set.
    reasons: [extern "efiapi" fn(*const c_void, *mut u8) -> Status; 4],
    windows: [extern "efiapi" fn() -> Status; 2],
    windows_policy: extern "efiapi" fn(*const c_void, *mut u8) -> Status,
    windows_reasons: [extern "efiapi" fn(*const c_void, *mut u8) -> Status; 2],
}
extern "efiapi" fn sb_available(_: *const c_void, _: u8) {}
extern "efiapi" fn sb_unsupported() -> Status { Status::UNSUPPORTED }
extern "efiapi" fn sb_zero(_: *const c_void, out: *mut u8) -> Status {
    if let Some(o) = unsafe { out.as_mut() } { *o = 0; }
    Status::SUCCESS
}
/// The setters take the value in the pointer's place, so it must not be followed.
extern "efiapi" fn sb_set(_: *const c_void, _: *mut u8) -> Status { Status::SUCCESS }

// --- EFI_USER_INTERFACE_THEME_PROTOCOL and APPLE_FRAMEBUFFER_INFO_PROTOCOL ---

#[repr(C)]
struct Theme { revision: usize, color: extern "efiapi" fn(*mut u32) -> Status }
extern "efiapi" fn theme_color(out: *mut u32) -> Status {
    unsafe { *out = 0 };
    Status::SUCCESS
}

#[repr(C)]
struct FramebufferInfo { get: extern "efiapi" fn(*const c_void, *mut u64, *mut u32, *mut u32, *mut u32, *mut u32, *mut u32) -> Status }
extern "efiapi" fn framebuffer_get(_: *const c_void, base: *mut u64, size: *mut u32, row: *mut u32, width: *mut u32, height: *mut u32, depth: *mut u32) -> Status {
    let Ok(mut gop) = boot::get_handle_for_protocol::<GraphicsOutput>().and_then(crate::apfs::open::<GraphicsOutput>) else { return Status::UNSUPPORTED };
    let (mode, mut fb) = (gop.current_mode_info(), gop.frame_buffer());
    let (w, h) = mode.resolution();
    // SAFETY: all six are required outputs of the protocol.
    unsafe {
        (*base, *size, *row) = (fb.as_mut_ptr() as u64, fb.size() as u32, mode.stride() as u32 * 4);
        (*width, *height, *depth) = (w as u32, h as u32, 32);
    }
    Status::SUCCESS
}

/// Replaces the firmware's SMBIOS tables with the same ones under the Mac's identity.
fn smbios(id: &Mac) -> Result {
    const ENTRY: usize = 0x20;
    let (table, count) = present(&crate::probe::smbios_table().ok_or(Status::NOT_FOUND)?, id);
    // Version 2 entry point: DSP0134 3.7, 5.2.1. Its addresses are 32 bits wide.
    let pages = (ENTRY + table.len()).div_ceil(boot::PAGE_SIZE);
    let p = boot::allocate_pages(boot::AllocateType::MaxAddress(u32::MAX.into()), boot::MemoryType::RESERVED, pages)?;
    let mut e = [0u8; ENTRY];
    e[..4].copy_from_slice(b"_SM_");
    e[5..8].copy_from_slice(&[0x1f, 3, 2]);
    let largest = table.len().min(u16::MAX.into()) as u16;
    e[8..10].copy_from_slice(&largest.to_le_bytes());
    e[0x10..0x15].copy_from_slice(b"_DMI_");
    e[0x16..0x18].copy_from_slice(&u16::try_from(table.len()).map_err(|_| Status::BAD_BUFFER_SIZE)?.to_le_bytes());
    e[0x18..0x1c].copy_from_slice(&(p.as_ptr() as u32 + ENTRY as u32).to_le_bytes());
    e[0x1c..0x1e].copy_from_slice(&count.to_le_bytes());
    e[0x1e] = 0x32;
    let sum = |b: &[u8]| b.iter().fold(0u8, |a, b| a.wrapping_sub(*b));
    e[0x15] = sum(&e[0x10..0x1f]);
    e[4] = sum(&e[..0x1f]);
    // SAFETY: the pages hold the entry point and the table, and stay reserved after boot services end.
    unsafe {
        ptr::copy_nonoverlapping(e.as_ptr(), p.as_ptr(), ENTRY);
        ptr::copy_nonoverlapping(table.as_ptr(), p.as_ptr().add(ENTRY), table.len());
        boot::install_configuration_table(&ConfigTableEntry::SMBIOS_GUID, p.as_ptr().cast())?;
        // The version 3 entry still points at the old table. An error means there was none.
        let _ = boot::install_configuration_table(&ConfigTableEntry::SMBIOS3_GUID, ptr::null());
    }
    Ok(())
}

/// Installs everything the firmware does not have.
pub fn install_all(id: &Mac) -> Result {
    info!("start", "presenting {}", id.model);
    smbios(id)?;
    install(guid!("f42f7782-012e-4c12-9956-49f94304f721"), ConsoleControl { get: console_get, set: console_set, lock: console_lock })?;
    install(guid!("c5c5da95-7d5c-45e6-b2f1-3fd52bb10077"), OsInfo { revision: 4, name: os_text, vendor: os_text, set_vtd: os_set_vtd, get_vtd: os_get_vtd, force_vtd: os_set_vtd })?;
    install(guid!("91bd12fe-f6c3-44fb-a5b7-5122ab303ae0"), Properties { revision: 0x10000, get: property_get, set: property_set, remove: property_remove, buffer: property_buffer })?;
    install(guid!("ae80d021-618e-11d4-bcd7-0080c73c8881"), data_hub(id))?;
    install(guid!("24b73556-2197-4702-82a8-3e1337dafbf2"), SecureBoot {
        revision: 4, set_available: sb_available, unsupported: [sb_unsupported; 2], policy: sb_zero, reasons: [sb_zero, sb_set, sb_zero, sb_set],
        windows: [sb_unsupported; 2], windows_policy: sb_zero, windows_reasons: [sb_zero, sb_set],
    })?;
    install(guid!("d5b0ac65-9a2d-4d2a-bbd6-e871a95e0435"), Theme { revision: 1, color: theme_color })?;
    install(guid!("e316e100-0751-4c49-9056-486c7e472903"), FramebufferInfo { get: framebuffer_get })
}
