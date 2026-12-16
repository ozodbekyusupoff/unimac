#!/usr/bin/env bash
# Starts macOS Recovery in QEMU, from the drive that this command makes first:
#   UNIMAC_IMAGE=target/recovery/BaseSystem.dmg tools/qemu-test.sh
# Usage: tools/qemu-macos.sh [seconds]. Results: target/qemu/macos.log (kernel messages) and target/qemu/macos.ppm (screen).
set -euo pipefail
cd "$(dirname "$0")/.."
work=target/qemu; export MTOOLS_SKIP_CHECK=1
for code in /opt/homebrew/share/qemu/edk2-x86_64-code.fd /usr/local/share/qemu/edk2-x86_64-code.fd \
            /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd; do [ -f "$code" ] && break; done
cargo boot
mcopy -o -i "$work/usb.img@@1M" target/x86_64-unknown-uefi/release/unimac-boot.efi ::/EFI/BOOT/BOOTX64.EFI
# serial=3 moves the kernel's messages from the screen to the serial port.
echo '-v serial=3 keepsyms=1 debug=0x100' | mcopy -o -i "$work/usb.img@@1M" - ::/UNIMAC/boot-args.txt

# Without KVM the kernel cannot learn the clock of newer processor models and stops with a divide error, hence Penryn
# plus the instructions that Tahoe uses. -nodefaults: the kernel retries an empty CD drive for ever.
mon=$(mktemp -d)/mon; rm -f $work/macos.*
qemu-system-x86_64 -machine q35 -nodefaults -vga std -accel tcg,thread=multi,tb-size=1024 -smp 2 -m 6144 -display none -no-reboot \
  -cpu Penryn,vendor=GenuineIntel,+ssse3,+sse4.1,+sse4.2,+popcnt,+avx,+avx2,+aes,+pclmulqdq,+xsave,+xsaveopt,+bmi1,+bmi2,+fma,+movbe,+rdrand,+f16c \
  -drive if=pflash,format=raw,readonly=on,file="$code" \
  -drive if=none,id=usb,format=raw,file=$work/usb.img,snapshot=on -device qemu-xhci -device usb-storage,drive=usb,bootindex=0 -device usb-kbd \
  -monitor unix:"$mon",server,nowait -serial file:$work/macos.log &
pid=$!; trap 'kill $pid 2>/dev/null || true' EXIT
for _ in $(seq 120); do grep -qa '\[done\]' $work/macos.log 2>/dev/null && break; sleep 1; done
sleep 4; echo 'sendkey 2' | nc -w1 -U "$mon" >/dev/null
for _ in $(seq "${1:-240}"); do kill -0 $pid 2>/dev/null || break; sleep 1; done
echo "screendump $work/macos.ppm" | nc -w2 -U "$mon" >/dev/null || true
grep -aE 'Darwin Kernel Version|BSD root|launchd|^panic' $work/macos.log
