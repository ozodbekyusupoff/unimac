# Testing on a real PC or laptop

About 20 minutes. It needs a USB drive **whose contents will be erased**: 1 GB or more for the report only, 2 GB or more
with macOS Recovery. Our code writes to the USB drive and never to internal disks.

**Installing macOS is not possible yet.** The goal is a hardware report and, if you want, a photo of where the kernel stops.

## 1. Make the drive (Windows)

1. Open the latest green run of *CI* on the repository's *Actions* page and download the artifact `unimac-prep-windows`.
   GitHub asks you to sign in for this.
2. Unpack it and run `unimac-prep.exe`. Windows asks for administrator rights, because only an administrator may write
   to a whole drive. SmartScreen may warn about an unknown publisher: the program is not signed.
3. Choose the image:
   - **Download Tahoe Recovery from Apple**: downloaded from Apple once (0.96 GB) into `Downloads\UniMac` and reused after that, also offline.
     **Download only** fetches it without a drive.
   - **Use a BaseSystem.dmg file**: a saved copy, for example from another USB drive. `BaseSystem.chunklist` must be next to it.
   - **No image, hardware probe only**: for a small drive.
4. Choose the USB drive, press **Create**, read the drive's name, confirm.
5. Press **Save report…** too. That is the second report, as Windows sees the same PC.

## 2. Start the PC from it

1. If BitLocker or device encryption is on, save its recovery key first. Then turn off **Secure Boot** in firmware setup.
2. Open the boot menu (usually F8, F11, F12 or Esc) and choose the USB drive.
3. Text appears, then the result. Press **P**, or wait 10 seconds, until you see `[saved] UNIMAC\probes\001`. **Esc**
   restarts without saving.
4. Wait for `[done]`. The drive now holds the report. Any key except B restarts the PC.

If it hangs, take a photo of the screen. The log on the drive usually still shows the last step.

## 3. Optional: try to start macOS

Press **B** after `[done]`. It passes in QEMU only as far as `docs/STATUS.md` says; on a real PC expect a hang, a black
screen or a restart.
- Take a photo of the last text on the screen, then hold the power button.
- If a macOS window does appear, **never press Initialize, Erase or Partition**: macOS sees the internal Windows disk too.
- Kernel arguments can be changed without a new build: write them in one line to `UNIMAC\boot-args.txt` on the drive.

## 4. Send back

From the USB drive:
- the folder `UNIMAC\probes\001` (a new number appears for each start)
- the file `UNIMAC\boot.log`

Also send the report saved from Windows, the photo, and the exact PC, laptop or motherboard model.

Serial numbers, UUIDs, MAC addresses and the Windows product key are not saved. ACPI tables are, because they are needed
to write patches. Reports are added to the public `probes/` folder only if you agree.

## Laptops
- Acer: F2 opens setup. F12 opens the boot menu after it is enabled in setup. On many models Secure Boot can be changed
  only after setting a supervisor password; remove the password afterwards. Not checked on the A715-75G.
- Use the built-in screen. An HDMI port wired to an NVIDIA chip may stay dark.
- Connect the charger and have a USB mouse and keyboard ready.
