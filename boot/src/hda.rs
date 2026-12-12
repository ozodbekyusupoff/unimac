//! Reads codec IDs from an Intel HD Audio controller.
//! Registers: Intel High Definition Audio Specification 1.0a, 3.3 and 3.4.3 (Immediate Command).
use alloc::{string::String, vec::Vec};
use core::time::Duration;
use uefi::{Result, boot, proto::pci::{PciIoAddress, root_bridge::PciRootBridgeIo}};
use unimac_core::report::HdaCodec;

const GCTL: u64 = 0x08;
const STATESTS: u64 = 0x0e;
const ICOI: u64 = 0x60;
const ICII: u64 = 0x64;
const ICIS: u64 = 0x68;
const GET_PARAMETER: u32 = 0xf00; // verb, 7.3.3.1; parameter 0 is vendor and device ID

const PCI_COMMAND: u8 = 0x04;
const PCI_MEMORY_SPACE: u16 = 1 << 1;
const PCI_BAR0: u8 = 0x10;

fn wait(mut ready: impl FnMut() -> Result<bool>) -> Result<bool> {
    for _ in 0..1000 {
        if ready()? {
            return Ok(true);
        }
        boot::stall(Duration::from_micros(20));
    }
    Ok(false)
}

/// `Ok(None)` means the controller did not answer.
pub fn codecs(rb: &mut PciRootBridgeIo, dev: PciIoAddress) -> Result<Option<Vec<HdaCodec>>> {
    let low: u32 = rb.pci().read_one(dev.with_register(PCI_BAR0))?;
    let high: u32 = if low & 0b110 == 0b100 { rb.pci().read_one(dev.with_register(PCI_BAR0 + 4))? } else { 0 };
    let bar = (high as u64) << 32 | (low & !0xf) as u64;
    if bar == 0 || low & 1 != 0 || low == u32::MAX {
        return Ok(None);
    }
    let command: u16 = rb.pci().read_one(dev.with_register(PCI_COMMAND))?;
    rb.pci().write_one(dev.with_register(PCI_COMMAND), command | PCI_MEMORY_SPACE)?;
    let found = query(rb, bar);
    rb.pci().write_one(dev.with_register(PCI_COMMAND), command)?;
    found
}

fn query(rb: &mut PciRootBridgeIo, bar: u64) -> Result<Option<Vec<HdaCodec>>> {
    let gctl: u32 = rb.memory().read_one(bar + GCTL)?;
    if gctl == u32::MAX {
        return Ok(None);
    }
    // Codecs announce themselves in STATESTS only when the link leaves reset, so force one.
    rb.memory().write_one(bar + GCTL, gctl & !1)?;
    if !wait(|| Ok(rb.memory().read_one::<u32>(bar + GCTL)? & 1 == 0))? {
        return Ok(None);
    }
    boot::stall(Duration::from_millis(1));
    rb.memory().write_one(bar + GCTL, gctl | 1)?;
    if !wait(|| Ok(rb.memory().read_one::<u32>(bar + GCTL)? & 1 == 1))? {
        return Ok(None);
    }
    boot::stall(Duration::from_millis(2)); // 4.3: at least 521 us for codec enumeration

    let present: u16 = rb.memory().read_one(bar + STATESTS)?;
    let mut out = Vec::new();
    for address in (0..15u32).filter(|a| present >> a & 1 == 1) {
        if !wait(|| Ok(rb.memory().read_one::<u16>(bar + ICIS)? & 1 == 0))? {
            return Ok(None);
        }
        rb.memory().write_one(bar + ICIS, 0b10u16)?; // clear "result valid"
        rb.memory().write_one(bar + ICOI, address << 28 | GET_PARAMETER << 8)?;
        rb.memory().write_one(bar + ICIS, 0b01u16)?; // send
        if !wait(|| Ok(rb.memory().read_one::<u16>(bar + ICIS)? & 0b11 == 0b10))? {
            return Ok(None);
        }
        let id: u32 = rb.memory().read_one(bar + ICII)?;
        out.push(HdaCodec { vendor: (id >> 16) as u16, device: id as u16, name: String::new() });
    }
    Ok(Some(out))
}
