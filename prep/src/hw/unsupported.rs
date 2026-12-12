//! Development on macOS: reports can be opened and disk images written, nothing else.
use super::Disk;
use crate::error::{Result, fail};
use unimac_core::report::Report;

pub fn collect() -> Result<Report> {
    fail("this system cannot be checked; open a report instead")
}
pub fn disks() -> Result<Vec<Disk>> {
    Ok(Vec::new())
}
pub fn open(_: &Disk) -> Result<std::fs::File> {
    fail("writing drives is supported on Windows and Linux")
}
