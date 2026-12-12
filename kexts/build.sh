#!/usr/bin/env bash
# Builds every kext into target/kexts. Runs on macOS with Xcode and the rust-src component.
set -euo pipefail
cd "$(dirname "$0")"
out=$PWD/../target/kexts; sdk=$(xcrun --sdk macosx --show-sdk-path)
headers=$sdk/System/Library/Frameworks/Kernel.framework/Headers

# The prebuilt core library uses the red zone, which interrupts overwrite in the kernel, so core is
# rebuilt. -Zbuild-std is unstable; RUSTC_BOOTSTRAP allows it on the stable compiler.
MACOSX_DEPLOYMENT_TARGET=26.0 RUSTC_BOOTSTRAP=1 cargo build --release --target x86_64-unimac-kext.json --target-dir "$out/rust" \
  -Zjson-target-spec -Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem

for name in UniSMC; do
  bundle=$out/$name.kext/Contents
  rm -rf "$out/$name.kext"; mkdir -p "$bundle/MacOS"
  cp "$name/Info.plist" "$bundle/"
  lib=$out/rust/x86_64-unimac-kext/release/lib$(echo "$name" | tr '[:upper:]' '[:lower:]').a
  xcrun clang++ -arch x86_64 -mmacosx-version-min=26.0 -std=c++17 -Wall -Werror -Os -mkernel \
    -fno-exceptions -fno-rtti -fno-builtin -nostdinc -isystem "$headers" -DKERNEL -DKERNEL_PRIVATE=0 -DDRIVER_PRIVATE=0 -DAPPLE -DNeXT \
    -isysroot "$sdk" -nostdlib -Xlinker -kext -Xlinker -dead_strip "$name/shim.cpp" "$lib" -o "$bundle/MacOS/$name"
  # Everything left undefined must come from the kernel; SSE in kernel code would corrupt user state.
  if xcrun objdump -d "$bundle/MacOS/$name" | grep -q '%xmm'; then echo "$name uses SSE" >&2; exit 1; fi
  kmutil libraries --arch x86_64 -p "$out/$name.kext" 2>&1 | tail -20 || true
  echo "built $out/$name.kext"
done
