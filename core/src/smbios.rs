//! SMBIOS structures. Layout: DMTF DSP0134 3.7, chapters 6.1 and 7.
//! Serial numbers, asset tags and the system UUID are deliberately not read.
use crate::{report::Board, u16_at, u32_at};
use alloc::string::String;

/// Walks the structure table and returns the board description and installed memory in MiB.
pub fn parse(table: &[u8]) -> (Board, u64) {
    let mut board = Board::default();
    let mut memory = 0u64;
    let mut rest = table;
    while rest.len() >= 4 {
        let (kind, len) = (rest[0], rest[1] as usize);
        if len < 4 || rest.len() < len {
            break;
        }
        let (body, tail) = rest.split_at(len);
        // The string set ends with two zero bytes, even when there are no strings.
        let Some(end) = tail.windows(2).position(|w| w == [0, 0]) else { break };
        let strings = &tail[..end];
        let string = |offset: usize| -> String {
            match body.get(offset) {
                None | Some(0) => String::new(),
                Some(&n) => strings.split(|b| *b == 0).nth(n as usize - 1)
                    .map(|s| String::from(String::from_utf8_lossy(s).trim())).unwrap_or_default(),
            }
        };
        match kind {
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
        rest = &tail[end + 2..];
    }
    (board, memory)
}
