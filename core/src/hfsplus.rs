//! Read-only HFS+, the file system inside Apple's Recovery image. PC firmware cannot read it.
//! Layout: Apple Technical Note TN1150. All numbers are big endian.
// shortcut: files with more than 8 extents and compressed files are refused; Apple's image has none on the boot path.
use alloc::{string::String, vec, vec::Vec};

/// Reads exactly `buf.len()` bytes at a byte offset of the volume.
pub trait Volume { fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Option<()>; }

const ROOT: u32 = 2;
const MAX_NODE: usize = 32768;

#[derive(Debug, Clone, Default)]
pub struct Fork { pub size: u64, extents: [(u32, u32); 8] }

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub id: u32,
    pub dir: bool,
    pub data: Fork,
    /// Inode number when this is a hard link.
    link: Option<u32>,
    compressed: bool,
}

pub struct Hfs<V> {
    volume: V,
    block: u64,
    pub total_blocks: u32,
    catalog: Fork,
    root_node: u32,
    node_size: usize,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn fork(b: &[u8], o: usize) -> Option<Fork> {
    let mut f = Fork { size: (u32_at(b, o)? as u64) << 32 | u32_at(b, o + 4)? as u64, ..Default::default() };
    for (i, e) in f.extents.iter_mut().enumerate() {
        *e = (u32_at(b, o + 16 + i * 8)?, u32_at(b, o + 20 + i * 8)?);
    }
    Some(f)
}

impl<V: Volume> Hfs<V> {
    /// `None` when the volume is not HFS+.
    pub fn open(mut volume: V) -> Option<Self> {
        let mut h = [0; 512];
        volume.read_at(1024, &mut h)?;
        let block = u32_at(&h, 40)?;
        if !matches!(&h[..2], b"H+" | b"HX") || !block.is_power_of_two() || block < 512 {
            return None;
        }
        let mut fs = Self { volume, block: block as u64, total_blocks: u32_at(&h, 44)?, catalog: fork(&h, 272)?, root_node: 0, node_size: 512 };
        // Node 0 is the header node; its first record starts at byte 14.
        let head = fs.node(0)?;
        (fs.root_node, fs.node_size) = (u32_at(&head, 16)?, u16_at(&head, 32)? as usize);
        (fs.node_size.is_power_of_two() && (512..=MAX_NODE).contains(&fs.node_size)).then_some(fs)
    }

    pub fn block_size(&self) -> u64 {
        self.block
    }

    pub fn root(&self) -> Entry {
        Entry { name: String::new(), id: ROOT, dir: true, data: Fork::default(), link: None, compressed: false }
    }

    /// Reads up to `buf.len()` bytes; fewer only at the end of the file.
    pub fn read(&mut self, f: &Fork, offset: u64, buf: &mut [u8]) -> Option<usize> {
        let total = (f.size.saturating_sub(offset)).min(buf.len() as u64) as usize;
        let (mut skip, mut done) = (offset, 0);
        for &(start, count) in &f.extents {
            let len = count as u64 * self.block;
            if skip >= len {
                skip -= len;
                continue;
            }
            if done == total {
                break;
            }
            let n = ((len - skip) as usize).min(total - done);
            self.volume.read_at(start as u64 * self.block + skip, &mut buf[done..done + n])?;
            (skip, done) = (0, done + n);
        }
        (done == total).then_some(total)
    }

    fn node(&mut self, n: u32) -> Option<Vec<u8>> {
        let mut b = vec![0; self.node_size];
        let catalog = self.catalog.clone();
        (self.read(&catalog, n as u64 * self.node_size as u64, &mut b)? == self.node_size).then_some(b)
    }

    /// Entries of a folder. The catalog is ordered by parent first, so one walk along the leaves finds all.
    pub fn list(&mut self, folder: u32) -> Option<Vec<Entry>> {
        let mut n = self.root_node;
        let mut node = self.node(n)?;
        // Byte 8 is the node kind: 0 is an index node, -1 a leaf. Down: last record with a key before the folder.
        for _ in 0..16 {
            if node[8] != 0 {
                break;
            }
            let mut next = None;
            for r in records(&node)? {
                // An equal parent may start in the child before, so only smaller keys move on.
                if next.is_some() && key(r)?.0 >= folder {
                    break;
                }
                next = u32_at(r, 2 + u16_at(r, 0)? as usize);
            }
            n = next?;
            node = self.node(n)?;
        }
        let mut out = Vec::new();
        // A damaged image could link the leaves in a circle, so the walk is bounded by the catalog's size.
        for _ in 0..self.catalog.size / self.node_size as u64 {
            if node[8] != 0xff {
                return None;
            }
            for r in records(&node)? {
                let (parent, name) = key(r)?;
                if parent > folder {
                    return Some(out);
                }
                if parent == folder && let Some(e) = entry(name, r.get(2 + u16_at(r, 0)? as usize..)?) {
                    out.push(e);
                }
            }
            match u32_at(&node, 0)? {
                0 => return Some(out),
                next => node = self.node(next)?,
            }
        }
        None
    }

    /// Finds one name in a folder, ignoring ASCII case, and follows a hard link.
    pub fn find(&mut self, folder: u32, name: &str) -> Option<Entry> {
        let mut e = self.list(folder)?.into_iter().find(|e| e.name.eq_ignore_ascii_case(name))?;
        if let Some(inode) = e.link {
            // TN1150, "Hard Links": the contents are in iNode<number> in a hidden folder of the root.
            let store = self.list(ROOT)?.into_iter().find(|e| e.name == "\0\0\0\0HFS+ Private Data")?.id;
            let target = alloc::format!("iNode{inode}");
            let real = self.list(store)?.into_iter().find(|e| e.name == target)?;
            (e.data, e.compressed, e.link) = (real.data, real.compressed, None);
        }
        let stored: u64 = e.data.extents.iter().map(|x| x.1 as u64 * self.block).sum();
        (e.dir || !e.compressed && stored >= e.data.size).then_some(e)
    }

    /// `path` uses backslashes, as UEFI does.
    pub fn lookup(&mut self, path: &str) -> Option<Entry> {
        path.split('\\').filter(|p| !p.is_empty()).try_fold(self.root(), |at, name| if at.dir { self.find(at.id, name) } else { None })
    }
}

/// Records of a node. Their offsets are stored backwards from the node's end.
fn records(node: &[u8]) -> Option<Vec<&[u8]>> {
    let at = |i: usize| u16_at(node, node.len().checked_sub(2 * (i + 1))?);
    (0..u16_at(node, 10)? as usize).map(|i| node.get(at(i)? as usize..at(i + 1)? as usize)).collect()
}

/// (parent folder, name in UTF-16)
fn key(r: &[u8]) -> Option<(u32, &[u8])> {
    let len = u16_at(r, 6)? as usize;
    Some((u32_at(r, 2)?, r.get(8..8 + len * 2)?))
}

fn entry(name: &[u8], data: &[u8]) -> Option<Entry> {
    let dir = match u16_at(data, 0)? { 1 => true, 2 => false, _ => return None };
    let name = char::decode_utf16(name.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('\u{fffd}')).collect();
    let id = u32_at(data, 8)?;
    if dir {
        return Some(Entry { name, id, dir, data: Fork::default(), link: None, compressed: false });
    }
    Some(Entry {
        name, id, dir, data: fork(data, 88)?,
        link: if data.get(48..56)? == b"hlnkhfs+" { Some(u32_at(data, 44)?) } else { None },
        compressed: data.get(41)? & 0x20 != 0, // UF_COMPRESSED, sys/stat.h
    })
}
