# Testing on a real PC or laptop

About 20 minutes. It needs a USB drive **whose contents will be erased**: 1 GB or more for the report only, 2 GB or more
with macOS Recovery. Our code writes to the USB drive and never to internal disks.

**Installing macOS is not possible yet.** The goal is a hardware report and, if you want, a photo of where the kernel stops.

## 1. Make the drive and start from it

Follow [README.md](../README.md). Two differences for a tester:
- If the drive is smaller than 2 GB, choose **No image, hardware probe only**.
- In the Windows program also press **Save report…**. That is the second report, as Windows sees the same PC.

In the menu, wait until it says `Report saved on this drive: UNIMAC\probes\001`.
If it hangs, take a photo of the screen. The log on the drive usually still shows the last step.

## 2. Optional: try to start macOS

Choose **Start macOS Tahoe Recovery**. The report is saved first. It passes in QEMU only as far as `docs/STATUS.md` says.
- Keep *Show text while starting* on. Take a photo of the last text, then hold the power button.
- If a macOS window does appear, **never press Initialize, Erase or Partition**: macOS sees the internal Windows disk too.
- Kernel arguments can be changed without a new build: write them in one line to `UNIMAC\boot-args.txt` on the drive.

## 3. Send back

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
