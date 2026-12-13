//! Apple disk images (.dmg, "UDIF"): where each sector lives in the file.
//! Layout: AppleDiskImage.h in OpenCorePkg. All numbers are big endian.
use alloc::vec::Vec;

pub const SECTOR: u64 = 512;
pub const TRAILER: usize = 512;
/// Apple's images use chunks of 1 MiB or less; a larger one means a damaged file.
const MAX_CHUNK: u64 = 16 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Zero, Raw, Zlib }

/// `sectors` sectors from `first`, stored as `len` bytes at `offset` in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk { pub kind: Kind, pub first: u64, pub sectors: u64, pub offset: u64, pub len: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trailer { pub data: u64, pub xml: u64, pub xml_len: usize, pub sectors: u64 }

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?))
}

/// The last 512 bytes of a file that is `file_len` bytes long.
pub fn trailer(b: &[u8], file_len: u64) -> Option<Trailer> {
    let t = Trailer { data: u64_at(b, 24)?, xml: u64_at(b, 216)?, xml_len: u64_at(b, 224)?.try_into().ok()?, sectors: u64_at(b, 492)? };
    let fits = t.xml.checked_add(t.xml_len as u64)? <= file_len && t.xml_len <= 16 << 20;
    (b.starts_with(b"koly") && fits && t.sectors > 0).then_some(t)
}

/// All chunks, sorted by first sector, without gaps. `None` when anything is damaged or unsupported.
pub fn chunks(xml: &str, t: &Trailer, file_len: u64) -> Option<Vec<Chunk>> {
    // The property list holds one base64 table per partition, under the key "blkx".
    let list = xml.split_once("<key>blkx</key>")?.1.split_once("</array>")?.0;
    let mut out = Vec::new();
    for part in list.split("<data>").skip(1) {
        let table = base64(part.split_once("</data>")?.0)?;
        if !table.starts_with(b"mish") {
            return None;
        }
        let (start, data) = (u64_at(&table, 8)?, t.data.checked_add(u64_at(&table, 24)?)?);
        for i in 0..u32_at(&table, 200)? as usize {
            let o = 204 + i.checked_mul(40)?;
            let kind = match u32_at(&table, o)? {
                0 | 2 => Kind::Zero,
                1 => Kind::Raw,
                0x8000_0005 => Kind::Zlib,
                0x7fff_fffe | 0xffff_ffff => continue, // comment, end of table
                _ => return None,
            };
            let c = Chunk {
                kind, first: start.checked_add(u64_at(&table, o + 8)?)?, sectors: u64_at(&table, o + 16)?,
                offset: data.checked_add(u64_at(&table, o + 24)?)?, len: u64_at(&table, o + 32)?,
            };
            let bytes = c.sectors.checked_mul(SECTOR)?;
            let ok = match kind {
                Kind::Zero => true,
                Kind::Raw => c.len == bytes && c.offset.checked_add(c.len)? <= file_len,
                Kind::Zlib => bytes <= MAX_CHUNK && c.offset.checked_add(c.len)? <= file_len,
            };
            if !ok {
                return None;
            }
            if c.sectors > 0 {
                out.push(c);
            }
        }
    }
    out.sort_by_key(|c| c.first);
    let mut next = 0;
    for c in &out {
        if c.first != next {
            return None;
        }
        next = next.checked_add(c.sectors)?;
    }
    (next == t.sectors).then_some(out)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}
