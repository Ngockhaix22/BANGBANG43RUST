"""Cuts the five lobby dock buttons out of source.webp -> web_override/lobby_dock/*.webp."""
from pathlib import Path
from PIL import Image

HERE = Path(__file__).parent
OUT = HERE.parent.parent / "web_override" / "lobby_dock"
# x borders: the thinnest columns between neighbours, whose rims touch in the drawing.
CUTS = [15, 412, 804, 1195, 1588, 1985]
NAMES = ["military", "crystals", "garage", "companions", "inventory"]
TOP, BOTTOM = 203, 457

art = Image.open(HERE / "source.webp").convert("RGBA")
OUT.mkdir(parents=True, exist_ok=True)
for name, x0, x1 in zip(NAMES, CUTS, CUTS[1:]):
    b = art.crop((x0, TOP, x1, BOTTOM))
    # Drop the faint haze around the drawing.
    b.putalpha(b.getchannel("A").point(lambda v: 0 if v < 24 else v))
    b = b.resize((330, round(330 * b.height / b.width)), Image.LANCZOS)
    b.save(OUT / f"{name}.webp", quality=90, method=6)
    print(name, b.size, (OUT / f"{name}.webp").stat().st_size)
