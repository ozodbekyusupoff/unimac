//! CPUID decoding. Bit positions: Intel SDM vol. 2A, CPUID; AMD APM vol. 3, appendix E.
use crate::report::CpuidLeaf;
use alloc::{string::String, vec::Vec};

/// Leaves worth recording; `true` means the leaf has subleaves to walk.
const LEAVES: &[(u32, bool)] = &[
    (0x0, false), (0x1, false), (0x2, false), (0x4, true), (0x6, false), (0x7, true),
    (0xb, true), (0xd, true), (0x15, false), (0x16, false), (0x1a, false), (0x1f, true),
    (0x4000_0000, false),
    (0x8000_0000, false), (0x8000_0001, false), (0x8000_0002, false), (0x8000_0003, false),
    (0x8000_0004, false), (0x8000_0006, false), (0x8000_0007, false), (0x8000_0008, false),
    (0x8000_001d, true), (0x8000_001e, false),
];

/// (name, leaf, register, bit); registers: 0 eax, 1 ebx, 2 ecx, 3 edx.
const FEATURES: &[(&str, u32, u8, u8)] = &[
    ("sse3", 1, 2, 0), ("ssse3", 1, 2, 9), ("fma", 1, 2, 12), ("sse4_1", 1, 2, 19),
    ("sse4_2", 1, 2, 20), ("popcnt", 1, 2, 23), ("aes", 1, 2, 25), ("xsave", 1, 2, 26),
    ("avx", 1, 2, 28), ("f16c", 1, 2, 29), ("rdrand", 1, 2, 30), ("hypervisor", 1, 2, 31),
    ("bmi1", 7, 1, 3), ("avx2", 7, 1, 5), ("bmi2", 7, 1, 8), ("avx512f", 7, 1, 16),
    ("rdseed", 7, 1, 18), ("hybrid", 7, 3, 15),
    ("lzcnt", 0x8000_0001, 2, 5), ("nx", 0x8000_0001, 3, 20), ("lm", 0x8000_0001, 3, 29),
];

pub fn is_known_feature(name: &str) -> bool {
    FEATURES.iter().any(|f| f.0 == name)
}

/// Collects all interesting leaves. `read(leaf, subleaf)` executes CPUID.
pub fn collect(read: impl Fn(u32, u32) -> [u32; 4]) -> Vec<CpuidLeaf> {
    let max = read(0, 0)[0];
    let max_ext = read(0x8000_0000, 0)[0];
    let hypervisor = read(1, 0)[2] >> 31 == 1;
    let mut out = Vec::new();
    for &(leaf, walk) in LEAVES {
        let present = match leaf >> 28 {
            0 => leaf <= max,
            4 => hypervisor,
            _ => leaf <= max_ext,
        };
        if !present {
            continue;
        }
        for subleaf in 0..if walk { 8 } else { 1 } {
            let [eax, ebx, ecx, edx] = read(leaf, subleaf);
            if subleaf > 0 && eax == 0 && ebx == 0 {
                break;
            }
            out.push(CpuidLeaf { leaf, subleaf, eax, ebx, ecx, edx });
        }
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cpu {
    pub vendor: String,
    pub brand: String,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    pub features: Vec<&'static str>,
}

impl Cpu {
    pub fn decode(leaves: &[CpuidLeaf]) -> Self {
        let regs = |leaf: u32| {
            leaves.iter().find(|l| l.leaf == leaf && l.subleaf == 0)
                .map(|l| [l.eax, l.ebx, l.ecx, l.edx]).unwrap_or_default()
        };
        let text = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect();
            String::from(String::from_utf8_lossy(&bytes).trim())
        };
        let l0 = regs(0);
        let sig = regs(1)[0];
        let base_family = sig >> 8 & 0xf;
        let base_model = sig >> 4 & 0xf;
        let family = if base_family == 0xf { base_family + (sig >> 20 & 0xff) } else { base_family };
        let model = if matches!(base_family, 6 | 0xf) { (sig >> 16 & 0xf) << 4 | base_model } else { base_model };
        let brand: Vec<u32> = (0x8000_0002..=0x8000_0004).flat_map(regs).collect();
        Self {
            vendor: text(&[l0[1], l0[3], l0[2]]),
            brand: text(&brand),
            family,
            model,
            stepping: sig & 0xf,
            features: FEATURES.iter()
                .filter(|(_, leaf, reg, bit)| regs(*leaf)[*reg as usize] >> bit & 1 == 1)
                .map(|f| f.0).collect(),
        }
    }
    pub fn has(&self, feature: &str) -> bool {
        self.features.contains(&feature)
    }
}
