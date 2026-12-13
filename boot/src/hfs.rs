//! Publishes HFS+ volumes to the firmware and to boot.efi through EFI_SIMPLE_FILE_SYSTEM_PROTOCOL.
//! UEFI 2.10, chapters 13.4 and 13.5. Read only.
use crate::{apfs::{open, read}, error, info};
use alloc::{boxed::Box, rc::Rc, string::String, vec::Vec};
use core::{cell::RefCell, ffi::c_void, mem::offset_of, ptr, slice};
use uefi::{Guid, Handle, Identify, Result, Status, boot, guid};
use uefi::proto::media::{block::BlockIO, fs::SimpleFileSystem};
use uefi_raw::{Char16, protocol::file_system::*};
use unimac_core::hfsplus::{Entry, Hfs, Volume};

const FILE_INFO: Guid = guid!("09576e92-6d3f-11d2-8e39-00a0c969723b");
const FILE_SYSTEM_INFO: Guid = guid!("09576e93-6d3f-11d2-8e39-00a0c969723b");
const VOLUME_LABEL: Guid = guid!("db47d7d3-fe81-11d3-9a35-0090273fc14d");
const LABEL: &str = "macOS Base System";

struct Partition(boot::ScopedProtocol<BlockIO>);

impl Volume for Partition {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Option<()> {
        let size = self.0.media().block_size() as u64;
        let skip = (offset % size) as usize;
        let data = read(&mut self.0, offset - skip as u64, skip + buf.len()).ok()?;
        buf.copy_from_slice(&data[skip..]);
        Some(())
    }
}

type Fs = Rc<RefCell<Hfs<Partition>>>;

#[repr(C)]
struct Root { io: SimpleFileSystemProtocol, fs: Fs }

#[repr(C)]
struct Node {
    /// First, so the protocol pointer is also a pointer to this structure.
    io: FileProtocolV1,
    fs: Fs,
    /// Folders from the root down to this entry, itself included.
    path: Vec<Entry>,
    position: u64,
    /// Folder contents, read once.
    list: Option<Vec<Entry>>,
}

impl Node {
    fn create(fs: Fs, path: Vec<Entry>) -> *mut FileProtocolV1 {
        let io = FileProtocolV1 {
            revision: FileProtocolRevision::REVISION_1, open: file_open, close, delete, read: file_read, write,
            get_position, set_position, get_info, set_info, flush,
        };
        Box::into_raw(Box::new(Self { io, fs, path, position: 0, list: None })).cast()
    }
    fn entry(&self) -> &Entry {
        self.path.last().expect("a path always has the root")
    }
}

/// SAFETY for all callers: the firmware passes back the pointer made by `Node::create`, and one call runs at a time.
unsafe fn node<'a>(this: *const FileProtocolV1) -> &'a mut Node {
    unsafe { &mut *this.cast_mut().cast::<Node>() }
}

unsafe extern "efiapi" fn open_volume(this: *mut SimpleFileSystemProtocol, out: *mut *mut FileProtocolV1) -> Status {
    // SAFETY: `this` is the leaked Root from `publish`; `out` is the caller's pointer.
    unsafe {
        let fs = (*this.cast::<Root>()).fs.clone();
        let root = fs.borrow().root();
        *out = Node::create(fs, alloc::vec![root]);
    }
    Status::SUCCESS
}

unsafe extern "efiapi" fn file_open(this: *mut FileProtocolV1, out: *mut *mut FileProtocolV1, name: *const Char16, mode: FileMode, _: FileAttribute) -> Status {
    if mode != FileMode::READ {
        return Status::WRITE_PROTECTED;
    }
    // SAFETY: see `node`; `name` is NUL-terminated by the specification.
    let (n, name) = unsafe {
        let len = (0..).take_while(|i| *name.add(*i) != 0).count();
        (node(this), String::from_utf16_lossy(slice::from_raw_parts(name, len)))
    };
    let mut path = n.path.clone();
    if name.starts_with('\\') || !n.entry().dir {
        path.truncate(if name.starts_with('\\') { 1 } else { path.len() - 1 });
    }
    for part in name.split(['\\', '/']).filter(|p| !p.is_empty() && *p != ".") {
        let at = path.last().expect("never emptied");
        if part == ".." {
            if path.len() > 1 { path.pop(); }
            continue;
        }
        let found = if at.dir { n.fs.borrow_mut().find(at.id, part) } else { None };
        match found {
            Some(e) => path.push(e),
            None => return Status::NOT_FOUND,
        }
    }
    unsafe { *out = Node::create(n.fs.clone(), path) };
    Status::SUCCESS
}

unsafe extern "efiapi" fn close(this: *mut FileProtocolV1) -> Status {
    // SAFETY: the caller gives up the handle made by `Node::create`.
    drop(unsafe { Box::from_raw(this.cast::<Node>()) });
    Status::SUCCESS
}
unsafe extern "efiapi" fn delete(this: *mut FileProtocolV1) -> Status {
    let _ = unsafe { close(this) };
    Status::WARN_DELETE_FAILURE
}

