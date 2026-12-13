# UniMac

A loader and a USB drive tool that aim to run **macOS Tahoe 26.x** on ordinary x86-64 PCs, without
OpenCore or Clover.

> **It cannot install macOS yet.** The current build checks a PC, makes a USB drive and saves a hardware report.
> In QEMU it also starts the Tahoe Recovery kernel, but not yet the Recovery window; on a real PC this has not
> been tried. There is no release. See [docs/STATUS.md](docs/STATUS.md).

## What exists

| Part | What it does | Checked |
|---|---|---|
| `unimac-prep` | Window and command line: checks this PC, downloads Tahoe Recovery from Apple once or takes a saved image, verifies Apple's signature, writes the USB drive | Tests pass; drive images boot in QEMU. Not yet run on a Windows PC by hand |
| `unimac-boot` | UEFI application: saves a hardware report, unpacks the Recovery image, starts `boot.efi` and the kernel | Passes in QEMU |
| `kexts/UniSMC` | Skeleton of the SMC emulator, Rust code behind a small C++ layer | Builds; never loaded by a kernel |
| `rules/` | Data that says which hardware is supported and why | Tests pass |

Nothing has been confirmed on real hardware so far.

## Try the hardware probe

[docs/PROBE.md](docs/PROBE.md) explains how to make the drive, start a PC from it and send the report.
It does not write to the PC's internal disks.

## What you will always do by hand

Turn off Secure Boot, switch Intel RST/VMD storage to AHCI, and choose the USB drive in the boot menu.
Software cannot do these for you.

## Build

Rust 1.100 or newer.

```
cargo test                  # rules, parsers, drive writer
cargo boot                  # target/x86_64-unknown-uefi/release/unimac-boot.efi
cargo build -p unimac-prep --release     # needs the loader from the previous step
tools/qemu-test.sh          # drive, loader and report in QEMU
tools/qemu-macos.sh         # the macOS kernel in QEMU, see the comment in the file
kexts/build.sh              # macOS with Xcode only
```

## Legal

Apple's licence allows macOS to run **only on Apple computers**. UniMac is for research and personal
use, and you are responsible for how you use it. This repository contains no Apple software; the tool
downloads images from Apple's own servers. UniMac is not affiliated with Apple.

UniMac's own code is under the [BSD 3-Clause licence](LICENSE).
