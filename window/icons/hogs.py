"""Takes over the hogs of the tools from the folder `tools/png` of the drawings:
python3 hogs.py <folder>. Makes hogs.png with all of them in one, in the order of
`tools!` in src/hogs.rs, and a large picture of each in tools/."""

import re
import sys
from pathlib import Path

from PIL import Image

CELL, SIZE, LARGE, COLUMNS = 48, 40, 280, 6
here = Path(__file__).resolve().parent
source = (here / "../src/hogs.rs").read_text()
names = re.findall(r'"([a-z-]+)"\),', source.split("\ntools![")[1].split("];")[0])
sheet = Image.new("RGBA", (CELL * COLUMNS, CELL * 4))
(here / "tools").mkdir(exist_ok=True)
for i, name in enumerate(names):
    folder = Path(sys.argv[1])
    hog = Image.open(folder / f"{name}-{SIZE}.png").convert("RGBA")
    edge = (CELL - SIZE) // 2
    sheet.paste(hog, (i % COLUMNS * CELL + edge, i // COLUMNS * CELL + edge))
    large = Image.open(folder / f"{name}-512.png").convert("RGBA")
    large = large.resize((LARGE, LARGE), Image.Resampling.LANCZOS)
    large = large.quantize(256, method=Image.Quantize.FASTOCTREE)
    large.save(here / f"tools/{name}.png", optimize=True)
sheet.save(here / "hogs.png", optimize=True)
print(len(names), "tools")
