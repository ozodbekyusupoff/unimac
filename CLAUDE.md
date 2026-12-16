# UniMac

Goal: run the latest macOS **Tahoe 26.x** on ordinary x86-64 PCs with our own loader, SMC emulator, patcher and
drivers. No OpenCore, no Clover, no hand-written config. Tahoe 26 is the last macOS for x86; nothing newer is a goal.

Current stage and blockers: `docs/STATUS.md`. Read it first, update it last.

## Parts
- `core/`: `no_std` library shared by everything: report format, CPUID/SMBIOS/ACPI/APFS parsers, rule engine.
- `boot/`: UEFI loader. `prep/`: Windows/Linux tool (window and CLI), embeds the loader at build time.
- `kexts/`: separate workspace with its own target. `rules/`: hardware rules as data. `probes/`: real reports used as tests.

## Commands
- `cargo test`, `cargo boot`, `tools/qemu-test.sh` (OVMF), `kexts/build.sh` (macOS + Xcode + `rust-src`).
- APFS path: `tools/make-apfs-test.py`, then `UNIMAC_DISK=$PWD/target/apfs-test.img tools/qemu-test.sh`.
- macOS kernel in QEMU: `UNIMAC_IMAGE=target/recovery/BaseSystem.dmg tools/qemu-test.sh`, then `tools/qemu-macos.sh`.
- `cargo test -p unimac-prep -- --ignored` talks to Apple's server.

## Rules
- Project language is English: code, comments, UI, docs.
- Never say "works" about something checked only in QEMU or not at all. Use: "builds", "passes in QEMU",
  "confirmed on hardware X".
- Never invent IDs, offsets, registers or protocol names. Put the source next to the value.
- Apple binaries never enter the repository, CI artifacts or releases. Images come only from Apple's servers.
- Only removable USB drives may be listed for writing. Never internal or system disks.
- Reports hold no serial numbers, UUIDs, MAC addresses or product keys. The repository is public.
- Do not copy code without a compatible licence; record the decision in `docs/DECISIONS.md`.
- No 0.x releases; previews are tags `preview-YYYY-MM-DD`, published by CI. 1.0 only after the criteria in `docs/STATUS.md` are confirmed on real hardware.

## Docs
`docs/DECISIONS.md`, `docs/HARDWARE.md`, `docs/PROBE.md`, `docs/apple-efi-requirements.md`, `docs/research/`.
