**Preview for testers. It cannot install macOS yet.**

Download **`UniMac-Windows-x64.exe`** below and run it. It is one file for Windows 10 and 11 (64-bit), no installation.

### What it does
- Checks this computer and says how well it suits macOS Tahoe.
- Downloads Tahoe Recovery from Apple once, checks Apple's signature, and reuses the saved file after that.
- Makes the USB drive, or saves it as an `.img` file.
- The drive shows a menu: save a hardware report, try to start macOS Recovery, start options, hardware details.

### What has been checked
- The drive, the menu and the report pass in QEMU.
- The Tahoe 26.6.2 Recovery kernel starts in QEMU, then stops before a window appears.
- **Nothing is confirmed on a real computer yet.** Starting macOS there may hang or restart the computer.

### Before you start
- The USB drive will be erased.
- Save your BitLocker key, then turn off Secure Boot.
- The program is not signed, so Windows may warn about an unknown publisher.

[Instructions](https://github.com/ozodbekyusupoff/unimac#readme) · [How to send a test report](https://github.com/ozodbekyusupoff/unimac/blob/main/docs/PROBE.md)
