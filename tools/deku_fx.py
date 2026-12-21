"""Build the Deku skill/attack effect atlases for web_override/html5/deku/.

Designer sources (transparent) in D:/BANGBANG/assets/deku_skin_design/new_src/:
  bullet.webp             crescent slash pointing RIGHT                  -> basic.webp
  hit_sheet.webp          19-frame burst, rows of 5,5,6,3 cells          -> hit.webp
  claw_hit_sheet.webp     X claw burst, 6 x 151.2 cells (26 frames)      -> claw.webp (as is)
  r_ring_sheet_v2.webp    R vortex, 6 x 5 cells of 224 x 151.2           -> ring2.webp
  e_dash_aura_sheet.webp  E dash aura, 4 x 2 cells of 352, points RIGHT  -> e_dash.webp
  e2_slash_sheet.webp     E2 slash, 5 slashes x 7 frames                 -> e2_slash.webp (combo)
  space_impact_sheet_v2.webp  Space beam/crater, 7 x 5 cells of 169      -> space2.webp
  skill_icons.webp        R / E / SPACE icons in gold frames             -> icon_r/e/space.webp

Usage:  python -I tools/deku_fx.py [bullet hit claw ring2 dash slash space icons]
"""
import hashlib
import shutil
import sys
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

SRC = Path(r"D:/BANGBANG/assets/deku_skin_design/new_src")
DEST = Path(__file__).resolve().parent.parent / "web_override" / "html5" / "deku"


def save(img, name, **kw):
    path = DEST / name
    img.save(path, "WEBP", **(kw or dict(quality=92, method=6, exact=True)))
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    print(f"{name}: {img.size} {path.stat().st_size} bytes sha256={digest}")


def strip_grey(img):
    """Remove the grey sparkle mark the art generator leaves in a corner (the art itself is green)."""
    a = np.asarray(img).astype(np.int16)
    rgb = a[..., :3]
    # The mark is near-white but semi-transparent (alpha ~60-105); real highlights are opaque and tinted.
    grey = (rgb.max(2) - rgb.min(2) < 12) & (a[..., 3] > 0) & (a[..., 3] < 140)
    lab, n = ndimage.label(ndimage.binary_dilation(grey, iterations=2))
    out = a.copy()
    for i in range(1, n + 1):
        comp = lab == i
        if comp.sum() > 150:          # a solid grey blob, not anti-aliased edge pixels
            out[..., 3][comp & grey] = 0
    return Image.fromarray(out.astype(np.uint8))


# ── basic attack ───────────────────────────────────────────────────────────────────────────
BULLET_W = 256


def build_bullet():
    im = Image.open(SRC / "bullet.webp").convert("RGBA")
    a = np.asarray(im)[..., 3]
    # Drop stray specks (e.g. a sparkle mark in the corner): keep components near the main body.
    lab, n = ndimage.label(ndimage.binary_dilation(a > 6, iterations=12))
    sizes = ndimage.sum(np.ones_like(a), lab, range(1, n + 1))
    keep = lab == (int(np.argmax(sizes)) + 1)
    px = np.asarray(im).copy()
    px[..., 3] = np.where(keep, px[..., 3], 0)
    im = Image.fromarray(px)
    im = im.crop(im.getchannel("A").point(lambda v: 255 if v > 6 else 0).getbbox())
    h = round(im.height * BULLET_W / im.width)
    save(im.resize((BULLET_W, h), Image.LANCZOS), "basic.webp")


# Hit sheet rows 1-2: (y0, y1, [x cell edges]); rows 3-4 are uneven, measured centres (cx, cy, r).
ROWS = [
    (0, 228, [0, 229, 458, 687, 916, 1146]),
    (228, 457, [0, 229, 458, 687, 916, 1146]),
]
MEASURED = [
    (107, 553, 90), (311, 553, 90), (503, 552, 73), (687, 552, 76), (865, 552, 88), (1045, 552, 80),
    (101, 756, 96), (301, 756, 96), (503, 756, 95),
]
CELL, COLS = 232, 5


