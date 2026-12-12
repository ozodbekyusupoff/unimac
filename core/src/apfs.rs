//! Finding the EFI driver that Apple stores inside every bootable APFS container.
//! Layout: Apple File System Reference (2020-06-22), nx_superblock_t and nx_efi_jumpstart_t.
use crate::{u32_at, u64_at};
use alloc::vec::Vec;

/// NX_MINIMUM_BLOCK_SIZE; the superblock is always readable with this size.
pub const MIN_BLOCK: usize = 4096;
/// Apple's driver is 0.7 MB; a much larger one means a damaged container.
const MAX_DRIVER: u32 = 16 << 20;

/// Fletcher-64 as described in the reference, "Calculating Checksums": over everything after the checksum.
pub fn checksum(block: &[u8]) -> u64 {
    const M: u64 = u32::MAX as u64;
    let (mut a, mut b) = (0u64, 0u64);
    for w in block[8..].chunks_exact(4) {
        a = (a + u32::from_le_bytes(w.try_into().unwrap()) as u64) % M;
        b = (b + a) % M;
    }
    let low = M - (a + b) % M;
    let high = M - (a + low) % M;
    high << 32 | low
}

fn valid(block: &[u8], magic: &[u8; 4]) -> bool {
    block.get(32..36) == Some(magic) && u64_at(block, 0) == Some(checksum(block))
}

/// Block size of a container, from its first 4096 bytes.
pub fn block_size(start: &[u8]) -> Option<usize> {
    let size = u32_at(start, 36)? as usize;
    (start.get(32..36)? == b"NXSB" && size.is_power_of_two() && (MIN_BLOCK..=65536).contains(&size)).then_some(size)
}

/// Block number of the jumpstart record; `None` when the container has no driver or is damaged.
pub fn jumpstart(superblock: &[u8]) -> Option<u64> {
    valid(superblock, b"NXSB").then(|| u64_at(superblock, 1272))?.filter(|b| *b != 0)
}

/// Driver length in bytes and its (first block, block count) extents.
pub fn driver(record: &[u8]) -> Option<(usize, Vec<(u64, u64)>)> {
    if !valid(record, b"JSDR") || u32_at(record, 36)? != 1 {
        return None;
    }
    let len = u32_at(record, 40).filter(|l| (1..MAX_DRIVER).contains(l))? as usize;
    let count = u32_at(record, 44)? as usize;
    let extents: Vec<_> = record.get(176..176usize.checked_add(count.checked_mul(16)?)?)?.chunks_exact(16)
        .map(|e| (u64_at(e, 0).unwrap(), u64_at(e, 8).unwrap())).collect();
    let blocks = extents.iter().try_fold(0u64, |a, e| a.checked_add(e.1))?;
    (blocks.checked_mul(record.len() as u64)? >= len as u64).then_some((len, extents))
}
