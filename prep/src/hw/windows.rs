use super::{Disk, add_device};
use crate::error::{Result, fail};
use std::{ffi::c_void, fs::{File, OpenOptions}, io::{self, Read, Seek, SeekFrom, Write}, mem, os::windows::{fs::OpenOptionsExt, io::AsRawHandle}, ptr};
use unimac_core::{acpi, cpuid, report::*, smbios};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    Foundation::{ERROR_MORE_DATA, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*, Registry::*, SystemInformation::*},
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
/// Strings of a REG_SZ or REG_MULTI_SZ buffer.
fn strings(buf: &[u16]) -> Vec<String> {
    buf.split(|c| *c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

pub fn collect() -> Result<Report> {
    let mut r = Report { format: FORMAT, source: "unimac-prep".into(), ..Default::default() };
    r.cpuid = cpuid::collect(|l, s| {
        let c = core::arch::x86_64::__cpuid_count(l, s);
        [c.eax, c.ebx, c.ecx, c.edx]
    });
    // RawSMBIOSData: 8-byte header, then the structure table (GetSystemFirmwareTable documentation).
    match firmware_table(RSMB, 0).get(8..) {
        Some(t) => (r.board, r.memory_mib) = smbios::parse(t),
        None => r.problems.push("no SMBIOS table".into()),
    }
    if r.memory_mib == 0 {
        let mut kib = 0;
        // SAFETY: the pointer is valid for the call.
        if unsafe { GetPhysicallyInstalledSystemMemory(&mut kib) } != 0 {
            r.memory_mib = kib / 1024;
        }
    }
    let mut kind = 0;
    // SAFETY: the pointer is valid for the call.
    let uefi = unsafe { GetFirmwareType(&mut kind) } != 0 && kind == FirmwareTypeUefi;
    r.firmware = Firmware {
        uefi, vendor: r.board.board_vendor.clone(), revision: r.board.bios_version.clone(),
        secure_boot: if uefi { secure_boot() } else { Some(false) },
    };
    devices(&mut r)?;
    for id in firmware_table_ids() {
        // Windows returns only the first table of each name, so SSDTs are incomplete here;
        // the loader's probe has them all.
        if let Some(t) = acpi::describe(&firmware_table(ACPI, id)) && !r.acpi.contains(&t) {
            r.acpi.push(t);
        }
    }
    Ok(r)
}

fn firmware_table(provider: u32, id: u32) -> Vec<u8> {
    // SAFETY: a null buffer of size 0 asks for the size; the second call gets exactly that size.
    unsafe {
        let mut buf = vec![0u8; GetSystemFirmwareTable(provider, id, ptr::null_mut(), 0) as usize];
        let n = GetSystemFirmwareTable(provider, id, buf.as_mut_ptr(), buf.len() as u32) as usize;
        buf.truncate(n);
        buf
    }
}
fn firmware_table_ids() -> Vec<u32> {
    // SAFETY: as in `firmware_table`.
    unsafe {
        let mut buf = vec![0u8; EnumSystemFirmwareTables(ACPI, ptr::null_mut(), 0) as usize];
        let n = EnumSystemFirmwareTables(ACPI, buf.as_mut_ptr(), buf.len() as u32) as usize;
        buf.truncate(n);
        buf.chunks_exact(4).map(|c| u32::from_ne_bytes(c.try_into().unwrap())).collect()
    }
}

fn secure_boot() -> Option<bool> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the buffer is a DWORD and the flag allows only REG_DWORD.
    let e = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, wide(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State").as_ptr(),
            wide("UEFISecureBootEnabled").as_ptr(), RRF_RT_REG_DWORD, ptr::null_mut(), (&raw mut value).cast(), &mut size)
    };
    (e == 0).then_some(value != 0)
}

