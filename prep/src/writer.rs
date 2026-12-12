//! Writes the USB drive. Works on anything seekable, so tests use a file instead of a drive.
//!
//! Order: wipe both partition tables, write the two file systems, check them, write the new GPT last.
//! Until the last step the drive has no partitions, so a cancelled or failed run leaves it plainly empty.
use crate::{error::{Error, Result, fail}, job::Job};
use fatfs::{FileSystem, FormatVolumeOptions, FsOptions};
use sha2::{Digest, Sha256};
use std::{fmt, fs::File, io::{self, Read, Seek, SeekFrom, Write}, path::PathBuf};
use unimac_core::report::Report;

pub const LOADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/loader.efi"));
pub const RULES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/rules.rs"));

const MIB: u64 = 1 << 20;
const SECTOR: u64 = 512;
const LOADER_PART: u64 = 512 * MIB;
/// More than any Recovery image needs; a smaller file system is quicker to create.
const IMAGE_PART_MAX: u64 = 8192 * MIB;

pub trait Device: Read + Write + Seek + fmt::Debug {}
impl<T: Read + Write + Seek + fmt::Debug> Device for T {}

pub struct Plan {
    /// BaseSystem.dmg; `None` makes a probe-only drive.
    pub image: Option<PathBuf>,
    /// Report of the computer that prepared the drive, a hint for the loader.
    pub report: Option<Report>,
}

impl Plan {
    fn image_size(&self) -> Result<u64> {
        self.image.as_ref().map_or(Ok(0), |p| Ok(p.metadata()?.len()))
    }
    /// Smallest drive this plan fits on.
    pub fn needed(&self) -> Result<u64> {
        let image = self.image_size()?;
        // FAT32 tables and the chunklist take well under 64 MiB on partitions of this size.
        Ok(LOADER_PART + 4 * MIB + if image > 0 { image + 64 * MIB } else { 0 })
    }
}

/// Block cache: raw drives accept only whole sectors, and FAT code writes a few bytes at a time.
#[derive(Debug)]
struct Cached<D: Device> { dev: D, size: u64, pos: u64, clock: u64, blocks: Vec<Block> }
#[derive(Debug)]
struct Block { start: u64, data: Vec<u8>, dirty: bool, used: u64 }
const BLOCKS: usize = 16;

impl<D: Device> Cached<D> {
    fn new(dev: D, size: u64) -> Self {
        Self { dev, size: size / SECTOR * SECTOR, pos: 0, clock: 0, blocks: Vec::new() }
    }
    fn write_back(dev: &mut D, b: &mut Block) -> io::Result<()> {
        if b.dirty {
            dev.seek(SeekFrom::Start(b.start))?;
            dev.write_all(&b.data)?;
            b.dirty = false;
        }
        Ok(())
    }
    fn block(&mut self, start: u64, will_overwrite: bool) -> io::Result<&mut Block> {
        self.clock += 1;
        let i = match self.blocks.iter().position(|b| b.start == start) {
            Some(i) => i,
            None => {
                let mut data = vec![0; MIB.min(self.size - start) as usize];
                if !will_overwrite {
                    self.dev.seek(SeekFrom::Start(start))?;
                    self.dev.read_exact(&mut data)?;
                }
                let new = Block { start, data, dirty: false, used: 0 };
                if self.blocks.len() < BLOCKS {
                    self.blocks.push(new);
                    self.blocks.len() - 1
                } else {
                    let oldest = (0..BLOCKS).min_by_key(|&i| self.blocks[i].used).unwrap();
                    // Written before being dropped from the cache, so an error loses nothing silently.
                    Self::write_back(&mut self.dev, &mut self.blocks[oldest])?;
                    self.blocks[oldest] = new;
                    oldest
                }
            }
        };
        self.blocks[i].used = self.clock;
        Ok(&mut self.blocks[i])
    }
    /// Writes everything and forgets it, so that the next read comes from the drive.
    fn sync(&mut self) -> io::Result<()> {
        for b in &mut self.blocks {
            Self::write_back(&mut self.dev, b)?;
        }
        self.blocks.clear();
        self.dev.flush()
    }
}
impl<D: Device> Read for Cached<D> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let start = self.pos / MIB * MIB;
        let at = (self.pos - start) as usize;
        let b = self.block(start, false)?;
        let n = buf.len().min(b.data.len() - at);
        buf[..n].copy_from_slice(&b.data[at..at + n]);
        self.pos += n as u64;
        Ok(n)
    }
}
impl<D: Device> Write for Cached<D> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let start = self.pos / MIB * MIB;
        let at = (self.pos - start) as usize;
        let len = MIB.min(self.size - start) as usize;
        let n = buf.len().min(len - at);
        let b = self.block(start, n == len)?;
        b.data[at..at + n].copy_from_slice(&buf[..n]);
        b.dirty = true;
        self.pos += n as u64;
        Ok(n)
    }
    /// Deliberately does nothing: FAT code flushes after every small write. `sync` does the work.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn seek_to(pos: u64, len: u64, to: SeekFrom) -> io::Result<u64> {
    match to {
        SeekFrom::Start(n) => Some(n),
        SeekFrom::End(n) => len.checked_add_signed(n),
        SeekFrom::Current(n) => pos.checked_add_signed(n),
    }.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))
}
impl<D: Device> Seek for Cached<D> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = seek_to(self.pos, self.size, to)?;
        Ok(self.pos)
    }
}

