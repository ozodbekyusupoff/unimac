//! SMBIOS structures. Layout: DMTF DSP0134 3.7, chapters 6.1 and 7.
//! Serial numbers, asset tags and the system UUID are deliberately not read.
use crate::{report::Board, u16_at, u32_at};
use alloc::{string::String, vec::Vec};

/// The Mac we present. The model decides which kernel settings and updates macOS picks.
pub struct Mac {
    pub model: &'static str,
    pub family: &'static str,
    pub board: &'static str,
    /// Apple firmware feature bits and their mask.
    pub features: [u64; 2],
}

/// Values: AppleModels/DataBase/{iMac/IM201,MacBookPro/MBP161}.yaml in OpenCorePkg.
/// Both boards are listed in PlatformSupport.plist of Tahoe 26.6.2.
pub const DESKTOP: Mac = Mac { model: "iMac20,1", family: "iMac", board: "Mac-CFF7D910A743CAAF", features: [0x8_FFB3_F066, 0x8_FFFF_FFFF] };
pub const LAPTOP: Mac = Mac { model: "MacBookPro16,1", family: "MacBook Pro", board: "Mac-E1008331FDC96864", features: [0x8_FDAF_F066, 0x8_FFFF_FF7F] };
const BIOS: [&str; 2] = ["2094.80.5.0.0", "01/21/2026"];

/// The structure at the start of `table` and its strings, without the final zeros; then the rest.
fn split(table: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let len = usize::from(*table.get(1)?);
    if len < 4 || table.len() < len {
        return None;
    }
    let (body, tail) = table.split_at(len);
    // The string set ends with two zero bytes, even when there are no strings.
    let end = tail.windows(2).position(|w| w == [0, 0])?;
    Some((body, &tail[..end], &tail[end + 2..]))
}

/// The same table with the identity of `mac`. Returns the table and the number of structures.
/// shortcut: serial numbers become "0"; a generated serial is needed before anyone signs in to iCloud.
pub fn present(table: &[u8], mac: &Mac) -> (Vec<u8>, u16) {
    const APPLE: &str = "Apple Inc.";
    let (mut out, mut count, mut rest) = (Vec::new(), 0, table);
    while let Some((body, strings, tail)) = split(rest) {
        rest = tail;
        let fields: &[(usize, &str)] = match body[0] {
            0 => &[(4, APPLE), (5, BIOS[0]), (8, BIOS[1])],
            1 => &[(4, APPLE), (5, mac.model), (6, "1.0"), (7, "0"), (0x1a, mac.family)],
            2 => &[(4, APPLE), (5, mac.board), (6, mac.model), (7, "0")],
            3 => &[(4, APPLE), (6, mac.board), (7, "0")],
            127 => break,
            _ => &[],
        };
        let start = out.len();
        out.extend(body);
        out.extend(strings);
        // New strings go to the end: several fields may share an old one.
        let mut n = if strings.is_empty() { 0 } else { strings.split(|b| *b == 0).count() as u8 };
        for (offset, value) in fields.iter().filter(|f| f.0 < body.len()) {
            if n > 0 {
                out.push(0);
            }
            out.extend(value.as_bytes());
            n += 1;
            out[start + offset] = n;
        }
        out.extend([0, 0]);
        count += 1;
    }
    // Apple's type 128, APPLE_SMBIOS_TABLE_TYPE128 in AppleSmBios.h: feature bits, no flash regions.
    let [features, mask] = mac.features.map(u64::to_le_bytes);
    let mut apple = [0u8; 96];
    apple[..4].copy_from_slice(&[128, 96, 0x80, 0xff]);
    apple[8..12].copy_from_slice(&features[..4]);
    apple[12..16].copy_from_slice(&mask[..4]);
    apple[88..92].copy_from_slice(&features[4..]);
    apple[92..96].copy_from_slice(&mask[4..]);
    out.extend(apple);
    out.extend([0, 0, 127, 4, 0xfe, 0xff, 0, 0]);
    (out, count + 2)
}

/// Walks the structure table and returns the board description and installed memory in MiB.
pub fn parse(table: &[u8]) -> (Board, u64) {
    let mut board = Board::default();
    let mut memory = 0u64;
    let mut rest = table;
    while let Some((body, strings, tail)) = split(rest) {
        rest = tail;
        let string = |offset: usize| -> String {
            match body.get(offset) {
                None | Some(0) => String::new(),
                Some(&n) => strings.split(|b| *b == 0).nth(n as usize - 1)
                    .map(|s| String::from(String::from_utf8_lossy(s).trim())).unwrap_or_default(),
            }
        };
        match body[0] {
            0 => {
                board.bios_version = string(5);
                board.bios_date = string(8);
            }
            1 => {
                board.system_vendor = string(4);
                board.system_product = string(5);
            }
            2 if board.board_product.is_empty() => {
                board.board_vendor = string(4);
                board.board_product = string(5);
            }
            // Bit 7 of the chassis type only says that a lock is present.
            3 if board.chassis == 0 => board.chassis = body.get(5).copied().unwrap_or(0) & 0x7f,
            17 => memory += match u16_at(body, 0x0c) {
                None | Some(0) | Some(0xffff) => 0,
                Some(0x7fff) => u32_at(body, 0x1c).unwrap_or(0) as u64 & 0x7fff_ffff,
                Some(s) if s & 0x8000 != 0 => (s & 0x7fff) as u64 / 1024,
                Some(s) => s as u64,
            },
            127 => break,
            _ => {}
        }
    }
    (board, memory)
}
