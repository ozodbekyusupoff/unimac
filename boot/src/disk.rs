//! Files on the volume the loader was started from.
use alloc::{vec, vec::Vec};
use uefi::{CString16, Result, Status, boot};
use uefi::proto::media::file::{Directory, File, FileAttribute, FileMode, FileType, RegularFile};

pub fn root() -> Result<Directory> {
    // The protocol is closed again here; the directory handle stays valid without it.
    boot::get_image_file_system(boot::image_handle())?.open_volume()
}

fn path(p: &str) -> Result<CString16> {
    CString16::try_from(p).map_err(|_| Status::INVALID_PARAMETER.into())
}

/// Opens a directory, creating the last path element when it is missing.
pub fn make_dir(root: &mut Directory, name: &str) -> Result<Directory> {
    root.open(&path(name)?, FileMode::CreateReadWrite, FileAttribute::DIRECTORY)?
        .into_directory().ok_or_else(|| Status::ACCESS_DENIED.into())
}

pub fn exists(dir: &mut Directory, name: &str) -> bool {
    path(name).is_ok_and(|p| dir.open(&p, FileMode::Read, FileAttribute::empty()).is_ok())
}

pub fn create(dir: &mut Directory, name: &str) -> Result<RegularFile> {
    let p = path(name)?;
    // CreateReadWrite keeps old contents, so a shorter file would end in stale bytes.
    if let Ok(old) = dir.open(&p, FileMode::ReadWrite, FileAttribute::empty()) {
        old.delete().map_err(|e| uefi::Error::from(e.status()))?;
    }
    dir.open(&p, FileMode::CreateReadWrite, FileAttribute::empty())?
        .into_regular_file().ok_or_else(|| Status::ACCESS_DENIED.into())
}

pub fn write(dir: &mut Directory, name: &str, data: &[u8]) -> Result {
    let mut f = create(dir, name)?;
    f.write(data).map_err(|e| uefi::Error::from(e.status()))?;
    f.flush()
}

/// Reads all regular files of a directory whose name ends with `suffix`, sorted by name.
pub fn read_all(root: &mut Directory, dir: &str, suffix: &str) -> Result<Vec<Vec<u8>>> {
    let mut d = root.open(&path(dir)?, FileMode::Read, FileAttribute::empty())?
        .into_directory().ok_or(Status::NOT_FOUND)?;
    let mut files = Vec::new();
    while let Some(info) = d.read_entry_boxed()? {
        let name = alloc::string::String::from(info.file_name());
        if info.is_directory() || name.starts_with('.') || !name.to_ascii_lowercase().ends_with(suffix) {
            continue;
        }
        files.push((name, info.file_size() as usize));
    }
    files.sort();
    let mut out = Vec::new();
    for (name, size) in files {
        let FileType::Regular(mut f) = d.open(&path(&name)?, FileMode::Read, FileAttribute::empty())?.into_type()? else { continue };
        let mut data = vec![0; size];
        let n = f.read(&mut data).map_err(|e| uefi::Error::from(e.status()))?;
        data.truncate(n);
        out.push(data);
    }
    Ok(out)
}

