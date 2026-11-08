"""Converts Spleen's 8x16 and 16x32 BDF fonts into the Fonts blob of render.h: glyphs 0x20 to 0x7e,
1 or 2 bytes per row, big-endian header. Spleen is (c) Frederic Cambus, BSD 2-clause."""
import struct, sys


def glyphs(path, width, height):
    bitmaps, code, rows = {}, None, None
    for line in open(path, encoding="ascii", errors="replace"):
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "ENCODING":
            code = int(fields[1])
        elif fields[0] == "BITMAP":
            rows = []
        elif fields[0] == "ENDCHAR":
            bitmaps[code], rows = rows, None
        elif rows is not None:
            rows.append(int(fields[0], 16))
    row_bytes = (width + 7) // 8
    data = b""
    for c in range(0x20, 0x7f):
        rows = bitmaps.get(c, [0] * height)
        assert len(rows) == height, (path, c)
        data += b"".join(row.to_bytes(row_bytes, "big") for row in rows)
    return data


small = glyphs(sys.argv[1], 8, 16)
large = glyphs(sys.argv[2], 16, 32)
body = small + large
open(sys.argv[3], "wb").write(struct.pack(">II", 0x464E5431, 8 + len(body)) + body)
