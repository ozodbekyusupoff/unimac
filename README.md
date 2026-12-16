# UniMac

One small Windows program that makes a USB drive. Start any UEFI PC or laptop from that drive, and a menu lets you
check the computer and try to start **macOS Tahoe 26**. No OpenCore, no Clover, no configuration files.

> ### This is a preview. It cannot install macOS yet.
> - **You can:** check whether a PC suits macOS, make the USB drive, save a hardware report.
> - **You can try:** starting the macOS Recovery kernel. In QEMU it starts and then stops before any window appears.
>   On real computers nobody has tried it yet.
> - **You cannot:** install or use macOS. See [docs/STATUS.md](docs/STATUS.md) for what is missing.

## Download

**[Download UniMac for Windows](https://github.com/ozodbekyusupoff/unimac/releases)**: open the newest preview and take
`UniMac-Windows-x64.exe`. It is one file and needs no installation. Windows 10 or 11, 64-bit.

Windows may warn about an unknown publisher, because the program is not signed. Choose *More info*, then *Run anyway*.
It asks for administrator rights, because only an administrator may write to a whole USB drive.

## Make the USB drive

You need a USB drive of 2 GB or more. **Everything on it will be erased.**

1. **Choose a macOS image.** The program downloads Tahoe Recovery from Apple (about 1 GB) and checks Apple's signature.
   It keeps the file in `Downloads\UniMac`, so the next drive needs no download. You can also choose a `BaseSystem.dmg`
   you already have.
2. **Choose the USB drive.** Only removable USB drives are listed, never your internal disks.
3. **Press Create USB drive.**

**Save as .img file…** makes the same drive as a file instead. Write it later with Rufus or balenaEtcher, as often as you
like. The file contains Apple's software, so do not share it.

## Start a computer from it

1. If Windows uses BitLocker or device encryption, save the recovery key first.
2. Turn off **Secure Boot** in the firmware setup.
3. Open the boot menu (usually F8, F11, F12 or Esc while the computer turns on) and choose the USB drive.
4. Choose with the arrow keys and Enter, or press the number:

![The menu on the USB drive](docs/images/menu.png)

| Menu item | What it does |
|---|---|
| Save a hardware report | Writes a report to the USB drive. Happens by itself after 10 seconds |
| Start macOS Tahoe Recovery | Experimental. Expect a hang, a black screen or a restart |
| Start options | Mac model, text while starting, safe mode |
| Show what was found | What is compatible in this computer and what to change in firmware setup |
| Restart, Turn off | Remove the drive to start Windows again |

UniMac itself does not write to internal disks. If a macOS window ever appears, **never press Initialize, Erase or
Partition**: macOS sees the Windows disk too.

## Which computers?

| Computer | Plan |
|---|---|
| Intel 7th to 10th gen with its own graphics, or AMD RX 400 to 6000 | Best chance: full support planned |
| AMD Ryzen or Intel 12th to 14th gen with AMD RX 400 to 6000 | Full support planned, needs kernel patches |
| Only an NVIDIA card | Tahoe has no NVIDIA driver: no graphics acceleration |
| No AVX2 processor instructions, or no UEFI | Not planned soon, or not possible |

These are plans, not results. Details: [docs/HARDWARE.md](docs/HARDWARE.md).

## Help by testing

[docs/PROBE.md](docs/PROBE.md) explains what to send back. Reports contain no serial numbers, MAC addresses or Windows keys.

## For developers

Rust 1.100 or newer.

```
cargo test                             # rules, parsers, drive writer
cargo boot                             # the loader; build it before the program, which embeds it
cargo build -p unimac-prep --release   # the Windows/Linux program
tools/qemu-test.sh                     # drive, loader and report in QEMU
tools/qemu-macos.sh                    # the macOS kernel in QEMU, see the comment in the file
kexts/build.sh                         # macOS with Xcode only
```

`core/` is the shared library, `boot/` the loader, `prep/` the program, `rules/` the hardware rules, `kexts/` future
drivers. Decisions are in [docs/DECISIONS.md](docs/DECISIONS.md).

## Legal

Apple's licence allows macOS to run **only on Apple computers**. UniMac is for research and personal use, and you are
responsible for how you use it. This repository and its releases contain no Apple software; the program downloads images
from Apple's own servers. UniMac is not affiliated with Apple.

UniMac's own code is under the [BSD 3-Clause licence](LICENSE).
