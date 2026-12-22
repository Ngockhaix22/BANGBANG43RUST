"""Effects for the Triệu Vân SSS skin (3006716): metal sheen, glowing super-rare rims, high shadow.

Additive only (the art is never warped or recoloured). Always starts from the untouched v5 art,
kept next to the outputs as *_base.webp, so it can be re-run with other settings.

  * metal sheen: a thin diagonal glint (white core + cool glow) sweeps across the silver armour,
    plus a faint constant polish;
  * super-rare rims: the orange trims pulse with a travelling wave, a bright spark runs along
    them and a soft orange halo spills a little outside the armour;
  * high drop shadow: shadow.webp, the hull silhouette softly blurred; skin.js draws it far
    from the tank (hover look).

Files in web_override/html5/trieuvan/:
  atlas.webp     8x8 cells of 192 (64 hull+cape frames, 2 s loop)
  head.webp      1 cell of 192 (turret)
  garage.webp    48-frame animated WebP 320x320, 2 s loop (portrait.webp = its first frame)
  shadow.webp    8x8 cells of 96 (half-res hull silhouettes)

Usage:  python -I tools/trieuvan_fx.py [atlas head garage shadow]
"""
import hashlib
import math
import shutil
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter
from scipy import ndimage

DIR = Path(__file__).resolve().parent.parent / "web_override" / "html5" / "trieuvan"

# metal sheen
ANGLE = np.deg2rad(32)
SHEEN_PHASE = (0.05, 0.50)
CORE_W, GLOW_W = 0.016, 0.07
SHEEN = 0.95
SHEEN_GLOW = 0.30
POLISH = 0.10
SHEEN_CORE = np.array([1.0, 0.98, 0.94])
SHEEN_TINT = np.array([0.55, 0.62, 0.75])
# super-rare rims
TRIM_BASE, TRIM_PULSE = 0.06, 0.22
RIM_HOT = np.array([1.0, 0.55, 0.12])
RIM_WHITE = np.array([1.0, 0.90, 0.60])
EDGE_BASE, EDGE_PULSE = 0.25, 0.25
SPARK = 0.9
HALO = 2.2
# shadow
SHADOW_BLUR = 5.0
SHADOW_OPACITY = 0.55


def hsv(rgb):
    mx, mn = rgb.max(-1), rgb.min(-1)
    d = mx - mn
    s = np.where(mx > 0, d / np.maximum(mx, 1e-6), 0)
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    h = np.zeros_like(mx)
    m = d > 1e-6
    rc = (mx == r) & m
    gc = (mx == g) & m & ~rc
    bc = m & ~rc & ~gc
    h[rc] = ((g - b)[rc] / d[rc]) % 6
    h[gc] = (b - r)[gc] / d[gc] + 2
    h[bc] = (r - g)[bc] / d[bc] + 4
    return h * 60, s, mx


def masks(rgba):
    rgb = rgba[..., :3] / 255.0
    a = rgba[..., 3] / 255.0
    h, s, v = hsv(rgb)
    solid = a > 0.8
    metal = solid & (s < 0.22) & (v > 0.38)
    rim = (a > 0.85) & (h > 12) & (h < 48) & (s > 0.55) & (v > 0.55)
    metal = ndimage.gaussian_filter(metal.astype(float), 0.8) * a
    rim = ndimage.gaussian_filter(rim.astype(float), 0.7) * a
    return metal, rim, v


def fx(rgba, t, scale=1.0):
    """Apply sheen + super-rare rims to one RGBA frame (uint8 array) at loop position t (0..1)."""
    metal, rim, v = masks(rgba)
    a = rgba[..., 3] / 255.0
    hgt, wid = a.shape
    yy, xx = np.mgrid[:hgt, :wid]
    rgb = rgba[..., :3] / 255.0
    add = np.zeros(rgba.shape[:2] + (3,))
    # metal sheen
    add += (metal * POLISH * v ** 2)[..., None] * SHEEN_TINT
    p0, p1 = SHEEN_PHASE
    if p0 <= t <= p1:
        u = (t - p0) / (p1 - p0)
        d = (xx * np.cos(ANGLE) + yy * np.sin(ANGLE)) / (wid * np.cos(ANGLE) + hgt * np.sin(ANGLE))
        c = -0.15 + 1.3 * u
        core = np.exp(-((d - c) / CORE_W) ** 2) + 0.5 * np.exp(-((d - c + 0.07) / (CORE_W * 0.6)) ** 2)
        glow = np.exp(-((d - c) / GLOW_W) ** 2)
        add += (metal * core * SHEEN)[..., None] * SHEEN_CORE * (0.4 + 0.6 * v[..., None])
        add += (metal * glow * SHEEN_GLOW)[..., None] * SHEEN_TINT
    # orange trims: soft travelling pulse
    w = 2 * math.pi * t
    ang = np.arctan2(yy - hgt / 2, xx - wid / 2) / (2 * math.pi)
    pulse = (0.5 + 0.5 * np.sin(w * 2 - ((xx + yy) / (wid + hgt)) * 14)) ** 2
    add += (rim * (TRIM_BASE + TRIM_PULSE * pulse))[..., None] * RIM_HOT
    # super-rare outline: thin band on the silhouette edge, a spark circling it
    solid = a > 0.5
    r = max(1, round(1.5 * scale))
    band = solid & ~ndimage.binary_erosion(solid, iterations=r)
    band = ndimage.gaussian_filter(band.astype(float), 0.6 * scale)
    spark = np.exp(-((((ang - t) + 0.5) % 1.0 - 0.5) / 0.045) ** 2)
    spark2 = np.exp(-((((ang - t + 0.5) + 0.5) % 1.0 - 0.5) / 0.045) ** 2)
    edge = band * (EDGE_BASE + EDGE_PULSE * (0.5 + 0.5 * math.sin(w * 2)) + SPARK * (spark + spark2))
    add += edge[..., None] * RIM_WHITE
    out_rgb = np.clip(rgb + add, 0, 1)
    # outer halo, only outside the art (never covers or tints the hull/cape)
    src = band * (0.5 + SPARK * (spark + spark2))
    ha = np.clip(ndimage.gaussian_filter(src, 3.0 * scale) * HALO, 0, 0.75) * (1 - a)
    alpha = a + ha
    col = (out_rgb * a[..., None] + RIM_HOT * ha[..., None]) / np.maximum(alpha[..., None], 1e-6)
    return (np.concatenate([np.clip(col, 0, 1), alpha[..., None]], -1) * 255).astype(np.uint8)