/// One partition of the drive, seen as a whole device.
struct Window<'a, D: Device> { dev: &'a mut Cached<D>, start: u64, len: u64, pos: u64 }
impl<D: Device> Read for Window<'_, D> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.len.saturating_sub(self.pos) as usize);
        self.dev.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.dev.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}
impl<D: Device> Write for Window<'_, D> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(self.len.saturating_sub(self.pos) as usize);
        self.dev.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.dev.write(&buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl<D: Device> Seek for Window<'_, D> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = seek_to(self.pos, self.len, to)?;
        Ok(self.pos)
    }
}

enum Source { Bytes(Vec<u8>), File(PathBuf) }
impl Source {
    fn open(&self) -> io::Result<Box<dyn Read + '_>> {
        Ok(match self {
            Self::Bytes(b) => Box::new(b.as_slice()),
            Self::File(p) => Box::new(File::open(p)?),
        })
    }
    fn len(&self) -> io::Result<u64> {
        Ok(match self { Self::Bytes(b) => b.len() as u64, Self::File(p) => p.metadata()?.len() })
    }
}
type Files = Vec<(String, Source)>;

fn copy_hashed(from: &mut dyn Read, to: &mut dyn Write, job: &Job) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; MIB as usize];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        job.advance(n as u64)?;
    }
}

fn fill(window: Window<'_, impl Device>, label: &[u8; 11], files: &Files, job: &Job) -> Result<Vec<[u8; 32]>> {
    let mut w = window;
    // Without this, leftovers of an older file system can survive in unused sectors.
    w.write_all(&vec![0; MIB as usize])?;
    w.seek(SeekFrom::Start(0))?;
    let sectors = u32::try_from(w.len / SECTOR).map_err(|_| Error::Message("partition is too large".into()))?;
    fatfs::format_volume(&mut w, FormatVolumeOptions::new().volume_label(*label).total_sectors(sectors)
        .fat_type(fatfs::FatType::Fat32))?;
    w.seek(SeekFrom::Start(0))?;
    let fs = FileSystem::new(w, FsOptions::new())?;
    let mut hashes = Vec::new();
    for (path, source) in files {
        let mut dir = fs.root_dir();
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_some() {
                dir = dir.create_dir(part)?;
            } else {
                let mut f = dir.create_file(part)?;
                hashes.push(copy_hashed(&mut *source.open()?, &mut f, job)?);
                f.flush()?;
            }
        }
    }
    fs.unmount()?;
    Ok(hashes)
}

fn check(window: Window<'_, impl Device>, files: &Files, hashes: &[[u8; 32]], job: &Job) -> Result<()> {
    let fs = FileSystem::new(window, FsOptions::new())?;
    for ((path, _), hash) in files.iter().zip(hashes) {
        let mut f = fs.root_dir().open_file(path)?;
        if copy_hashed(&mut f, &mut io::sink(), job)? != *hash {
            return fail(format!("{path} reads back differently: the drive is faulty"));
        }
    }
    Ok(())
}

