//! What every UniMac kext shares: kernel log and panic handler.
#![no_std]
use core::{ffi::{CStr, c_char}, panic::PanicInfo};

// XNU: iokit/IOKit/IOLib.h and osfmk/kern/debug.h. Both are printf-like.
unsafe extern "C" {
    fn IOLog(format: *const c_char, ...);
    fn panic(format: *const c_char, ...) -> !;
}

pub fn log(msg: &CStr) {
    // SAFETY: the format has one %s and gets one NUL-terminated string.
    unsafe { IOLog(c"%s\n".as_ptr(), msg.as_ptr()) }
}

#[panic_handler]
fn on_panic(info: &PanicInfo) -> ! {
    let (line, file) = info.location().map_or((0, "?"), |l| (l.line(), l.file()));
    // SAFETY: %.*s takes an int length and a pointer, so the file name needs no NUL.
    unsafe { panic(c"UniMac kext: %.*s:%u".as_ptr(), file.len() as i32, file.as_ptr(), line) }
}
