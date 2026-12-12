//! Probe report: the one format written by the loader and by the preparation tool.
//!
//! Reports are committed to a public repository, so they never contain serial numbers,
//! UUIDs, MAC addresses or the Windows product key. Keep it that way when adding fields.
use alloc::{string::String, vec::Vec};
use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub format: u32,
    /// "unimac-boot" or "unimac-prep".
    pub source: String,
    pub firmware: Firmware,
    /// Raw CPUID leaves; everything about the processor is derived from them (see `cpuid`).
    pub cpuid: Vec<CpuidLeaf>,
    pub memory_mib: u64,
    #[serde(default)]
    pub board: Board,
    #[serde(default)]
    pub pci: Vec<PciDevice>,
    #[serde(default)]
    pub usb: Vec<UsbDevice>,
    #[serde(default)]
    pub codecs: Vec<HdaCodec>,
    #[serde(default)]
    pub displays: Vec<Display>,
    #[serde(default)]
    pub acpi: Vec<AcpiTable>,
    #[serde(default)]
    pub memory_map: Vec<MemoryRegion>,
    /// Anything that could not be read, in plain words.
    #[serde(default)]
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Firmware {
    pub uefi: bool,
    pub vendor: String,
    pub revision: String,
    /// `None` when the state could not be read.
    pub secure_boot: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuidLeaf {
    pub leaf: u32,
    pub subleaf: u32,
    pub eax: u32,
    pub ebx: u32,
    pub ecx: u32,
    pub edx: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub system_vendor: String,
    pub system_product: String,
    pub board_vendor: String,
    pub board_product: String,
    pub bios_version: String,
    pub bios_date: String,
    /// SMBIOS type 3 chassis type.
    pub chassis: u8,
}

impl Board {
    /// SMBIOS 7.4.1: portable, laptop, notebook, sub notebook, tablet, convertible, detachable.
    pub fn is_laptop(&self) -> bool {
        matches!(self.chassis, 8 | 9 | 10 | 14 | 30 | 31 | 32)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PciDevice {
    /// "0000:00:02.0"; empty when the source does not know the address.
    #[serde(default)]
    pub address: String,
    pub vendor: u16,
    pub device: u16,
    #[serde(default)]
    pub subsystem_vendor: u16,
    #[serde(default)]
    pub subsystem: u16,
    /// Base class, subclass, programming interface: 0x030000.
    pub class: u32,
    #[serde(default)]
    pub revision: u8,
    /// Name given by the operating system, if any.
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsbDevice {
    pub vendor: u16,
    pub product: u16,
    /// Interface class, subclass, protocol: 0xe00101 is Bluetooth.
    pub class: u32,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HdaCodec {
    pub vendor: u16,
    pub device: u16,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub pixel_format: String,
    pub framebuffer: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AcpiTable {
    pub signature: String,
    pub oem_id: String,
    pub oem_table_id: String,
    pub revision: u8,
    pub length: u32,
    pub checksum_ok: bool,
    /// Dump file next to the report; `None` when the table was withheld for privacy.
    pub file: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryRegion {
    pub kind: u32,
    pub start: u64,
    pub pages: u64,
    pub attributes: u64,
}

#[derive(Debug)]
pub enum ReportError {
    Json(serde_json::Error),
    Format(u32),
}

impl core::fmt::Display for ReportError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "not a UniMac report: {e}"),
            Self::Format(n) => write!(f, "report format {n} is not supported, expected {FORMAT}"),
        }
    }
}
impl core::error::Error for ReportError {}

impl Report {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report has only string keys")
    }
    pub fn from_json(text: &str) -> Result<Self, ReportError> {
        let r: Self = serde_json::from_str(text).map_err(ReportError::Json)?;
        if r.format != FORMAT {
            return Err(ReportError::Format(r.format));
        }
        Ok(r)
    }
    pub fn cpu(&self) -> crate::cpuid::Cpu {
        crate::cpuid::Cpu::decode(&self.cpuid)
    }
}