def build_hit():
    sheet = Image.open(SRC / "hit_sheet.webp").convert("RGBA")
    frames = []
    for y0, y1, edges in ROWS:
        for x0, x1 in zip(edges, edges[1:]):
            cell = sheet.crop((x0, y0, x1, y1))
            a = np.asarray(cell)[..., 3].astype(float)
            core = a > 40
            core[:, :8] = False
            core[:, -8:] = False
            ys, xs = np.nonzero(core)
            cx, cy = (xs.min() + xs.max()) / 2, (ys.min() + ys.max()) / 2
            radius = max(xs.max() - xs.min(), ys.max() - ys.min()) / 2 + 8
            yy, xx = np.mgrid[:a.shape[0], :a.shape[1]]
            fade = np.clip((radius - np.hypot(xx - cx, yy - cy)) / 6, 0, 1)
            px = np.asarray(cell).astype(float)
            px[..., 3] *= fade
            cell = Image.fromarray(px.astype(np.uint8))
            canvas = Image.new("RGBA", (CELL, CELL), (0, 0, 0, 0))
            canvas.alpha_composite(cell, (round(CELL / 2 - cx), round(CELL / 2 - cy)))
            frames.append(canvas)
    yy, xx = np.mgrid[:sheet.height, :sheet.width]
    full = np.asarray(sheet).astype(float)
    for cx, cy, r in MEASURED:
        fade = np.clip((r + 10 - np.hypot(xx - cx, yy - cy)) / 5, 0, 1)
        px = full.copy()
        px[..., 3] *= fade
        frames.append(Image.fromarray(px.astype(np.uint8)).crop((cx - CELL // 2, cy - CELL // 2,
                                                                 cx + CELL // 2, cy + CELL // 2)))
    rows = (len(frames) + COLS - 1) // COLS
    atlas = Image.new("RGBA", (COLS * CELL, rows * CELL), (0, 0, 0, 0))
    for i, f in enumerate(frames):
        atlas.paste(f, (i % COLS * CELL, i // COLS * CELL))
    save(atlas, "hit.webp")


# ── R ring + claw burst ────────────────────────────────────────────────────────────────────
def build_claw():
    shutil.copy2(SRC / "claw_hit_sheet.webp", DEST / "claw.webp")
    p = DEST / "claw.webp"
    print("claw.webp copied sha256=" + hashlib.sha256(p.read_bytes()).hexdigest())


RING2_UP = 1.5
RING2_HAZE = 32


def build_ring_v2():
    sheet = Image.open(SRC / "r_ring_sheet_v2.webp").convert("RGBA")
    cw, ch = sheet.width / 6, sheet.height / 5
    ow, oh = round(224 * RING2_UP), round(151.2 * RING2_UP)
    atlas = Image.new("RGBA", (6 * ow, 5 * oh), (0, 0, 0, 0))
    for i in range(30):
        c, r = i % 6, i // 6
        cell = sheet.crop((round(c * cw), round(r * ch), round((c + 1) * cw), round((r + 1) * ch)))
        if i == 29:
            cell = strip_grey(cell)
        cell = cell.resize((ow, oh), Image.LANCZOS)
        a = np.asarray(cell).astype(float)
        ex = np.clip(np.minimum(np.arange(ow), np.arange(ow)[::-1]) / 24, 0, 1)
        ey = np.clip(np.minimum(np.arange(oh), np.arange(oh)[::-1]) / 24, 0, 1)
        a[..., 3] *= ey[:, None] * ex[None, :]
        a[..., 3] = np.clip((a[..., 3] - RING2_HAZE) / (255 - RING2_HAZE), 0, 1) ** 0.85 * 255
        atlas.paste(Image.fromarray(a.astype(np.uint8)), (c * ow, r * oh))
    save(atlas, "ring2.webp")


# ── E ─────────────────────────────────────────────────────────────────────────────────────
def build_dash_aura():
    im = Image.open(SRC / "e_dash_aura_sheet.webp").convert("RGBA")
    cell, ramp = 352, 40
    out = Image.new("RGBA", im.size, (0, 0, 0, 0))
    fade = np.clip(np.arange(cell) / ramp, 0, 1)[None, :]       # soften the hard cut of long tails
    for r in range(2):
        for c in range(4):
            box = (c * cell, r * cell, (c + 1) * cell, (r + 1) * cell)
            a = np.asarray(strip_grey(im.crop(box))).astype(float)
            a[..., 3] *= fade
            out.paste(Image.fromarray(a.astype(np.uint8)), box[:2])
    save(out, "e_dash.webp")


SLASH_SRC_CELL = 1184 / 7, 845 / 5
SLASH_CELL, SLASH_STEP, SLASH_LINGER, SLASH_GROW = 224, 5, 4, 0.04


def build_e2_slash():
    sheet = Image.open(SRC / "e2_slash_sheet.webp").convert("RGBA")
    cw, ch = SLASH_SRC_CELL
    cells = [[strip_grey(sheet.crop((round(c * cw), round(r * ch), round((c + 1) * cw), round((r + 1) * ch))))
              for c in range(7)] for r in range(5)]
    total = SLASH_STEP * 4 + 7 + SLASH_LINGER
    frames = []
    for t in range(total):
        canvas = Image.new("RGBA", (SLASH_CELL, SLASH_CELL), (0, 0, 0, 0))
        for k in range(5):
            local = t - SLASH_STEP * k
            if local < 0:
                continue
            if local <= 6:
                img, alpha = cells[k][local], 1.0
            elif local <= 6 + SLASH_LINGER:
                img, alpha = cells[k][6], 0.75 * (1 - (local - 6) / (SLASH_LINGER + 1))
            else:
                continue
            s = 1 + SLASH_GROW * k
            img = img.resize((round(img.width * s), round(img.height * s)), Image.LANCZOS)
            if alpha < 1:
                a = np.asarray(img).astype(float)
                a[..., 3] *= alpha
                img = Image.fromarray(a.astype(np.uint8))
            canvas.alpha_composite(img, ((SLASH_CELL - img.width) // 2, (SLASH_CELL - img.height) // 2))
        frames.append(canvas)
    cols = 7
    rows = (len(frames) + cols - 1) // cols
    atlas = Image.new("RGBA", (cols * SLASH_CELL, rows * SLASH_CELL), (0, 0, 0, 0))
    for i, f in enumerate(frames):
        atlas.paste(f, (i % cols * SLASH_CELL, i // cols * SLASH_CELL))
    save(atlas, "e2_slash.webp")


# ── Space ─────────────────────────────────────────────────────────────────────────────────
SPACE_UP, SPACE_FRAMES = 1.5, 33


def build_space():
    sheet = Image.open(SRC / "space_impact_sheet_v2.webp").convert("RGBA")
    cw, ch = sheet.width / 7, sheet.height / 5
    o = round(169 * SPACE_UP)
    atlas = Image.new("RGBA", (7 * o, 5 * o), (0, 0, 0, 0))
    for i in range(SPACE_FRAMES):
        c, r = i % 7, i // 7
        cell = sheet.crop((round(c * cw), round(r * ch), round((c + 1) * cw), round((r + 1) * ch))).resize((o, o), Image.LANCZOS)
        a = np.asarray(cell).astype(float)
        e = np.clip(np.minimum(np.arange(o), np.arange(o)[::-1]) / 18, 0, 1)
        a[..., 3] *= e[:, None] * e[None, :]
        a[..., 3] = np.clip((a[..., 3] - RING2_HAZE) / (255 - RING2_HAZE), 0, 1) ** 0.85 * 255
        atlas.paste(Image.fromarray(a.astype(np.uint8)), (c * o, r * o))
    save(atlas, "space2.webp")


# ── skill icons (cropped inside the gold frame) ────────────────────────────────────────────
ICON_BOXES = {"r": (92, 96, 480, 484), "e": (666, 98, 1054, 486), "space": (1242, 92, 1630, 480)}


def build_icons():
    im = Image.open(SRC / "skill_icons.webp").convert("RGB")
    for k, b in ICON_BOXES.items():
        im.crop(b).resize((96, 96), Image.LANCZOS).save(DEST / f"icon_{k}.webp", "WEBP", quality=92, method=6)
        print(f"icon_{k}.webp")


BUILDERS = {"bullet": build_bullet, "hit": build_hit, "claw": build_claw, "ring2": build_ring_v2,
            "dash": build_dash_aura, "slash": build_e2_slash, "space": build_space, "icons": build_icons}

if __name__ == "__main__":
    for name in (sys.argv[1:] or BUILDERS):
        BUILDERS[name]()
