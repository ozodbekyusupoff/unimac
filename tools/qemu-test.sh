#!/usr/bin/env bash
# Creates a drive image with unimac-prep, boots it in QEMU and copies the saved report to target/qemu/out.
# Needs: qemu-system-x86_64, mtools, OVMF (macOS: brew install qemu mtools; Ubuntu: qemu-system-x86 mtools ovmf).
set -euo pipefail
cd "$(dirname "$0")/.."
work=target/qemu; rm -rf "$work"; mkdir -p "$work/out/probes"

for code in /opt/homebrew/share/qemu/edk2-x86_64-code.fd /usr/local/share/qemu/edk2-x86_64-code.fd \
            /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd; do [ -f "$code" ] && break; done
[ -f "$code" ] || { echo "OVMF firmware not found" >&2; exit 1; }

cargo boot
cargo build --release -p unimac-prep
img=$work/usb.img
# Optional macOS image: UNIMAC_IMAGE=target/recovery/BaseSystem.dmg (from unimac-prep download target/recovery).
size=600; image=(); memory=1024
[ -n "${UNIMAC_IMAGE:-}" ] && { size=1600; image=(--image "$UNIMAC_IMAGE"); memory=4096; }
target/release/unimac-prep create --disk-image "$img" --size $size ${image[@]+"${image[@]}"}
part="$img@@1M" # the loader partition starts at 1 MiB

# Optional second disk, for example from tools/make-apfs-test.py.
extra=(); [ -n "${UNIMAC_DISK:-}" ] && extra=(-drive "file=$UNIMAC_DISK,format=raw,if=ide,snapshot=on")

mon=$(mktemp -d)/mon
accel=tcg; [ -w /dev/kvm ] && accel=kvm
qemu-system-x86_64 -machine q35,accel=$accel -cpu max -smp 2 -m $memory -display none -no-reboot \
  -drive if=pflash,format=raw,readonly=on,file="$code" \
  -drive if=none,id=usb,format=raw,file="$img" -device qemu-xhci -device usb-storage,drive=usb,bootindex=0 \
  -audiodev none,id=a -device intel-hda -device hda-duplex,audiodev=a \
  ${extra[@]+"${extra[@]}"} \
  -device usb-kbd -monitor unix:"$mon",server,nowait -serial file:"$work/serial.log" &
pid=$!; trap 'kill $pid 2>/dev/null || true' EXIT

for _ in $(seq "${UNIMAC_SECONDS:-180}"); do
  grep -qa "\[done\]" "$work/serial.log" 2>/dev/null && break
  kill -0 $pid 2>/dev/null || break
  sleep 1
done
# With a macOS disk: choose item 2 of the menu and wait until boot.efi is found.
if [ -n "${UNIMAC_IMAGE:-}${UNIMAC_DISK:-}" ]; then
  sleep 4; echo 'sendkey 2' | nc -w1 -U "$mon" >/dev/null
  for _ in $(seq 120); do grep -qa '\[boot\] found' "$work/serial.log" && break; sleep 1; done
  grep -a '\[boot\] found' "$work/serial.log"
fi
kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
mcopy -s -i "$part" ::/UNIMAC/probes/001 "$work/out/probes" || { cat "$work/serial.log"; exit 1; }
# mtools 4.0.50 adds "_" to the name of a copied directory.
[ -d "$work/out/probes/001" ] || mv "$work/out/probes/001_" "$work/out/probes/001"
mtype -i "$part" ::/UNIMAC/boot.log | tee "$work/out/boot.log"
UNIMAC_REPORTS="$PWD/$work/out/probes" cargo test -q -p unimac-core saved_probes
