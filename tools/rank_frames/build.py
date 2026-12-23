"""Loading-screen rank frames: src/<section type>_*.webp (2000x667) -> web_override/rank_frames/<type>.webp."""
from pathlib import Path
from PIL import Image

HERE = Path(__file__).parent
OUT = HERE.parent.parent / "web_override" / "rank_frames"
OUT.mkdir(parents=True, exist_ok=True)
for src in sorted((HERE / "src").glob("*.webp")):
    art = Image.open(src).convert("RGBA")
    # The drawings carry a faint white haze inside and around the frame.
    art.putalpha(art.getchannel("A").point(lambda v: 0 if v < 28 else v))
    # The card is 244 px wide on a stage scaled up to about 2x: 640 px keeps the metal sharp.
    out = OUT / f"{src.name[0]}.webp"
    art.resize((640, 213), Image.LANCZOS).save(out, quality=88, method=6)
    print(out.name, out.stat().st_size)
