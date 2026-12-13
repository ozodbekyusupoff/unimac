//! Starts Apple's APFS driver from each container, so the firmware can read macOS volumes.
//! Same sequence as OcApfsLib in OpenCorePkg (studied, not copied).
// shortcut: Apple's signature on the driver is not checked, add it before the first public release.
use crate::{error, info};
use alloc::{format, string::String, vec, vec::Vec};
use uefi::{CStr16, Handle, Result, Status, boot, cstr16};
use uefi::boot::{LoadImageSource, OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol};
use uefi::proto::{device_path::DevicePath, media::{block::BlockIO, file::{File, FileAttribute, FileMode}, fs::SimpleFileSystem}};
use unimac_core::apfs;

pub fn read(io: &mut BlockIO, offset: u64, len: usize) -> Result<Vec<u8>> {
    let (id, size) = (io.media().media_id(), io.media().block_size() as u64);
    if !offset.is_multiple_of(size) || io.media().io_align() > 4096 {
        return Err(Status::UNSUPPORTED.into());
    }
    // Firmware may demand an aligned buffer; pages satisfy every alignment checked above.
    let rounded = len.next_multiple_of(size as usize);
    let pages = rounded.div_ceil(4096);
    let p = boot::allocate_pages(boot::AllocateType::AnyPages, boot::MemoryType::LOADER_DATA, pages)?;
    // SAFETY: the pages were just allocated, are zeroed first, and are freed after the copy.
    unsafe {
        p.as_ptr().write_bytes(0, pages * 4096);
        let buf = core::slice::from_raw_parts_mut(p.as_ptr(), rounded);
        let r = io.read_blocks(id, offset / size, buf).map(|()| buf[..len].to_vec());
        boot::free_pages(p, pages)?;
        r
    }
}

pub fn open<P: uefi::proto::ProtocolPointer + ?Sized>(handle: Handle) -> Result<ScopedProtocol<P>> {
    // SAFETY: nothing is unloaded while the protocol is in use, and firmware keeps its own driver attached.
    unsafe { boot::open_protocol(OpenProtocolParams { handle, agent: boot::image_handle(), controller: None }, OpenProtocolAttributes::GetProtocol) }
}

/// `Ok(None)` when this is not an APFS container with a driver.
fn driver(io: &mut BlockIO) -> Result<Option<Vec<u8>>> {
    let Some(size) = apfs::block_size(&read(io, 0, apfs::MIN_BLOCK)?) else { return Ok(None) };
    let Some(record) = apfs::jumpstart(&read(io, 0, size)?) else { return Ok(None) };
    let at = |block: u64| block.checked_mul(size as u64).ok_or(Status::VOLUME_CORRUPTED);
    let Some((len, extents)) = apfs::driver(&read(io, at(record)?, size)?) else { return Err(Status::VOLUME_CORRUPTED.into()) };
    let mut data = vec![];
    for (block, count) in extents {
        let left = len - data.len();
        let part = (count.saturating_mul(size as u64)).min(left as u64) as usize;
        if part > 0 {
            data.extend(read(io, at(block)?, part)?);
        }
    }
    Ok(Some(data))
}

pub fn start_drivers() {
    for handle in boot::find_handles::<BlockIO>().unwrap_or_default() {
        let Ok(mut io) = open::<BlockIO>(handle) else { continue };
        if !io.media().is_media_present() || !io.media().is_logical_partition() {
            continue;
        }
        match driver(&mut io) {
            Ok(None) => {}
            Err(e) if e.status() == Status::UNSUPPORTED => {}
            Err(e) => error!("apfs", "container is unreadable: {}", e.status()),
            Ok(Some(image)) => {
                info!("apfs", "found Apple's driver, {} bytes", image.len());
                drop(io);
                if let Err(e) = start(handle, &image) {
                    error!("apfs", "driver did not start: {}", e.status());
                }
            }
        }
    }
}

fn start(container: Handle, image: &[u8]) -> Result {
    let path = open::<DevicePath>(container).ok();
    let source = LoadImageSource::FromBuffer { buffer: image, file_path: path.as_deref() };
    let driver = boot::load_image(boot::image_handle(), source)?;
    drop(path);
    boot::start_image(driver)?;
    // The driver answers to the container's handle and creates one child per volume.
    boot::connect_controller(container, &[], None, true)
}

const PATHS: [&CStr16; 2] = [cstr16!("\\System\\Library\\CoreServices\\boot.efi"), cstr16!("\\boot.efi")];

/// Every boot.efi on volumes the firmware can read, as (volume, path).
pub fn find_boot_efi() -> Vec<(Handle, String)> {
    let mut found = Vec::new();
    for handle in boot::find_handles::<SimpleFileSystem>().unwrap_or_default() {
        let Ok(mut root) = open::<SimpleFileSystem>(handle).and_then(|mut fs| fs.open_volume()) else { continue };
        // Preboot and Recovery volumes keep boot.efi inside a directory named by the volume's UUID.
        let mut dirs = vec![String::new()];
        while let Ok(Some(e)) = root.read_entry_boxed() {
            if e.is_directory() && e.file_name().num_chars() == 36 {
                dirs.push(format!("\\{}", e.file_name()));
            }
        }
        for path in dirs.iter().flat_map(|d| PATHS.map(|p| format!("{d}{p}"))) {
            let Ok(name) = uefi::CString16::try_from(path.as_str()) else { continue };
            if root.open(&name, FileMode::Read, FileAttribute::empty()).is_ok() {
                found.push((handle, path));
            }
        }
    }
    found
}
