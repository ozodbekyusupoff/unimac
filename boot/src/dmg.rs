//! Presents BaseSystem.dmg as a disk. The file stays compressed in memory; sectors are unpacked when read.
//! boot.efi and the kernel find the file in memory through the device path, in the format of AppleRamDisk.h
//! and OcAppleDiskImageLib in OpenCorePkg (studied, not copied).
use crate::{apfs, info};
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::{ffi::c_void, ptr, slice};
use uefi_raw::Boolean;
use uefi::{Guid, Handle, Identify, Result, Status, boot, guid, mem::memory_map::{MemoryMap, MemoryType}};
use uefi::proto::{device_path::DevicePath, media::{file::{File, FileAttribute, FileMode, RegularFile}, fs::SimpleFileSystem}};
use uefi_raw::protocol::block::{BlockIoMedia, BlockIoProtocol};
use unimac_core::udif::{self, Chunk, Kind};

const PAGE: usize = 4096;
const FOUR_GB: u64 = 1 << 32;
const RAM_DISK: Guid = guid!("957932cc-7e8e-433b-8f41-d391ea3c10f8");
/// gAppleDiskImageProtocolGuid in OpenCorePkg.dec.
const DISK_IMAGE: Guid = guid!("004b07e8-0b9c-427e-b0d4-a466e6e57a62");
const EXTENT_MAGIC: u64 = u64::from_le_bytes(*b"RAMDXTNT");
const MAX_EXTENTS: usize = 254;
/// Firmware FAT drivers fail on large reads and on buffers above 4 GB, so files are read through this.
const READ: usize = 4 << 20;

/// APPLE_RAM_DISK_EXTENT_TABLE: exactly one page.
#[repr(C)]
struct Extents { magic: u64, version: u32, count: u32, list: [(u64, u64); MAX_EXTENTS], reserved: u64, magic2: u64 }
const _: () = assert!(size_of::<Extents>() == PAGE);

