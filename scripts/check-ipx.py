#!/usr/bin/env python3
"""Check the bytes minute copies and the tables wafel_core and entry.S consume."""
import struct
import sys
from pathlib import Path


def check(path):
    data = path.read_bytes()

    def unpack(fmt, at):
        return struct.unpack_from(">" + fmt, data, at)

    def require(ok, reason):
        if not ok:
            raise SystemExit(f"{path}: {reason}")

    require(data[:7] == b"\x7fELF\x01\x02\x01" and unpack("HH", 16) == (3, 40),
            "expected a big-endian ARM ELF32 shared image")
    entry, phoff = unpack("II", 24)
    size, count = unpack("HH", 42)
    require(entry == 0x200 and unpack("III", entry + 16) == (0, 0, 0), "bad plugin header")
    headers = [unpack("8I", phoff + i * size) for i in range(count)]
    load, = [h for h in headers if h[0] == 1]
    dyn, = [h for h in headers if h[0] == 2]
    require(load[1:4] == (0, 0, 0) and load[4] <= len(data) <= load[5],
            "file does not fit its flat load segment")
    require(dyn[1] == dyn[2] and dyn[2] + dyn[4] <= load[4], "bad PT_DYNAMIC")
    tags = dict(unpack("II", i) for i in range(dyn[2], dyn[2] + dyn[4], 8))
    require(not tags.keys() & {1, 7, 23} and tags[11] == 16, "unsupported dynamic linking")
    symbols = {}
    for at in range(tags[6] + 16, tags[5], 16):
        name, value = unpack("II", at)
        if not name:  # Local section symbols have no exported name.
            continue
        symbols[data[tags[5] + name:].split(b"\0", 1)[0]] = value
    require(symbols == {b"kern_entry": entry, b"mcp_entry": entry + 4}, "bad exported entry points")
    rel, length = tags.get(17, 0), tags.get(18, 0)
    require(length % 8 == 0 and rel + length <= load[4], "bad dynamic relocation range")
    for offset in range(rel, rel + length, 8):
        target, kind = unpack("II", offset)
        require(kind == 23 and target % 4 == 0 and target + 4 <= load[4]
                and unpack("I", target)[0] <= load[5], f"unsupported relocation at {offset:#x}")
    print(f"{path.name}: {len(data)} bytes, {load[5]} in memory, {length // 8} relative relocations")


if __name__ == "__main__":
    check(Path(sys.argv[1]))
