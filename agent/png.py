"""Converts a binary PPM (P6) into a PNG, with the standard library only."""
import struct, sys, zlib

data = open(sys.argv[1], "rb").read()
header, rest = data.split(b"\n", 1)
size, rest = rest.split(b"\n", 1)
_, pixels = rest.split(b"\n", 1)
width, height = map(int, size.split())
rows = b"".join(b"\0" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))


header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
open(sys.argv[2], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                              + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))
