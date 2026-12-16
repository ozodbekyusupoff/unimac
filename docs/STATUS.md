# Status

Updated 2026-12-16. Words used here: **builds**, **passes in QEMU**, **confirmed on hardware X**.
Nothing is confirmed on real hardware yet.

## Stages

| Stage | State |
|---|---|
| 0 Skeleton, CI, QEMU | Done: loader, tool and a skeleton kext build; QEMU test passes |
| 1 Hardware probe and the menu on the drive | Passes in QEMU. **Waiting for the report from the Acer Aspire 7 A715-75G** |
| 2 Window tool | Check, download once, reuse the saved image or a chosen `BaseSystem.dmg`, signature check, drive creation and `.img` files are written. Tests pass on disk images. **Not tried on Windows or a real USB drive** |
| 3 First boot in QEMU | Passes in QEMU: `boot.efi`, the Tahoe 26.6.2 kernel, the Recovery disk as root, `launchd`. **It stops there**: no shell, no Recovery window. Kernel patches, SMC and kext injection do not exist |
| 4 Level A hardware | Not started, needs stage 3 |
| 5 Automatic rules | Rule engine is used by the tool and the probe; patches and kexts are not selected yet |
| 6–11, NVIDIA track | Not started |

## Missing from stage 2
- Only the signed Recovery image (`BaseSystem.dmg`) is accepted. Full installers (`InstallAssistant.pkg`, `.iso`) are not.
- The tool does not check that an image given as a file is really Tahoe.
- A saved image is never replaced by a newer one; delete the file to download again.

## Blocked
| What | By whom |
|---|---|
| Probe report and a photo of the kernel messages from the Acer laptop | Tester, see `docs/PROBE.md` |
| Fast stage 3 work: x86 host with KVM. The development Mac is ARM, so QEMU there emulates every instruction | Tester: WSL2 on one PC, or a Linux PC |

## Next steps
1. Find what `launchd` waits for in QEMU, then reach the Recovery window.
2. Read the Acer's report; handle what stops its kernel (likely MSR 0xE2 first, see `docs/apple-efi-requirements.md`).
3. Put UniSMC into the kernel collection in memory.

## What 1.0 means
All of this is confirmed on real hardware, not in QEMU: a drive made by one button on Windows; the PC starts from
it without editing any file; Tahoe installs and starts from the internal disk with graphics acceleration on level A;
sound, Ethernet, USB, sleep and an update to the next 26.x work; levels B–E behave as `docs/HARDWARE.md` says.
