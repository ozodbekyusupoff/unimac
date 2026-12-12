# Status

Updated 2026-12-12. Words used here: **builds**, **passes in QEMU**, **confirmed on hardware X**.
Nothing is confirmed on real hardware yet.

## Stages

| Stage | State |
|---|---|
| 0 Skeleton, CI, QEMU | Done: loader, tool and a skeleton kext build; QEMU test passes |
| 1 Hardware probe | Passes in QEMU. **Waiting for reports from the two test PCs** |
| 2 Window tool | Check, download, signature check and drive creation are written. Tests pass on disk images. **Not tried on Windows or a real USB drive** |
| 3 First boot in QEMU | Started: Apple's APFS driver starts and `boot.efi` is found (passes in QEMU). Next: start `boot.efi` |
| 4 Level A hardware | Not started, needs stage 3 |
| 5 Automatic rules | Rule engine is used by the tool and the probe; patches and kexts are not selected yet |
| 6–11, NVIDIA track | Not started |

## Missing from stage 2
- Only the signed Recovery image (`BaseSystem.dmg`) is accepted. Full installers (`InstallAssistant.pkg`, `.iso`) are not.
- The tool does not check that an image given as a file is really Tahoe.
- No inventory of the kexts inside an image. `docs/research/tahoe-state.md` used an Apple Silicon system instead.

## Blocked
| What | By whom |
|---|---|
| Probe reports from the Intel 7th–10th gen PC and the GTX 10xx/16xx PC | Tester, see `docs/PROBE.md` |
| Fast stage 3 work: x86 host with KVM. The development Mac is ARM, so QEMU there emulates every instruction | Tester: WSL2 on one PC, or a Linux PC |
| Full 0.96 GB Recovery image for stage 3 | Download from Apple; nothing technical blocks it |

## Next steps
1. Read the signed Recovery image: DMG blocks, then the kernel collection, then a real kext inventory.
2. Publish the protocols from `docs/apple-efi-requirements.md` and start `boot.efi` in QEMU.
3. Put UniSMC into the kernel collection in memory.

## What 1.0 means
All of this is confirmed on real hardware, not in QEMU: a drive made by one button on Windows; the PC starts from
it without editing any file; Tahoe installs and starts from the internal disk with graphics acceleration on level A;
sound, Ethernet, USB, sleep and an update to the next 26.x work; levels B–E behave as `docs/HARDWARE.md` says.