fn devices(r: &mut Report) -> Result<()> {
    // SAFETY: the set is destroyed below, and every buffer outlives its call.
    unsafe {
        let set = SetupDiGetClassDevsW(ptr::null(), ptr::null(), ptr::null_mut(), DIGCF_PRESENT | DIGCF_ALLCLASSES);
        if set == INVALID_HANDLE_VALUE as HDEVINFO {
            return Err(io::Error::last_os_error().into());
        }
        let mut info = SP_DEVINFO_DATA { cbSize: mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        let mut n = 0;
        while SetupDiEnumDeviceInfo(set, n, &mut info) != 0 {
            n += 1;
            let property = |id: u32| {
                let mut buf = [0u16; 2048];
                let ok = SetupDiGetDeviceRegistryPropertyW(set, &info, id, ptr::null_mut(), buf.as_mut_ptr().cast(),
                    mem::size_of_val(&buf) as u32, ptr::null_mut());
                (ok != 0).then_some(buf)
            };
            let text = |id| property(id).map(|b| strings(&b)).unwrap_or_default();
            let number = |id| property(id).map(|b| b[0] as u32 | (b[1] as u32) << 16);
            let mut ids = text(SPDRP_HARDWAREID);
            ids.extend(text(SPDRP_COMPATIBLEIDS));
            let name = text(SPDRP_FRIENDLYNAME).into_iter().chain(text(SPDRP_DEVICEDESC)).next().unwrap_or_default();
            // For PCI, SPDRP_ADDRESS is device << 16 | function; the bus number has the segment above bit 8.
            let address = match (number(SPDRP_BUSNUMBER), number(SPDRP_ADDRESS)) {
                (Some(b), Some(a)) => format!("{:04x}:{:02x}:{:02x}.{}", b >> 8, b & 0xff, a >> 16, a & 0xffff),
                _ => String::new(),
            };
            add_device(r, &ids, &name, &address);
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    Ok(())
}

fn handle(f: &File) -> HANDLE {
    f.as_raw_handle() as HANDLE
}

/// DeviceIoControl with plain input and a byte buffer for output; returns the bytes written.
fn control(f: &File, code: u32, input: &[u8], out: &mut [u64]) -> io::Result<usize> {
    let mut n = 0;
    // SAFETY: both buffers are valid for their stated sizes; u64 gives the alignment Windows needs.
    let ok = unsafe {
        DeviceIoControl(handle(f), code, input.as_ptr().cast::<c_void>(), input.len() as u32,
            out.as_mut_ptr().cast(), mem::size_of_val(out) as u32, &mut n, ptr::null_mut())
    };
    if ok == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_MORE_DATA as i32) {
            return Err(e);
        }
    }
    Ok(n as usize)
}
fn bytes(buf: &[u64]) -> Vec<u8> {
    buf.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

/// Opens a volume or drive. Access 0 is enough for queries and needs no rights on the contents.
fn device(path: &str, write: bool) -> io::Result<File> {
    let access = if write { 0xC000_0000 } else { 0 }; // GENERIC_READ | GENERIC_WRITE
    OpenOptions::new().access_mode(access).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(path)
}

/// Numbers of the physical drives a volume lives on.
fn drives_of(volume: &File) -> Vec<u32> {
    let mut out = [0u64; 128];
    if control(volume, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut out).is_err() {
        return Vec::new();
    }
    // VOLUME_DISK_EXTENTS: count, padding, then 24-byte DISK_EXTENT entries that start with the number.
    let b = bytes(&out);
    let u32_at = |o: usize| u32::from_ne_bytes(b[o..o + 4].try_into().unwrap());
    (0..(u32_at(0) as usize).min(42)).map(|i| u32_at(8 + i * 24)).collect()
}

/// All volumes, with or without a drive letter, as `\\?\Volume{…}`.
fn volumes() -> Vec<String> {
    let mut out = Vec::new();
    let mut name = [0u16; 128];
    // SAFETY: the buffer is valid and its length is passed; the search is closed below.
    unsafe {
        let search = FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32);
        if search == INVALID_HANDLE_VALUE {
            return out;
        }
        loop {
            out.extend(strings(&name).first().map(|s| s.trim_end_matches('\\').to_owned()));
            if FindNextVolumeW(search, name.as_mut_ptr(), name.len() as u32) == 0 {
                break;
            }
        }
        FindVolumeClose(search);
    }
    out
}

pub fn disks() -> Result<Vec<Disk>> {
    let mut windows = [0u16; 260];
    // SAFETY: the buffer is valid and its length is passed.
    unsafe { GetSystemWindowsDirectoryW(windows.as_mut_ptr(), windows.len() as u32) };
    let windows = strings(&windows).first().and_then(|s| s.get(..2).map(str::to_owned)).unwrap_or_default();
    let system = device(&format!(r"\\.\{windows}"), false).map(|v| drives_of(&v)).unwrap_or_default();
    if system.is_empty() {
        return fail("cannot tell which disk Windows is on, so no drive can be offered safely");
    }
    // SAFETY: no arguments.
    let letters = unsafe { GetLogicalDrives() };
    let letters: Vec<(String, Vec<u32>)> = (0..26u8).filter(|i| letters >> i & 1 == 1)
        .map(|i| format!("{}:", (b'A' + i) as char))
        .map(|l| { let d = device(&format!(r"\\.\{l}"), false).map(|v| drives_of(&v)).unwrap_or_default(); (l, d) })
        .collect();

    let mut out = Vec::new();
    for n in 0..64 {
        let path = format!(r"\\.\PhysicalDrive{n}");
        let Ok(f) = device(&path, false) else { continue };
        // STORAGE_PROPERTY_QUERY { StorageDeviceProperty = 0, PropertyStandardQuery = 0 } is all zeros.
        let mut buf = [0u64; 128];
        let Ok(len) = control(&f, IOCTL_STORAGE_QUERY_PROPERTY, &[0; 12], &mut buf) else { continue };
        if len < mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, RawPropertiesLength) {
            continue;
        }
        let b = bytes(&buf);
        let u32_at = |o: usize| u32::from_ne_bytes(b[o..o + 4].try_into().unwrap());
        let text = |field: usize| match u32_at(field) as usize {
            0 => String::new(),
            o => b.iter().skip(o).take_while(|c| **c != 0).map(|c| *c as char).collect::<String>().trim().to_owned(),
        };
        // Size needs read access, which only an administrator has.
        let mut size = [0u64; 1];
        if let Ok(r) = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(&path) {
            let _ = control(&r, IOCTL_DISK_GET_LENGTH_INFO, &[], &mut size);
        }
        out.push(Disk {
            path, size: size[0],
            name: format!("{} {}", text(mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, VendorIdOffset)),
                text(mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, ProductIdOffset))).trim().into(),
            mounts: letters.iter().filter(|(_, d)| d.contains(&n)).map(|(l, _)| l.clone()).collect(),
            usb: u32_at(mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType)) as i32 == BusTypeUsb as i32,
            removable: b[mem::offset_of!(STORAGE_DEVICE_DESCRIPTOR, RemovableMedia)] != 0,
            system: system.contains(&n),
        });
    }
    Ok(out)
}