fn wipe<D: Device>(dev: &mut Cached<D>) -> Result<()> {
    let zero = vec![0; MIB as usize];
    for start in [0, dev.size - MIB] {
        dev.seek(SeekFrom::Start(start))?;
        dev.write_all(&zero)?;
    }
    Ok(dev.sync()?)
}

/// Writes the whole drive. After an error the drive has no partition table.
pub fn create<D: Device>(dev: D, size: u64, plan: &Plan, job: &Job) -> Result<()> {
    if LOADER.is_empty() {
        return fail("this build of unimac-prep has no loader inside; run `cargo boot` and build it again");
    }
    if size < plan.needed()? {
        return fail("the drive is too small");
    }
    let mut loader_files: Files = vec![("EFI/BOOT/BOOTX64.EFI".into(), Source::Bytes(LOADER.to_vec()))];
    loader_files.extend(RULES.iter().map(|(n, s)| (format!("UNIMAC/rules/{n}"), Source::Bytes(s.as_bytes().to_vec()))));
    if let Some(r) = &plan.report {
        loader_files.push(("UNIMAC/prepared-on.json".into(), Source::Bytes(r.to_json().into_bytes())));
    }
    let mut image_files = Files::new();
    if let Some(dmg) = &plan.image {
        image_files.push(("com.apple.recovery.boot/BaseSystem.dmg".into(), Source::File(dmg.clone())));
        if let Some(list) = crate::image::chunklist_for(dmg) {
            image_files.push(("com.apple.recovery.boot/BaseSystem.chunklist".into(), Source::File(list)));
        }
    }
    let bytes = |f: &Files| f.iter().map(|x| x.1.len()).sum::<io::Result<u64>>();
    let total = bytes(&loader_files)? + bytes(&image_files)?;

    let mut dev = Cached::new(dev, size);
    let mut parts = vec![(MIB, LOADER_PART, "UniMac", b"UNIMAC     ", loader_files)];
    if !image_files.is_empty() {
        let start = MIB + LOADER_PART;
        let len = (dev.size / MIB * MIB - MIB - start).min(IMAGE_PART_MAX);
        parts.push((start, len, "macOS installer", b"INSTALLER  ", image_files));
    }

    job.start("step_erase", 0)?;
    job.erased.store(true, std::sync::atomic::Ordering::Relaxed);
    wipe(&mut dev)?;
    let result = (|| {
        let mut hashes = Vec::new();
        for (n, (start, len, _, label, files)) in parts.iter().enumerate() {
            job.start(if n == 0 { "step_loader" } else { "step_image" }, bytes(files)?)?;
            hashes.push(fill(Window { dev: &mut dev, start: *start, len: *len, pos: 0 }, label, files, job)?);
        }
        dev.sync()?;
        job.start("step_verify", total)?;
        for ((start, len, _, _, files), h) in parts.iter().zip(&hashes) {
            check(Window { dev: &mut dev, start: *start, len: *len, pos: 0 }, files, h, job)?;
        }
        // `check` updates nothing, but FAT code may mark the volume; write that before the table.
        dev.sync()?;
        let list: Vec<_> = parts.iter().map(|p| (p.0, p.1, p.2)).collect();
        write_gpt(&mut dev, &list)?;
        Ok(dev.sync()?)
    })();
    if let Err(e) = &result {
        crate::job::log(&format!("wiping after an error: {e}"));
        dev.blocks.clear();
        wipe(&mut dev)?;
    }
    result
}