unsafe extern "efiapi" fn file_read(this: *mut FileProtocolV1, size: *mut usize, out: *mut c_void) -> Status {
    let n = unsafe { node(this) };
    if n.entry().dir {
        if n.list.is_none() {
            n.list = n.fs.borrow_mut().list(n.entry().id);
        }
        let Some(list) = &n.list else { return Status::VOLUME_CORRUPTED };
        let Some(e) = list.get(n.position as usize) else { unsafe { *size = 0 }; return Status::SUCCESS };
        let status = unsafe { put(&file_info(e, n.fs.borrow().block_size()), size, out) };
        if status == Status::SUCCESS {
            n.position += 1;
        }
        return status;
    }
    let data = n.entry().data.clone();
    if n.position > data.size {
        return Status::DEVICE_ERROR;
    }
    // SAFETY: the caller's buffer is `*size` bytes long. A null pointer is only allowed with size 0.
    let buf = unsafe { if *size == 0 { &mut [][..] } else { slice::from_raw_parts_mut(out.cast::<u8>(), *size) } };
    match n.fs.borrow_mut().read(&data, n.position, buf) {
        Some(done) => {
            n.position += done as u64;
            unsafe { *size = done };
            Status::SUCCESS
        }
        None => Status::DEVICE_ERROR,
    }
}

unsafe extern "efiapi" fn write(_: *mut FileProtocolV1, _: *mut usize, _: *const c_void) -> Status { Status::WRITE_PROTECTED }
unsafe extern "efiapi" fn flush(_: *mut FileProtocolV1) -> Status { Status::SUCCESS }
unsafe extern "efiapi" fn set_info(_: *mut FileProtocolV1, _: *const Guid, _: usize, _: *const c_void) -> Status { Status::WRITE_PROTECTED }

unsafe extern "efiapi" fn get_position(this: *const FileProtocolV1, out: *mut u64) -> Status {
    let n = unsafe { node(this) };
    if n.entry().dir {
        return Status::UNSUPPORTED;
    }
    unsafe { *out = n.position };
    Status::SUCCESS
}
unsafe extern "efiapi" fn set_position(this: *mut FileProtocolV1, position: u64) -> Status {
    let n = unsafe { node(this) };
    if n.entry().dir && position != 0 {
        return Status::UNSUPPORTED;
    }
    // u64::MAX means the end of the file.
    n.position = if position == u64::MAX { n.entry().data.size } else { position };
    Status::SUCCESS
}

unsafe extern "efiapi" fn get_info(this: *mut FileProtocolV1, kind: *const Guid, size: *mut usize, out: *mut c_void) -> Status {
    let n = unsafe { node(this) };
    let fs = n.fs.borrow();
    let data = match unsafe { *kind } {
        FILE_INFO => file_info(n.entry(), fs.block_size()),
        VOLUME_LABEL => text(LABEL),
        FILE_SYSTEM_INFO => {
            // EFI_FILE_SYSTEM_INFO: Size, ReadOnly (padded to 8), VolumeSize, FreeSpace, BlockSize, label.
            let label = text(LABEL);
            let mut d = Vec::new();
            for v in [36 + label.len() as u64, 1, fs.total_blocks as u64 * fs.block_size(), 0] { d.extend(v.to_le_bytes()); }
            d.extend((fs.block_size() as u32).to_le_bytes());
            d.extend(label);
            d
        }
        _ => return Status::UNSUPPORTED,
    };
    unsafe { put(&data, size, out) }
}

fn text(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// EFI_FILE_INFO. Times stay zero: boot.efi compares none of them on a read-only volume.
fn file_info(e: &Entry, block: u64) -> Vec<u8> {
    let name = text(&e.name);
    let head = offset_of!(FileInfo, file_name);
    let mut d = alloc::vec![0; head];
    let attribute = FileAttribute::READ_ONLY | if e.dir { FileAttribute::DIRECTORY } else { FileAttribute::empty() };
    for (o, v) in [(0, (head + name.len()) as u64), (8, e.data.size), (16, e.data.size.next_multiple_of(block)), (offset_of!(FileInfo, attribute), attribute.bits())] {
        d[o..o + 8].copy_from_slice(&v.to_le_bytes());
    }
    d.extend(name);
    d
}

/// Copies to the caller's buffer, or tells how large it must be.
unsafe fn put(data: &[u8], size: *mut usize, out: *mut c_void) -> Status {
    // SAFETY: `size` is valid and describes `out`, as the specification requires.
    unsafe {
        let room = size.replace(data.len());
        if room < data.len() {
            return Status::BUFFER_TOO_SMALL;
        }
        ptr::copy_nonoverlapping(data.as_ptr(), out.cast(), data.len());
    }
    Status::SUCCESS
}

/// Adds a file system to every HFS+ partition that has none.
pub fn publish() {
    for handle in boot::find_handles::<BlockIO>().unwrap_or_default() {
        let Ok(io) = open::<BlockIO>(handle) else { continue };
        if !io.media().is_media_present() || open::<SimpleFileSystem>(handle).is_ok() {
            continue;
        }
        let Some(fs) = Hfs::open(Partition(io)) else { continue };
        match attach(handle, fs) {
            Ok(()) => info!("hfs", "found an HFS+ volume"),
            Err(e) => error!("hfs", "cannot publish the volume: {}", e.status()),
        }
    }
}

fn attach(handle: Handle, fs: Hfs<Partition>) -> Result {
    let io = SimpleFileSystemProtocol { revision: 0x0001_0000, open_volume };
    let root = Box::leak(Box::new(Root { io, fs: Rc::new(RefCell::new(fs)) }));
    // SAFETY: the structure is leaked and starts with the protocol.
    unsafe { boot::install_protocol_interface(Some(handle), &SimpleFileSystem::GUID, ptr::from_mut(root).cast()) }.map(|_| ())
}
