"""Build the ground-shadow atlas for the Deku skin (web_override/html5/deku/shadow.webp).

The Deku atlas is rotated at draw time, so a shadow cannot be baked into its frames
(it would turn with the tank). Instead each frame's silhouette is blurred into a
black, half-resolution twin; battle_view draws it under the tank, offset by a fixed
screen-space vector away from the light (upper-left, like the native tanks).

Built from atlas_base.webp (the original art; the shadow only needs its alpha).
Usage:  python -I tools/deku_shadow.py
"""
from pathlib import Path

from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent / "web_override" / "html5" / "deku"
CELL = 168          # source cell (12 x 12 grid, 144 frames: 72 hull + 72 helmet)
SCALE = 0.5         # the shadow is soft, half resolution is enough
BLUR = 3.0          # px at source size
OPACITY = 0.62


def main():
    src = ROOT / "atlas_base.webp"
    atlas = Image.open(src if src.exists() else ROOT / "atlas.webp").convert("RGBA")
    cols, rows = atlas.width // CELL, atlas.height // CELL
    out_cell = int(CELL * SCALE)
    out = Image.new("L", (cols * out_cell, rows * out_cell), 0)
    for r in range(rows):
        for c in range(cols):
            a = atlas.crop((c * CELL, r * CELL, (c + 1) * CELL, (r + 1) * CELL)).getchannel("A")
            a = a.filter(ImageFilter.GaussianBlur(BLUR)).point(lambda v: int(v * OPACITY))
            out.paste(a.resize((out_cell, out_cell), Image.LANCZOS), (c * out_cell, r * out_cell))
    black = Image.new("RGBA", out.size, (0, 0, 0, 0))
    black.putalpha(out)
    dest = ROOT / "shadow.webp"
    black.save(dest, "WEBP", lossless=True, method=6)
    print(dest, black.size, dest.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
