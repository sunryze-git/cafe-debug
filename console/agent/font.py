"""Converts Spleen's 8x16 BDF font into the Font of render.h: glyphs 0x20 to 0x7e, a byte per row. Spleen is (c) Frederic Cambus, BSD 2-clause."""
import sys

bitmaps, code, rows = {}, None, None
for line in open(sys.argv[1], encoding="ascii", errors="replace"):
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

data = b""
for c in range(0x20, 0x7f):
    rows = bitmaps.get(c, [0] * 16)
    assert len(rows) == 16, (sys.argv[1], c)
    data += bytes(rows)
open(sys.argv[2], "wb").write(data)
