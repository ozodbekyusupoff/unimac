# Running the hardware probe

About 10 minutes per PC. It needs a USB drive of 1 GB or more **whose contents will be erased**.
The probe only reads the PC. It writes to the USB drive, never to internal disks.

## 1. Make the drive (Windows)

1. Open the latest green run of *CI* on the repository's *Actions* page and download the artifact `unimac-prep-windows`.
   GitHub asks you to sign in for this.
2. Unpack it and run `unimac-prep.exe`. Windows asks for administrator rights, because only an administrator may write
   to a whole drive. SmartScreen may warn about an unknown publisher: the program is not signed.
3. Choose **No image, hardware probe only**, choose the USB drive, press **Create**, read the drive's name, confirm.
4. Press **Save report…** too. That is the second report, as Windows sees the same PC.

## 2. Start the PC from it

1. If BitLocker is on, save its recovery key first. Then turn off **Secure Boot** in firmware setup.
2. Open the boot menu (usually F8, F11, F12 or Esc) and choose the USB drive.
3. Text appears, then the result. Press **P**, or wait 10 seconds, until you see `[saved] UNIMAC\probes\001`.
4. Wait for `[done]`, then restart and turn Secure Boot back on.

If it hangs, take a photo of the screen. The log on the drive usually still shows the last step.

## 3. Send back

From the USB drive:
- the folder `UNIMAC\probes\001` (a new number appears for each start)
- the file `UNIMAC\boot.log`

Also send the report saved from Windows and the exact PC or motherboard model.

Serial numbers, UUIDs, MAC addresses and the Windows product key are not saved. ACPI tables are, because they are needed
to write patches. Reports are added to the public `probes/` folder only if you agree.
