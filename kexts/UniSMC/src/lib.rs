//! SMC emulator. Skeleton: it only proves that Rust code starts inside a kext.
#![no_std]

#[unsafe(no_mangle)]
pub extern "C" fn unismc_start() -> bool {
    iokit_rs::log(c"UniSMC: started, SMC emulation is not implemented yet");
    true
}
