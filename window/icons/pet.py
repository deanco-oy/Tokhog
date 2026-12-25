"""Packs the desktop pet's pictures into `pet.png`, a row of small cells:
python icons/pet.py <the unpacked tokhog-pet.zip>

The order is that of `src/pet.rs`: standing, 6 walking, 4 hopping and 2 sleeping bodies,
6 heads, and the sign of sleep from `living-large.png`."""

import sys
from pathlib import Path

from PIL import Image

CELL = 180

here = Path(__file__).resolve().parent
sheets = [Path(sys.argv[1]) / f"{n}.png" for n in ("stand", "walk", "hop", "sleep", "heads")]
cells = []
for sheet in map(Image.open, sheets):
    cells += [sheet.crop((x, 0, x + 480, 480)) for x in range(0, sheet.width, 480)]
cells.append(Image.open(here / "living-large.png").convert("RGBA").crop((6 * 480, 0, 7 * 480, 480)))
assert len(cells) == 20
row = Image.new("RGBA", (CELL * len(cells), CELL))
for i, cell in enumerate(cells):
    # "RGBa" keeps the colour of clear pixels out of the edges.
    cell = cell.convert("RGBa").resize((CELL, CELL), Image.Resampling.LANCZOS)
    row.paste(cell.convert("RGBA"), (i * CELL, 0))
row = row.quantize(256, method=Image.Quantize.FASTOCTREE)
row.save(here / "pet.png", optimize=True)
print(row.size, (here / "pet.png").stat().st_size, "bytes")
