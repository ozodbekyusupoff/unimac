# What boot.efi and the kernel need from the loader

Checked 2026-12-12. Two sources:
- **B**: GUIDs and variable names found inside Tahoe 26.5's own `boot.efi` (`/usr/standalone/i386/boot.efi`, 723,512 bytes),
  matched with the names in OpenCorePkg's `OpenCorePkg.dec`. A reference proves that the code *knows* the protocol, not that
  it fails without it.
- **O**: what OpenCorePkg does before starting `boot.efi` (`Library/OcMainLib/OpenCoreUefi.c`, commit 4f7dd31, and related libraries).

"Needed" below is our judgement from those sources. Stage 3 replaces it with results from QEMU.

## 0. Results from QEMU (2026-12-13, Recovery 26.6.2, QEMU 11.1.4 without KVM)
- Without our protocols `boot.efi` starts and stops with NOT_FOUND at its step `EB.G.ICM`.
- With ConsoleControl, OSInfo, DevicePathPropertyDatabase, DataHub, AppleSecureBoot (policy off), UserInterfaceTheme and
  AppleFramebufferInfo (`boot/src/protocols.rs`, installed together, so the minimum is unknown) it hands over to the kernel.
- It also looks for AppleKeyMapAggregator, AppleRtcRam and EDB4A040-6D8A-11EC-8FAD-3E22FB93ADCF, and continues without them.
- The kernel (Darwin 25.6.0) starts its drivers, mounts the RAM disk as root and runs `launchd`, without an SMC.
  Then nothing more happens: the processors go idle, and with `-s` no shell appears. **The cause is not known.**
- AMFI still reports an ACPI name as the model; whether later parts of the kernel see our SMBIOS names is not checked.
- It needs PCLMULQDQ: corecrypto's self-test stops with an invalid instruction otherwise.
- Not seen in QEMU because the emulated processor is a Penryn: MSR 0xE2, power management and time stamp problems of real
  processors. The memory map problems in section 5 depend on the PC's firmware.

## 1. Finding and starting boot.efi
| What | Source | State |
|---|---|---|
| APFS driver from the container | O `OcApfsLib` | Passes in QEMU |
| `boot.efi` path on Preboot, Recovery, plain volumes | O `OcBootManagementLib` | Found on a plain volume in QEMU |
| Reading `BaseSystem.dmg` as a RAM disk with its own device path | O `OcAppleDiskImageLib` | Passes in QEMU |
| Starting an image with the volume's device path and load options | B LoadedImage, DevicePath | Passes in QEMU |

## 2. Protocols named in boot.efi
Standard UEFI, provided by PC firmware: LoadedImage, DevicePath, BlockIo, DiskIo, SimpleFileSystem, GraphicsOutput, SimplePointer.

| Protocol | GUID | On a PC | Plan |
|---|---|---|---|
| DataHub | AE80D021-618E-11D4-BCD7-0080C73C8881 | Usually absent | Needed: processor frequencies, model, serial, board ID |
| DevicePathPropertyDatabase | 91BD12FE-F6C3-44FB-A5B7-5122AB303AE0 | Absent | Needed: device properties such as `AAPL,ig-platform-id` |
| OSInfo | C5C5DA95-7D5C-45E6-B2F1-3FD52BB10077 | Absent | Needed |
| AppleEvent | 33BE0EF1-89C9-4A6D-BB9F-69DC8DD516B9 | Absent | Needed for keyboard and pointer |
| AppleKeyMapAggregator | 5B213447-6E73-4901-A4F1-B864F3B7A172 | Absent | Needed for keyboard and boot keys |
| AppleSmcIo | 17407E5A-AF6C-4EE8-98A8-00210453CDD9 | Absent | Needed, also for FileVault |
| AppleFramebufferInfo | E316E100-0751-4C49-9056-486C7E472903 | Absent | Needed for the early screen |
| AppleImageConversion | 0DFCE9F6-C4E3-45EE-A06A-A8613B98A507 | Absent | Needed for interface pictures |
| UserInterfaceTheme | D5B0AC65-9A2D-4D2A-BBD6-E871A95E0435 | Absent | Needed for the login screen |
| ConsoleControl | F42F7782-012E-4C12-9956-49F94304F721 | Old firmware only | Needed |
| UgaDraw | 982C298B-F4FA-41CB-B838-77AA688FB839 | Old firmware only | Try without |
| AppleSecureBoot | 24B73556-2197-4702-82A8-3E1337DAFBF2 | Absent | Needed even when the policy is "off" (O installs it always) |
| AppleFirmwarePassword | 8FFEEB3A-4C98-4630-803F-740F9567091D | Absent | Try without |
| AppleRtcRam | E121EC07-9C42-45EE-B0B6-FFF8EF03C521 | Absent | Needed for hibernation only |
| AppleDebugLog | DDFA34FB-FE1F-48EA-B213-FB4A4CD57BE3 | Absent | Useful: gives us boot.efi's own messages |
| AppleNetBoot, Apple80211, CoreStorage, AppleHda, VOAudio, BeepGen, LoginWindow events | | Absent | Try without |
| FrameworkMpService | F33261E7-23CB-11D5-BD5C-0080C73C8881 | Old firmware only | Try without |

