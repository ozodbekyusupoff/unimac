#![cfg_attr(not(test), no_std)]
extern crate alloc;

pub mod acpi;
pub mod apfs;
pub mod cpuid;
pub mod hfsplus;
pub mod report;
pub mod rules;
pub mod smbios;
pub mod udif;

/// Little-endian reads that return `None` past the end: firmware tables are untrusted input.
pub(crate) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}
pub(crate) fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}
pub(crate) fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?))
}
