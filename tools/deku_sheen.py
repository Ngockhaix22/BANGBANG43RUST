"""Metallic sheen + molten lava for the Deku skin (additive only, the art is never warped).

  * a thin diagonal glint (white core + plate-coloured glow) sweeps over the RED and TEAL plates;
  * the RED plates also get flowing molten-lava veins and glowing seams along their edges;
  * a faint constant specular boost so the plates read as polished metal.

Always starts from the originals atlas_base.webp / garage_base.webp (the untouched art), so it
can be re-run with other settings.

  garage.webp  96-frame animated WebP, 400x400, 2 s loop
  atlas.webp   battle atlas 12x12 cells of 168 (72 hull + 72 helmet frames, 1.5 s loop)

Usage:  python -I tools/deku_sheen.py [garage] [atlas]
"""
import hashlib
import shutil
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

DIR = Path(__file__).resolve().parent.parent / "web_override" / "html5" / "deku"

ANGLE = np.deg2rad(32)
RED_PHASE = (0.00, 0.42)
TEAL_PHASE = (0.18, 0.60)
CORE_W, GLOW_W = 0.016, 0.07
STRENGTH = 0.9
GLOW_STRENGTH = 0.45
STATIC_GLOSS = 0.10
RED_TINT = (np.array([1.0, 0.90, 0.86]), np.array([0.9, 0.18, 0.12]))    # (core, glow)
TEAL_TINT = (np.array([0.86, 1.0, 1.0]), np.array([0.10, 0.75, 0.80]))

# Molten lava on the RED plates: flowing hot veins + glowing seams along the plate edges.
LAVA_PERIOD = 0.32
LAVA_FLOW = (1, 2)
LAVA_STRENGTH = 0.95
SEAM_STRENGTH = 0.40
LAVA_HOT = np.array([1.0, 0.42, 0.06])
LAVA_WHITE = np.array([1.0, 0.88, 0.45])
_noise_cache = {}


def tile_noise(n, seed):
    key = (n, seed)
    if key not in _noise_cache:
        rng = np.random.default_rng(seed)
        yy, xx = np.mgrid[:n, :n] / n
        f = np.zeros((n, n))
        for _ in range(28):
            kx, ky = rng.integers(-5, 6, 2)
            if kx == 0 and ky == 0:
                continue
            amp = 1 / np.hypot(kx, ky) ** 1.2
            f += amp * np.sin(2 * np.pi * (kx * xx + ky * yy) + rng.uniform(0, 2 * np.pi))
        f = (f - f.min()) / (f.max() - f.min())
        _noise_cache[key] = f
    return _noise_cache[key]