/// Memory that survives into the kernel and is described by its first page.
struct RamFile(&'static mut Extents);

impl RamFile {
    fn allocate(size: usize) -> Result<Self> {
        let mut left = size.next_multiple_of(PAGE) / PAGE;
        let table = boot::allocate_pages(boot::AllocateType::AnyPages, MemoryType::ACPI_NON_VOLATILE, 1)?.cast::<Extents>();
        // SAFETY: a fresh page of exactly this size; all zeros is a valid value.
        let table = unsafe { table.write_bytes(0, 1); &mut *table.as_ptr() };
        (table.magic, table.version, table.magic2) = (EXTENT_MAGIC, 0x10000, EXTENT_MAGIC);
        let map = boot::memory_map(MemoryType::LOADER_DATA)?;
        let mut free: Vec<_> = map.entries().filter(|e| e.ty == MemoryType::CONVENTIONAL).map(|e| (e.phys_start, e.page_count as usize)).collect();
        // Above 4 GB first: the kernel is placed in low memory. Then the largest pieces.
        free.sort_by_key(|(start, pages)| (*start < FOUR_GB, usize::MAX - pages));
        for (start, pages) in free {
            // Creating the map above changed it slightly, so a refused piece is not fatal.
            let n = pages.min(left);
            if n == 0 || table.count as usize == MAX_EXTENTS {
                break;
            }
            if boot::allocate_pages(boot::AllocateType::Address(start), MemoryType::ACPI_NON_VOLATILE, n).is_ok() {
                table.list[table.count as usize] = (start, (n * PAGE) as u64);
                table.count += 1;
                left -= n;
            }
        }
        // shortcut: memory is not returned on failure, the caller gives up and restarts the computer anyway.
        if left > 0 { Err(Status::OUT_OF_RESOURCES.into()) } else { Ok(Self(table)) }
    }

    /// Calls `f` for each continuous piece of `offset..offset + len`.
    fn pieces(&self, offset: u64, len: usize, mut f: impl FnMut(*mut u8, usize) -> Result) -> Result {
        let (mut skip, mut left) = (offset, len);
        for &(start, size) in &self.0.list[..self.0.count as usize] {
            if skip >= size {
                skip -= size;
                continue;
            }
            let n = left.min((size - skip) as usize);
            f((start + skip) as *mut u8, n)?;
            (skip, left) = (0, left - n);
            if left == 0 {
                return Ok(());
            }
        }
        Err(Status::END_OF_FILE.into())
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result {
        let mut done = 0;
        self.pieces(offset, out.len(), |p, n| {
            // SAFETY: `pieces` yields only memory allocated above, which never overlaps `out`.
            unsafe { ptr::copy_nonoverlapping(p, out[done..done + n].as_mut_ptr(), n) };
            done += n;
            Ok(())
        })
    }

    fn load(file: &mut RegularFile, size: usize) -> Result<Self> {
        let ram = Self::allocate(size)?;
        let mut part = vec![0; READ];
        let mut at = 0;
        while at < size {
            let n = file.read(&mut part).map_err(|e| uefi::Error::from(e.status()))?.min(size - at);
            if n == 0 {
                return Err(Status::END_OF_FILE.into());
            }
            let mut done = 0;
            ram.pieces(at as u64, n, |p, len| {
                // SAFETY: as in `read`, in the other direction.
                unsafe { ptr::copy_nonoverlapping(part[done..done + len].as_ptr(), p, len) };
                done += len;
                Ok(())
            })?;
            at += n;
            if at / (128 << 20) != (at - n) / (128 << 20) {
                uefi::println!("  {} of {} MB", at >> 20, size >> 20);
            }
        }
        Ok(ram)
    }
}

#[repr(C)]
struct Image {
    /// First, so the protocol pointer is also a pointer to this structure.
    io: BlockIoProtocol,
    media: BlockIoMedia,
    ram: RamFile,
    chunks: Vec<Chunk>,
    /// The last unpacked chunk: readers mostly go forward in small steps.
    cached: Option<usize>,
    cache: Vec<u8>,
}

impl Image {
    fn read(&mut self, mut sector: u64, mut out: &mut [u8]) -> Result {
        while !out.is_empty() {
            let i = self.chunks.partition_point(|c| c.first + c.sectors <= sector);
            let c = *self.chunks.get(i).ok_or(Status::INVALID_PARAMETER)?;
            let inside = (sector - c.first) * udif::SECTOR;
            let n = (c.sectors * udif::SECTOR - inside).min(out.len() as u64) as usize;
            let (now, rest) = out.split_at_mut(n);
            match c.kind {
                Kind::Zero => now.fill(0),
                Kind::Raw => self.ram.read(c.offset + inside, now)?,
                Kind::Zlib => {
                    if self.cached != Some(i) {
                        let mut packed = vec![0; c.len as usize];
                        self.ram.read(c.offset, &mut packed)?;
                        self.cached = None;
                        self.cache.resize((c.sectors * udif::SECTOR) as usize, 0);
                        let size = miniz_oxide::inflate::decompress_slice_iter_to_slice(&mut self.cache, [&packed[..]].into_iter(), true, false);
                        if size != Ok(self.cache.len()) {
                            return Err(Status::VOLUME_CORRUPTED.into());
                        }
                        self.cached = Some(i);
                    }
                    now.copy_from_slice(&self.cache[inside as usize..][..n]);
                }
            }
            sector += n as u64 / udif::SECTOR;
            out = rest;
        }
        Ok(())
    }
}

unsafe extern "efiapi" fn read_blocks(this: *const BlockIoProtocol, _: u32, lba: u64, size: usize, out: *mut c_void) -> Status {
    if this.is_null() || out.is_null() || !size.is_multiple_of(udif::SECTOR as usize) {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: `this` is the first field of a leaked Image, and boot services run on one thread. Apple's driver
    // reads at one task priority level, so two calls never overlap.
    let (image, out) = unsafe { (&mut *this.cast_mut().cast::<Image>(), slice::from_raw_parts_mut(out.cast::<u8>(), size)) };
    image.read(lba, out).map_or_else(|e| e.status(), |()| Status::SUCCESS)
}
unsafe extern "efiapi" fn reset(_: *mut BlockIoProtocol, _: Boolean) -> Status { Status::SUCCESS }
unsafe extern "efiapi" fn write_blocks(_: *mut BlockIoProtocol, _: u32, _: u64, _: usize, _: *const c_void) -> Status { Status::WRITE_PROTECTED }
unsafe extern "efiapi" fn flush(_: *mut BlockIoProtocol) -> Status { Status::SUCCESS }

/// Vendor(RAM disk, counter) / MemMap(extent table) / File(DMG_<size>.dmg) / Vendor(disk image, size) / End.
fn device_path(table: u64, size: u64) -> Vec<u8> {
    let mut p = Vec::new();
    let mut node = |kind: u8, sub: u8, parts: &[&[u8]]| {
        let len = 4 + parts.iter().map(|b| b.len()).sum::<usize>();
        p.extend([kind, sub, len as u8, (len >> 8) as u8]);
        parts.iter().for_each(|b| p.extend_from_slice(b));
    };
    // Types and subtypes: UEFI 2.10, chapter 10.3.
    node(1, 4, &[&RAM_DISK.to_bytes(), &0u32.to_le_bytes()]);
    node(1, 3, &[&MemoryType::ACPI_NON_VOLATILE.0.to_le_bytes(), &table.to_le_bytes(), &(table + PAGE as u64).to_le_bytes()]);
    let name: Vec<u8> = alloc::format!("DMG_{size:016X}.dmg\0").encode_utf16().flat_map(u16::to_le_bytes).collect();
    node(4, 4, &[&name]);
    node(3, 10, &[&DISK_IMAGE.to_bytes(), &size.to_le_bytes()]);
    node(0x7f, 0xff, &[]);
    p
}

/// The image is on a partition of its own, next to the loader's.
fn find() -> Option<RegularFile> {
    let path = uefi::cstr16!("com.apple.recovery.boot\\BaseSystem.dmg");
    boot::find_handles::<SimpleFileSystem>().ok()?.into_iter().find_map(|h| {
        let mut root = apfs::open::<SimpleFileSystem>(h).ok()?.open_volume().ok()?;
        root.open(path, FileMode::Read, FileAttribute::empty()).ok()?.into_regular_file()
    })
}

/// Loads the image into memory and publishes it as a disk. `Ok(None)` when no drive has one.
pub fn open() -> Result<Option<Handle>> {
    let Some(mut file) = find() else { return Ok(None) };
    let size = file.get_boxed_info::<uefi::proto::media::file::FileInfo>()?.file_size();
    info!("dmg", "loading BaseSystem.dmg, {} MB", size >> 20);
    let ram = RamFile::load(&mut file, size as usize)?;

    let bad = Status::VOLUME_CORRUPTED;
    let mut end = vec![0; udif::TRAILER];
    ram.read(size.checked_sub(udif::TRAILER as u64).ok_or(bad)?, &mut end)?;
    let t = udif::trailer(&end, size).ok_or(bad)?;
    let mut xml = vec![0; t.xml_len];
    ram.read(t.xml, &mut xml)?;
    let chunks = udif::chunks(&String::from_utf8(xml).map_err(|_| bad)?, &t, size).ok_or(bad)?;
    info!("dmg", "{} sectors in {} chunks, {} pieces of memory", t.sectors, chunks.len(), ram.0.count);

    let path = device_path(ptr::from_ref(ram.0) as u64, size).leak();
    let media = BlockIoMedia {
        media_id: 0, removable_media: false.into(), media_present: true.into(), logical_partition: false.into(),
        read_only: true.into(), write_caching: false.into(), block_size: udif::SECTOR as u32, io_align: 0, last_block: t.sectors - 1,
        lowest_aligned_lba: 0, logical_blocks_per_physical_block: 0, optimal_transfer_length_granularity: 0,
    };
    let io = BlockIoProtocol { revision: BlockIoProtocol::REVISION, media: ptr::null_mut(), reset, read_blocks, write_blocks, flush_blocks: flush };
    let image = Box::leak(Box::new(Image { io, media, ram, chunks, cached: None, cache: Vec::new() }));
    image.io.media = &raw mut image.media;
    // SAFETY: both structures are leaked, so they live as long as the firmware may use them.
    let handle = unsafe {
        let h = boot::install_protocol_interface(None, &DevicePath::GUID, path.as_ptr().cast())?;
        boot::install_protocol_interface(Some(h), &BlockIoProtocol::GUID, ptr::from_mut(image).cast())?
    };
    // Lets the firmware find the partitions inside.
    let _ = boot::connect_controller(handle, &[], None, true);
    Ok(Some(handle))
}
