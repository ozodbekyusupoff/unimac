# Hardware

These are **plans**, not results. Nothing is confirmed on a real PC yet; confirmed PCs will be listed at the end.

## Levels

| Level | Hardware | Goal |
|---|---|---|
| A | Intel 7th–10th gen with its own graphics or AMD RX 400–6000 | Everything, with graphics acceleration |
| B | AMD Ryzen, Intel 12th–14th gen, with AMD RX 400–6000 | Everything; the kernel needs patches |
| C | Intel 4th–6th gen with its own graphics | First without acceleration, later with drivers taken from an older macOS |
| D | NVIDIA GTX 10xx/16xx and RTX; Intel 11th–14th gen graphics; AMD RX 7000/9000 | First without acceleration, later a separate driver track |
| E | Intel 3rd gen (no AVX2) | Lowest priority |

The exact chips are in `rules/`. Differences from the first plan, found in macOS 26.5:
- "RX 6000" is not complete: some chips, such as the RX 6700 family, have no entry in Apple's drivers, so they are level D.
- Intel 4th–6th gen processors with a supported AMD card are level A, because only their graphics driver is missing.

## Laptops

Laptops follow the same levels. What differs is handled by rules marked `laptop` in `rules/`:
- A laptop with an NVIDIA chip uses the processor's Intel graphics for its own screen. The NVIDIA chip stays unused, and
  ports wired to it stay dark.
- Keyboard, touchpad, brightness keys, battery level, sleep and Wi-Fi each need a driver or a patch that does not exist
  yet. Until then: USB keyboard and mouse, USB or supported wired network.

First test laptop: Acer Aspire 7 A715-75G (Core i5-10300H, UHD 630, GTX 1650, 16 GB). By its processor it is level A.
Its sound, network and touchpad chips are unknown until its report arrives.

## Minimum requirements

| Requirement | Source |
|---|---|
| 64-bit processor with AVX2 | CryptexFixup README: system libraries need AVX2 since macOS 13 |
| UEFI firmware | Our loader is a UEFI application |
| 8 GB of memory | Apple states no number. 8 GB is the least memory of any Intel Mac that gets Tahoe |
| USB drive of 2 GB or more | Recovery image is 0.96 GB, the loader partition 0.5 GB |
| Wired Internet | Recovery downloads the system during installation |

## NVIDIA, honestly

Tahoe contains no NVIDIA driver. Until one is written, a PC with only an NVIDIA card will draw the desktop with the
processor: **slow, no transparency effects, no games, no video acceleration**. A Metal driver means writing from nothing what
Apple and AMD teams maintain for years; it may never be finished. An AMD RX 400–6000 card, or the processor's
own Intel graphics (7th–10th gen), avoids the problem.

## Other devices (from macOS 26.5)

| Device | State in Tahoe |
|---|---|
| Analog sound | `AppleHDA` was removed. Needs our driver (stage 6) |
| HDMI/DisplayPort sound, AMD | Driver present |
| Realtek 2.5 Gbit Ethernet (8124–8127) | Driver present, behaviour on a PC unknown |
| Other Intel and Realtek Ethernet | No driver (stage 7) |
| NVMe, SATA in AHCI mode | Driver present |
| Intel RST/VMD storage | No driver. Switch to AHCI in firmware setup |
| Intel and Broadcom Wi-Fi, Bluetooth | No usable driver (stage 9) |

## Confirmed PCs

None yet.