AppleImg4Verification is installed by O together with AppleSecureBoot. Its GUID was not found in this `boot.efi`.

## 3. NVRAM variables named in boot.efi
Apple vendor GUID 4D1EDE05-38C7-4A6A-9CC6-4BCCA8B38C14, boot GUID 7C436110-AB2A-4BBB-A880-FE41995C9F82.

| Purpose | Variables |
|---|---|
| Boot arguments, protection | `boot-args`, `bootercfg`, `bootercfg-once`, `csr-active-config` |
| Identity | `HardwareModel`, `system-id`, `platform-uuid`, `FirmwareFeatures`, `FirmwareFeaturesMask`, `ExtendedFirmwareFeatures`, `ExtendedFirmwareFeaturesMask` |
| Screen | `UIScale`, `DefaultBackgroundColor`, `SkipLogo`, `boot-gamma`, `DensityThreshold` |
| Installer and recovery | `IASInstallPhaseList`, `IASCurrentInstallPhase`, `recovery-boot-mode`, `internet-recovery-mode`, `RecoveryBootInitiator`, `efi-boot-kernelcache-data` |
| Hibernation | `boot-image`, `boot-image-key`, `boot-signature`, `IOHibernateRTCVariables`, `wake-failure` |
| Secure boot chip | `ApBoardID`, `ApChipID`, `ApECID`, `ApSecurityMode`, `ApProductionStatus`, `CertificateEpoch` and others |
| Panic | `panicmedic`, `panicmedic-panic-count`, `panicmedic-threshold` |

Firmware NVRAM can be too small, read-only after startup, or broken: we need our own runtime storage as a fallback (O `OpenRuntime`).

## 4. Identity and tables
- SMBIOS of a Tahoe Mac with unique generated serial numbers, plus Apple's own types 128, 131, 133 and 134 (O `OcSmbiosLib`).
- The same values in DataHub and NVRAM. A mismatch breaks updates.
- ACPI: working EC and USB power devices, `PLUG` for processor power control, HPET/RTC interrupt fixes, the original tables kept.

## 5. Memory map and firmware faults (O `OcAfterBootCompatLib`)
- `boot.efi` moves runtime memory; on PCs this overwrites firmware code. The move must be avoided or its result corrected.
- Free low memory must fit the kernel and its random offset. If it does not, the offset must be chosen by us.
- The map must be short enough for `boot.efi` and describe runtime regions with the right permissions.
- MMIO regions marked as runtime waste address space and must be unmarked.
- `SetVirtualAddressMap` and write protection of runtime code need handling on many PCs.

## 6. Processor state
- MSR 0xE2 (`PKG_CST_CONFIG_CONTROL`) is often locked on PCs; the kernel writes to it and stops. Patch the kernel if locked.
- Time stamp counters must match on all cores; the frequency must be known (CPUID 15h or DataHub).
- AVX must be enabled in XCR0 before the kernel (O `EnableVectorAcceleration`).
- AMD and Intel 11th gen and newer: processor family and core layout patches.

## 7. Kernel collection
The system volume is sealed, so changes happen in memory when `boot.efi` reads the kernel (O `OcAppleKernelLib`):
1. Catch the read of the boot kernel collection through our file system layer.
2. Add our kexts as new collection entries, link them against the kernel's symbols and its vtables.
3. Apply kernel and kext patches by masked search, never by fixed offsets.
4. Keep the seal and the rest of the collection unchanged.

Our kexts must start with the SMC emulator: the kernel and many drivers stop without SMC keys.
