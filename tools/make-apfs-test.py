#!/usr/bin/env python3
"""Makes target/apfs-test.img: an APFS disk with Apple's EFI driver inside, like a real macOS disk.

Runs on macOS and uses the driver and boot.efi of that same Mac. The result contains Apple files:
it stays in target/ and must not be committed or shared.
"""
import os, shutil, struct, subprocess, tempfile

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target")
out = os.path.join(root, "apfs-test.img")
driver = open("/usr/standalone/i386/apfs.efi", "rb").read()


def seal(block):
    """Fletcher-64, as in core/src/apfs.rs."""
    m, a, b = 0xFFFFFFFF, 0, 0
    for (w,) in struct.iter_unpack("<I", block[8:]):
        a = (a + w) % m
        b = (b + a) % m
    low = m - (a + b) % m
    struct.pack_into("<Q", block, 0, (m - (a + low) % m) << 32 | low)


with tempfile.TemporaryDirectory() as tmp:
    core = os.path.join(tmp, "src/System/Library/CoreServices")
    os.makedirs(core)
    shutil.copy("/usr/standalone/i386/boot.efi", core)
    dmg = os.path.join(tmp, "a.dmg")
    subprocess.run(["hdiutil", "create", "-quiet", "-size", "64m", "-fs", "APFS", "-layout", "GPTSPUD", "-volname",
                    "UMTEST", "-srcfolder", os.path.join(tmp, "src"), "-format", "UDRW", dmg], check=True)
    subprocess.run(["hdiutil", "convert", "-quiet", dmg, "-format", "UDTO", "-o", os.path.join(tmp, "a")], check=True)
    data = bytearray(open(os.path.join(tmp, "a.cdr"), "rb").read())

start = data.index(b"NXSB") - 32
size, total = struct.unpack_from("<IQ", data, start + 36)
blocks = -(-len(driver) // size)
first = total - blocks - 64  # unused space near the end of a nearly empty container
at = lambda n: start + n * size
assert not any(data[at(first - 1):at(first + blocks)]), "space for the driver is in use"
data[at(first):at(first) + len(driver)] = driver
record = bytearray(size)
struct.pack_into("<QQII4sIII", record, 8, 1, 1, 0x40000014, 0, b"JSDR", 1, len(driver), 1)
struct.pack_into("<QQ", record, 176, first, blocks)
seal(record)
data[at(first - 1):at(first)] = record
superblock = data[start:start + size]
struct.pack_into("<Q", superblock, 1272, first - 1)
seal(superblock)
data[start:start + size] = superblock
open(out, "wb").write(data)
print(out)
