//! Starts Apple's boot.efi. Experimental: see docs/STATUS.md for how far it gets.
use crate::{apfs::open, info};
use alloc::{format, vec::Vec};
use uefi::{CString16, Handle, Result, Status, boot, guid, runtime::{self, VariableAttributes, VariableVendor}};
use uefi::proto::{BootPolicy, device_path::{DevicePath, build}};

/// gAppleBootVariableGuid in OpenCorePkg.dec.
const APPLE_BOOT: VariableVendor = VariableVendor(guid!("7c436110-ab2a-4bbb-a880-fe41995c9f82"));
/// -v: text instead of the logo. serial=3 and keepsyms=1: kernel messages with names on the serial port.
const BOOT_ARGS: &[u8] = b"-v serial=3 keepsyms=1 debug=0x100\0";

pub fn boot_efi(volume: Handle, path: &str) -> Result {
    // Volatile: nothing is left in the computer's NVRAM after a restart.
    let volatile = VariableAttributes::BOOTSERVICE_ACCESS | VariableAttributes::RUNTIME_ACCESS;
    runtime::set_variable(uefi::cstr16!("boot-args"), &APPLE_BOOT, volatile, BOOT_ARGS)?;

    let name = CString16::try_from(path).map_err(|_| Status::INVALID_PARAMETER)?;
    let mut buf = Vec::new();
    let mut builder = build::DevicePathBuilder::with_vec(&mut buf);
    let parent = open::<DevicePath>(volume)?;
    for node in parent.node_iter() {
        builder = builder.push(&node).map_err(|_| Status::BAD_BUFFER_SIZE)?;
    }
    let full = builder.push(&build::media::FilePath { path_name: &name }).and_then(|b| b.finalize()).map_err(|_| Status::BAD_BUFFER_SIZE)?;
    let image = boot::load_image(boot::image_handle(), boot::LoadImageSource::FromDevicePath { device_path: full, boot_policy: BootPolicy::ExactMatch })?;
    info!("start", "starting {}", format!("{path}"));
    boot::start_image(image)
}