def lava_field(shape, t):
    hgt, wid = shape
    n = max(16, int(round(max(hgt, wid) * LAVA_PERIOD)))
    a, b = tile_noise(n, 3), tile_noise(n, 11)
    reps = (hgt // n + 2, wid // n + 2)
    sa = np.roll(np.tile(a, reps), (int(round(LAVA_FLOW[1] * n * t)), int(round(LAVA_FLOW[0] * n * t))), (0, 1))
    sb = np.roll(np.tile(b, reps), (-int(round(n * t)), int(round(2 * n * t))), (0, 1))
    f = 0.6 * sa[:hgt, :wid] + 0.4 * sb[:hgt, :wid]
    veins = 1 - np.abs(2 * f - 1)
    return np.clip((veins - 0.55) / 0.45, 0, 1) ** 1.6


def lava(red, t, size_px):
    heat = lava_field(red.shape, t)
    pulse = 0.85 + 0.15 * np.sin(2 * np.pi * 2 * t)
    core = (red * heat * pulse)[..., None]
    emis = core * LAVA_HOT * LAVA_STRENGTH + (core ** 3) * LAVA_WHITE * 1.2
    inner = ndimage.binary_erosion(red > 0.5, iterations=max(1, size_px))
    seam = np.clip(red - ndimage.gaussian_filter(inner.astype(float), size_px * 0.8), 0, 1)
    seam = ndimage.gaussian_filter(seam, 0.8) * (0.8 + 0.2 * np.sin(2 * np.pi * 3 * t + 1))
    return emis + (seam * SEAM_STRENGTH)[..., None] * LAVA_HOT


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


def plate_masks(rgba, min_px):
    rgb = rgba[..., :3] / 255.0
    a = rgba[..., 3] / 255.0
    h, s, v = hsv(rgb)
    solid = a > 0.85
    red = solid & ((h < 18) | (h > 340)) & (s > 0.45) & (v > 0.30)
    teal = solid & (h > 168) & (h < 212) & (s > 0.35) & (v > 0.25)
    out = []
    for m in (red, teal):
        m = ndimage.binary_opening(m, iterations=max(1, min_px // 2))   # drop thin lightning lines
        m = ndimage.binary_closing(m, iterations=1)
        out.append(ndimage.gaussian_filter(m.astype(float), 0.8) * a)
    return out, v


def band(shape, t, phase):
    p0, p1 = phase
    if not (p0 <= t <= p1):
        return None
    u = (t - p0) / (p1 - p0)
    hgt, wid = shape
    yy, xx = np.mgrid[:hgt, :wid]
    d = (xx * np.cos(ANGLE) + yy * np.sin(ANGLE)) / (wid * np.cos(ANGLE) + hgt * np.sin(ANGLE))
    c = -0.15 + 1.3 * u
    core = np.exp(-((d - c) / CORE_W) ** 2) + 0.5 * np.exp(-((d - c + 0.07) / (CORE_W * 0.6)) ** 2)
    glow = np.exp(-((d - c) / GLOW_W) ** 2)
    return core, glow


def sheen(rgba, t, min_px=3):
    (red, teal), v = plate_masks(rgba, min_px)
    out = rgba[..., :3] / 255.0
    lum = v[..., None]
    add = lava(red, t, min_px)
    for m, (core_tint, glow_tint), phase in ((red, RED_TINT, RED_PHASE), (teal, TEAL_TINT, TEAL_PHASE)):
        add += (m * STATIC_GLOSS * v ** 2)[..., None] * glow_tint
        b = band(m.shape, t, phase)
        if b is not None:
            core, glow = b
            add += (m * core * STRENGTH)[..., None] * core_tint * (0.4 + 0.6 * lum)
            add += (m * glow * GLOW_STRENGTH)[..., None] * glow_tint
    res = rgba.copy()
    res[..., :3] = np.clip((out + add) * 255, 0, 255).astype(np.uint8)
    return res


def base(name):
    src = DIR / name
    keep = DIR / name.replace(".webp", "_base.webp")
    if not keep.exists():
        shutil.copy2(src, keep)
    return keep


def anmf_durations(path):
    b = path.read_bytes()
    i, durs = 12, []
    while i < len(b):
        tag, size = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        if tag == b"ANMF":
            durs.append(int.from_bytes(b[i + 8 + 12:i + 8 + 15], "little"))
        i += 8 + size + (size & 1)
    return durs


def report(path):
    print(f"{path.name}: {path.stat().st_size} bytes sha256={hashlib.sha256(path.read_bytes()).hexdigest()}")


def build_garage():
    src = base("garage.webp")
    durs = anmf_durations(src)
    im = Image.open(src)
    frames = []
    for i in range(im.n_frames):
        im.seek(i)
        frames.append(Image.fromarray(sheen(np.asarray(im.convert("RGBA")), i / im.n_frames, min_px=4)))
    out = DIR / "garage.webp"
    frames[0].save(out, "WEBP", save_all=True, append_images=frames[1:], duration=durs, loop=0,
                   quality=90, method=4)
    report(out)


def build_atlas():
    src = base("atlas.webp")
    atlas = np.asarray(Image.open(src).convert("RGBA")).copy()
    cell = 168
    for i in range(144):
        x, y = i % 12 * cell, i // 12 * cell
        t = (i % 72) / 72
        atlas[y:y + cell, x:x + cell] = sheen(atlas[y:y + cell, x:x + cell], t, min_px=2)
    out = DIR / "atlas.webp"
    Image.fromarray(atlas).save(out, "WEBP", quality=92, method=6, exact=True)
    report(out)


if __name__ == "__main__":
    jobs = {"garage": build_garage, "atlas": build_atlas}
    for name in (sys.argv[1:] or jobs):
        jobs[name]()
