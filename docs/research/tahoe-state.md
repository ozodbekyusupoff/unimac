# State of Tahoe on PCs

Checked 2026-12-13. Check again before every stage.

## Versions
- Latest Tahoe is **26.7.3** (2026-11-09). Before it: 26.7.2 (10-26), 26.7.1 (09-28), 26.7 (09-14). Source: Apple security releases.
- Newer macOS versions exist (27.2.1) but only for Apple Silicon.
- Intel Macs that get Tahoe: MacBook Pro 16" 2019, MacBook Pro 13" 2020 with four ports, iMac 27" 2020, Mac Pro 2019. Source: Apple support.

## Getting the image
- `POST http://osrecovery.apple.com/InstallationPayload/RecoveryImage` with a Mac board ID returns an image and a signed
  chunk list. Protocol: `macrecovery.py` in OpenCorePkg. Asked on 2026-12-12 for the latest system: product 140-93589,
  960,530,321 bytes, 92 chunks. The whole image was downloaded on 2026-12-13 and its signature is valid.
- It contains **26.6.2 (25G83)**, not the newest 26.7.3. The volume is HFS+, zlib-compressed, 2,668,358,144 bytes unpacked.
- `PlatformSupport.plist` lists the boards of the four Macs above and `VMM-x86_64`.

## What is inside
Read from `Info.plist` files of macOS 26.5 (25F71) on an **Apple Silicon** Mac. These files are shared between
architectures. The graphics and Ethernet rows were confirmed on 2026-12-13 in the x86 kernel collections of the Recovery
image; HDMI sound identifiers were not found there, so that row still rests on 26.5. USB Ethernet drivers (CDC ECM/NCM,
ASIX, Realtek 8153) are present.

| Area | Present | Absent |
|---|---|---|
| AMD graphics | X4000, X5000, X6000 families | RX 7000/9000, part of RX 6000 |
| Intel graphics | 7th gen (KBL), 8th–10th gen (CFL), Ice Lake (ICL) | 4th–6th gen (HSW, BDW, SKL), 11th gen and newer |
| NVIDIA | | everything |
| Sound | HDMI/DP (`AppleGFXHDA`) | analog (`AppleHDA`) |
| Ethernet | Realtek 8124–8127, Aquantia, Broadcom 57xx | Realtek 8111, Intel I2xx |
| Storage, USB | NVMe, AHCI, xHCI | Intel RST/VMD |

Kext binaries are only inside kernel collections, so our kexts must be added to the collection in memory.

## Known problems (Dortania Tahoe page, updated 2026-03-15; OpenCorePkg changelog)
- Analog sound needs a replacement for AppleHDA.
- Updates need the kernel to hide the virtual machine check (`revpatch=sbvmm` in RestrictEvents).
- Kext injection and the USB port limit patch needed Tahoe-specific fixes in OpenCorePkg, up to 1.0.7.
- AMD cards have a connector problem with WhateverGreen. Intel Bluetooth needs `-ibtcompatbeta`.
- The SMBIOS model we present must be one of the four Macs above, or updates will not be offered.