/// A drive whose volumes stay locked while it is being written.
#[derive(Debug)]
pub struct Drive { drive: File, _volumes: Vec<File> }

pub fn open(disk: &Disk) -> Result<Drive> {
    let number: u32 = disk.path.trim_start_matches(r"\\.\PhysicalDrive").parse().map_err(|_| crate::error::Error::Message("bad drive path".into()))?;
    let mut locked = Vec::new();
    for name in volumes() {
        if !device(&name, false).map(|v| drives_of(&v)).unwrap_or_default().contains(&number) {
            continue;
        }
        let v = device(&name, true)?;
        // Fails while any file on the volume is open; that protects the user's unsaved work.
        if control(&v, FSCTL_LOCK_VOLUME, &[], &mut []).is_err() {
            return fail("another program is using the drive; close it and try again");
        }
        control(&v, FSCTL_DISMOUNT_VOLUME, &[], &mut [])?;
        locked.push(v);
    }
    Ok(Drive { drive: device(&disk.path, true)?, _volumes: locked })
}

impl Read for Drive {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { self.drive.read(b) }
}
impl Write for Drive {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> { self.drive.write(b) }
    fn flush(&mut self) -> io::Result<()> { self.drive.sync_all() }
}
impl Seek for Drive {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> { self.drive.seek(p) }
}
impl Drop for Drive {
    fn drop(&mut self) {
        // Makes Windows read the new partition table.
        let _ = control(&self.drive, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
    }
}
