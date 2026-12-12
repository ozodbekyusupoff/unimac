//! ACPI table headers. Layout: ACPI 6.5, 5.2.5 (RSDP) and 5.2.6 (System Description Table Header).
use crate::{report::AcpiTable, u32_at};
use alloc::string::String;

pub const HEADER_LEN: usize = 36;

/// Tables that identify one machine or its licence: MSDM holds the Windows product key,
/// SLIC the OEM activation data. Their contents never leave the computer.
const PRIVATE: &[&str] = &["MSDM", "SLIC"];

pub fn checksum_ok(bytes: &[u8]) -> bool {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b)) == 0
}

fn text(b: &[u8]) -> String {
    let s: String = b.iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { ' ' }).collect();
    String::from(s.trim())
}

pub fn is_private(signature: &str) -> bool {
    PRIVATE.contains(&signature)
}

/// Describes a complete table. `file` is left empty for the caller to fill in.
pub fn describe(table: &[u8]) -> Option<AcpiTable> {
    let length = u32_at(table, 4)?;
    if (length as usize) < HEADER_LEN || table.len() < length as usize {
        return None;
    }
    Some(AcpiTable {
        signature: text(&table[0..4]),
        oem_id: text(&table[10..16]),
        oem_table_id: text(&table[16..24]),
        revision: table[8],
        length,
        checksum_ok: checksum_ok(&table[..length as usize]),
        file: None,
    })
}

/// Physical addresses listed in an RSDT (4-byte entries) or XSDT (8-byte entries).
pub fn root_entries(table: &[u8]) -> alloc::vec::Vec<u64> {
    let Some(len) = u32_at(table, 4) else { return Default::default() };
    let body = table.get(HEADER_LEN..len as usize).unwrap_or_default();
    let wide = table.starts_with(b"XSDT");
    body.chunks_exact(if wide { 8 } else { 4 })
        .map(|c| c.iter().rev().fold(0u64, |a, b| a << 8 | *b as u64))
        .filter(|a| *a != 0)
        .collect()
}
