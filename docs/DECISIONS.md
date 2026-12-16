# Decisions

Newest last. Each entry says what was chosen and why.

## Language and licence
1. **The whole project is in English.** Tester's request, 2026-12-12.
2. **BSD 3-Clause for our code.** Same licence as OpenCorePkg and Lilu, so knowledge and, with attribution, code can
   move between them. No third-party code has been copied so far; OpenCorePkg was read as a reference.
3. **itlwm is GPL-2.0.** Its code must not be copied into this repository. NootedRed and NootRX use their own licence:
   read it again before looking at their code for a driver.

## Not in Rust
4. **C++ in `kexts/*/shim.cpp`.** IOKit finds drivers through C++ classes and metaclasses. The shim only forwards to Rust.
5. **Bash and Python in `tools/` and `kexts/build.sh`.** They only call other programs or build test data.

## Kexts
6. **Own target `x86_64-unimac-kext.json` with `-Zbuild-std`.** The stock `x86_64-apple-darwin` core library uses the
   red zone and SSE; interrupts overwrite the first, and using the second corrupts user programs' state. `RUSTC_BOOTSTRAP`
   keeps the stable compiler; a Rust update can break this build. The build fails if SSE registers appear.
7. **Own `kmod_info`.** Xcode 26.6 has no `libkmod.a`.

## Loader and reports
8. **Reports keep raw CPUID leaves.** Names and features are derived in `core`, so old reports stay useful.
9. **Reports leave out serial numbers, UUIDs, MAC addresses and MSDM/SLIC contents.** Reports go to a public repository.
10. **The report is written before Apple's APFS driver starts**, so a hang there cannot lose it.
11. **Apple's own APFS driver from the container is used**, not our own reader: it always matches the installed macOS.
    Its signature is not checked yet (marked `shortcut:` in `boot/src/apfs.rs`).

## Rules
12. **The first matching rule of a component wins.** Simple to read in order; no scores.
13. **Total level = the worst of processor and best graphics card.** One usable card is enough. `Unsupported` always blocks.
14. **The label is "Compatible", not "Works"**, until a PC confirms it.

## Window tool
15. **Download without TLS.** Apple's recovery service answers over HTTP, and every 10 MiB is checked against a list signed
    with Apple's RSA key. That protects the image better than TLS alone and avoids a TLS library.
16. **The partition table is written last and wiped after a failure or cancel**, so a half-written drive is visibly empty.
17. **The loader partition has type "Basic data", not "EFI System".** Windows then gives it a letter and the tester can
    copy reports. Firmware starts `\EFI\BOOT\BOOTX64.EFI` from removable drives by FAT32; **confirm this on both PCs**.
18. **Only drives that are USB, removable and not the system disk are listed.** Some USB SSDs report themselves as fixed
    and will not appear. Losing an internal disk is worse.

## Releases
19. **No 0.x releases.** Version stays 0.0.0 until 1.0. Tester's request, 2026-12-12.

## Image and first start of macOS
20. **The downloaded image is kept in `Downloads/UniMac`** and reused without the network after its signature is checked.
    The same two files on any drive can be chosen by hand. Tester's request, 2026-12-13.
21. **`BaseSystem.dmg` is kept compressed in memory and unpacked by our own code** (`core/src/udif.rs`) when read. It is published as a RAM disk with the
    layout of Apple's RAM disk driver, because the kernel reads the same memory again as its root disk. It needs about
    1 GB for the image, so 4 GB of memory is the practical minimum.
22. **Own small HFS+ reader** (`core/src/hfsplus.rs`). The Recovery image is HFS+, not APFS, and PC firmware cannot read it.
23. **`boot-args` is written as a volatile variable.** Nothing of ours stays in the PC's NVRAM after a restart.
    macOS itself may write variables there.
24. **macOS starts only when chosen in the menu**, after the report is saved. Nothing but the report happens by itself.
25. **SMBIOS is the PC's own table with the Mac's names**, not a new one: memory and processor entries stay true. Laptops
    become MacBookPro16,1 and everything else iMac20,1. Serial numbers become "0" until we generate unique ones.
26. **No `serial=3` by default.** It moves kernel messages from the screen to the serial port, and laptops have only the
    screen. `UNIMAC\boot-args.txt` on the drive replaces the arguments.

## Menu and previews
27. **The drive shows a text menu** (`boot/src/menu.rs`) through the firmware's own console, so it needs no graphics or
    mouse driver and looks the same on every PC. Tester's request, 2026-12-16.
28. **`.img` files leave out the report of the computer that made them**, because they are meant for any computer.
29. **Previews are named by date (`preview-2026-12-16`) and marked as pre-releases.** Tester asked for a release on
    2026-12-16; rule 19 stays: no 0.x, and 1.0 only after the hardware criteria.