fn write_gpt<D: Device>(dev: &mut Cached<D>, parts: &[(u64, u64, &str)]) -> Result<()> {
    let gpt_error = |e: gpt::GptError| Error::Message(format!("partition table: {e}"));
    let sectors = dev.size / SECTOR;
    gpt::mbr::ProtectiveMBR::with_lb_size(u32::try_from(sectors - 1).unwrap_or(u32::MAX))
        .overwrite_lba0(dev).map_err(|e| Error::Message(format!("protective MBR: {e}")))?;
    let mut disk = gpt::GptConfig::new().writable(true).logical_block_size(gpt::disk::LogicalBlockSize::Lb512)
        .create_from_device(&mut *dev, None).map_err(gpt_error)?;
    for (start, len, name) in parts {
        // "Basic data", not "EFI system": Windows gives no letter to EFI partitions, and the user
        // has to copy reports from this one. Firmware looks for \EFI\BOOT on any FAT partition
        // of a removable drive (UEFI 2.10, 3.5.1.1 and 13.3.1).
        disk.add_partition_at(name, next_id(&disk), start / SECTOR, len / SECTOR, gpt::partition_types::BASIC, 0)
            .map_err(gpt_error)?;
    }
    disk.write().map_err(gpt_error)?;
    Ok(())
}
fn next_id<D: gpt::DiskDevice>(disk: &gpt::GptDisk<D>) -> u32 {
    disk.partitions().keys().max().map_or(1, |n| n + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn plan(dir: &str, image: usize) -> Plan {
        let dir = std::env::temp_dir().join(format!("unimac-{dir}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dmg = dir.join("BaseSystem.dmg");
        std::fs::write(&dmg, (0..image).map(|i| (i / 7) as u8).collect::<Vec<_>>()).unwrap();
        std::fs::write(dir.join("BaseSystem.chunklist"), b"list").unwrap();
        Plan { image: Some(dmg), report: None }
    }

    #[test]
    fn drive_has_two_readable_partitions() {
        if LOADER.is_empty() {
            eprintln!("skipped: run `cargo boot` first");
            return;
        }
        let plan = plan("ok", 5_000_000);
        let size = plan.needed().unwrap() + 3 * MIB + 512;
        let mut disk = Cursor::new(vec![0xaau8; size as usize]); // a used drive, not a blank one
        create(&mut disk, size, &plan, &Job::default()).unwrap();

        let mut data = disk.into_inner();
        let table = gpt::GptConfig::new().open_from_device(Cursor::new(data.clone())).unwrap();
        let parts: Vec<_> = table.partitions().values().map(|p| (p.first_lba * SECTOR, (p.last_lba + 1 - p.first_lba) * SECTOR)).collect();
        assert_eq!(parts.len(), 2);
        let read = |data: &mut Vec<u8>, part: (u64, u64), path: &str| {
            let fs = FileSystem::new(Cursor::new(data[part.0 as usize..(part.0 + part.1) as usize].to_vec()), FsOptions::new()).unwrap();
            let mut out = Vec::new();
            fs.root_dir().open_file(path).unwrap().read_to_end(&mut out).unwrap();
            out
        };
        assert_eq!(read(&mut data, parts[0], "EFI/BOOT/BOOTX64.EFI"), LOADER);
        assert_eq!(read(&mut data, parts[0], &format!("UNIMAC/rules/{}", RULES[0].0)), RULES[0].1.as_bytes());
        assert_eq!(read(&mut data, parts[1], "com.apple.recovery.boot/BaseSystem.dmg"), std::fs::read(plan.image.unwrap()).unwrap());
    }

    #[test]
    fn cancelled_drive_is_left_empty() {
        let plan = plan("cancel", 1000);
        let size = plan.needed().unwrap();
        let job = Job::default();
        job.cancel();
        let mut disk = Cursor::new(vec![0xaau8; size as usize]);
        // Cancelled before the first write: untouched.
        assert!(create(&mut disk, size, &plan, &job).is_err());
        assert!(!job.erased.into_inner());
        assert!(disk.get_ref().iter().all(|b| *b == 0xaa));
        assert!(create(&mut disk, size - 1, &plan, &Job::default()).is_err(), "too small");
    }

    /// A drive that fails in the middle of writing.
    #[derive(Debug)]
    struct Failing(Cursor<Vec<u8>>, u64);
    impl Read for Failing { fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { self.0.read(b) } }
    impl Seek for Failing { fn seek(&mut self, p: SeekFrom) -> io::Result<u64> { self.0.seek(p) } }
    impl Write for Failing {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.0.position() == self.1 { return Err(io::Error::other("bad sector")); }
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }

    #[test]
    fn failed_drive_has_no_partition_table() {
        if LOADER.is_empty() {
            return;
        }
        let plan = plan("fail", 3_000_000);
        let size = plan.needed().unwrap().next_multiple_of(SECTOR); // real drives are whole sectors
        let mut disk = Failing(Cursor::new(vec![0xaa; size as usize]), MIB + LOADER_PART);
        assert!(create(&mut disk, size, &plan, &Job::default()).is_err());
        let data = disk.0.into_inner();
        assert!(data[..MIB as usize].iter().chain(&data[(size - MIB) as usize..]).all(|b| *b == 0));
    }
}