def base(name):
    keep = DIR / name.replace(".webp", "_base.webp")
    if not keep.exists():
        shutil.copy2(DIR / name, keep)
    return keep


def report(p):
    print(p.name, Image.open(p).size, p.stat().st_size, "bytes sha256=" + hashlib.sha256(p.read_bytes()).hexdigest())


def anmf_durations(path):
    b = path.read_bytes()
    i, durs = 12, []
    while i < len(b):
        tag, size = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        if tag == b"ANMF":
            durs.append(int.from_bytes(b[i + 8 + 12:i + 8 + 15], "little"))
        i += 8 + size + (size & 1)
    return durs


def build_atlas():
    atlas = np.asarray(Image.open(base("atlas.webp")).convert("RGBA")).copy()
    for i in range(64):
        x, y = i % 8 * 192, i // 8 * 192
        atlas[y:y + 192, x:x + 192] = fx(atlas[y:y + 192, x:x + 192], i / 64, 1.0)
    Image.fromarray(atlas).save(DIR / "atlas.webp", "WEBP", quality=92, method=6, exact=True)
    report(DIR / "atlas.webp")


def build_head():
    head = np.asarray(Image.open(base("head.webp")).convert("RGBA"))
    Image.fromarray(fx(head, 0.0, 1.0)).save(DIR / "head.webp", "WEBP", quality=95, method=6, exact=True)
    report(DIR / "head.webp")


GARAGE_SIZE, GARAGE_STEP, GARAGE_Q = 320, 2, 82  # 320 px, every 2nd frame (48 frames, same 2 s loop)


def build_garage():
    src = base("garage.webp")
    durs = anmf_durations(src)
    im = Image.open(src)
    frames, out_durs = [], []
    for i in range(0, im.n_frames, GARAGE_STEP):
        im.seek(i)
        f = Image.fromarray(fx(np.asarray(im.convert("RGBA")), i / im.n_frames, 2.0))
        frames.append(f.resize((GARAGE_SIZE, GARAGE_SIZE), Image.LANCZOS))
        out_durs.append(sum(durs[i:i + GARAGE_STEP]))
    frames[0].save(DIR / "garage.webp", "WEBP", save_all=True, append_images=frames[1:], duration=out_durs,
                   loop=0, quality=GARAGE_Q, method=6)
    report(DIR / "garage.webp")
    base("portrait.webp")
    frames[0].save(DIR / "portrait.webp", "WEBP", quality=95, method=6, exact=True)
    report(DIR / "portrait.webp")


def build_shadow():
    atlas = Image.open(base("atlas.webp")).convert("RGBA")
    out = Image.new("L", (8 * 96, 8 * 96), 0)
    for i in range(64):
        a = atlas.crop((i % 8 * 192, i // 8 * 192, i % 8 * 192 + 192, i // 8 * 192 + 192)).getchannel("A")
        a = a.filter(ImageFilter.GaussianBlur(SHADOW_BLUR)).point(lambda v: int(v * SHADOW_OPACITY))
        out.paste(a.resize((96, 96), Image.LANCZOS), (i % 8 * 96, i // 8 * 96))
    black = Image.new("RGBA", out.size, (0, 0, 0, 0))
    black.putalpha(out)
    black.save(DIR / "shadow.webp", "WEBP", lossless=True, method=6)
    report(DIR / "shadow.webp")


if __name__ == "__main__":
    jobs = {"atlas": build_atlas, "head": build_head, "garage": build_garage, "shadow": build_shadow}
    for name in (sys.argv[1:] or jobs):
        jobs[name]()
