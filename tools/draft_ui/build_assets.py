"""Cuts the Ranked draft screen art (web_override/rank_draft/) out of the 1774x887 mock-ups in src/.

Frames, scenery and buttons are kept; every text, tank and state that the game draws itself is
painted over. Usage: python tools/draft_ui/build_assets.py
"""
from pathlib import Path
import colorsys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

HERE = Path(__file__).parent
OUT = HERE.parents[1] / 'web_override' / 'rank_draft'


def load(name):
    return np.asarray(Image.open(HERE / 'src' / name).convert('RGB')).astype(np.float32)


mine, enemy, skin = load('your_turn.webp'), load('enemy_turn.webp'), load('skin.webp')


def clean(a, x0, y0, x1, y1, pad=4, blur=0):
    """Fill a rectangle by blending, row by row, the clean columns on both sides of it."""
    left = np.median(a[y0:y1, x0 - pad:x0], axis=1)
    right = np.median(a[y0:y1, x1:x1 + pad], axis=1)
    if blur:
        k = np.ones(blur) / blur
        for side in (left, right):
            for c in range(3):
                side[:, c] = np.convolve(np.pad(side[:, c], blur // 2, 'edge'), k, 'valid')[:y1 - y0]
    t = np.linspace(0, 1, x1 - x0)[None, :, None]
    a[y0:y1, x0:x1] = left[:, None] * (1 - t) + right[:, None] * t


def feather(a, new, x0, y0, x1, y1, r):
    m = Image.new('L', (a.shape[1], a.shape[0]), 0)
    ImageDraw.Draw(m).rectangle((x0 + r, y0 + r, x1 - r - 1, y1 - r - 1), fill=255)
    m = np.asarray(m.filter(ImageFilter.GaussianBlur(r / 2))).astype(np.float32)[..., None] / 255
    a[:] = a * (1 - m) + new * m


def flat(a, x0, y0, x1, y1, top, bottom):
    t = np.linspace(0, 1, y1 - y0)[:, None, None]
    a[y0:y1, x0:x1] = np.array(top, np.float32) * (1 - t) + np.array(bottom, np.float32) * t


def save(a, name, q=90, size=None):
    im = a if isinstance(a, Image.Image) else Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    if size:
        im = im.resize(size, Image.LANCZOS)
    im.save(OUT / name, quality=q, method=6)
    print(name, im.size, (OUT / name).stat().st_size // 1024, 'KB')


base = load('layout.webp')
flat_of = lambda x0, x1, y0, y1: np.median(base[y0:y1, x0:x1].reshape(-1, 3), axis=0)


def sprite(im, name, mask=None, size=None, q=90):
    im = Image.fromarray(np.clip(im, 0, 255).astype(np.uint8)).convert('RGBA')
    if mask is not None:
        im.putalpha(mask)
    save(im, name, q, size)


# Team rows: plain, enemy, and the gold one of the player. Drawn 451x80 on the screen.
def row(x0, x1, y0, y1, inner, name, soft=None):
    a = base[y0:y1, x0:x1].copy()
    clean(a, inner[0] - x0, 0, inner[1] - x0, y1 - y0)
    m = None
    if soft:
        m = Image.new('L', (x1 - x0, y1 - y0), 0)
        ImageDraw.Draw(m).polygon([(px - x0, py - y0) for px, py in soft], fill=255)
        m = m.filter(ImageFilter.GaussianBlur(2))
    sprite(a, name, m)


row(22, 473, 297, 378, (43, 455), 'row_ally.webp')
row(1303, 1753, 297, 378, (1326, 1736), 'row_enemy.webp')
row(16, 479, 205, 297, (43, 455), 'row_self.webp',
    [(34, 207), (461, 207), (475, 221), (475, 281), (461, 295), (34, 295), (19, 281), (19, 221)])

# Tank box of a row, without number and question mark (both are text)
import cv2
slot = np.clip(base[302:373, 46:167], 0, 255).astype(np.uint8)
m = np.zeros(slot.shape[:2], np.uint8)
light = (slot.min(-1) > 95).astype(np.uint8)
m[4:26, 6:30] = light[4:26, 6:30]                       # number
m[9:54, 46:80] = light[9:54, 46:80]                     # question mark
m = cv2.dilate(m, np.ones((5, 5), np.uint8))
slot = cv2.inpaint(slot[..., ::-1], m, 4, cv2.INPAINT_TELEA)[..., ::-1]
corner = Image.new('L', (121 * 4, 71 * 4), 0)
ImageDraw.Draw(corner).polygon([(x * 4, y * 4) for x, y in ((8, 0), (112, 0), (121, 9), (121, 62), (112, 71), (8, 71), (0, 62), (0, 9))], fill=255)
sprite(slot, 'slot.webp', corner.resize((121, 71), Image.LANCZOS))

# Panels: everything the game draws itself is painted over
for x0, x1, gap in ((20, 476, (60, 440)), (1303, 1753, (1340, 1720))):
    c = flat_of(*gap, 379, 381)
    flat(base, x0, 205, x1, 626, c, c)
clean(base, 132, 91, 604, 147)                           # bans
clean(base, 1176, 91, 1652, 147)
clean(base, 724, 17, 1034, 70, blur=3)                   # title and clock
clean(base, 850, 74, 922, 99)
flat(base, 495, 177, 1281, 615, (2, 20, 92), (0, 24, 104))  # centre
flat(base, 38, 681, 504, 791, (1, 18, 82), (1, 20, 92))  # map
clean(base, 592, 684, 850, 767)                          # Guild skill, crystal board
clean(base, 1038, 648, 1244, 683)
clean(base, 925, 690, 1180, 750)
clean(base, 1340, 645, 1530, 681)                        # chat
flat(base, 1284, 684, 1735, 786, flat_of(1610, 1650, 700, 730), flat_of(1610, 1650, 700, 730))


def cut_panels(a):
    """Frames only, on a transparent sheet: the page paints a full-screen sky behind them, so the
    panels can be smaller than the window without a visible edge."""
    H, W = a.shape[:2]
    rgb = np.clip(a, 0, 255).astype(np.uint8)
    m = Image.new('L', (W * 4, H * 4), 0)
    d = ImageDraw.Draw(m)
    for x0, y0, x1, y1, c in ((102, 86, 629, 151, 15), (1146, 86, 1677, 151, 15), (12, 163, 483, 635, 19),
                              (487, 168, 1288, 625, 17), (1293, 163, 1764, 635, 19), (24, 643, 516, 798, 13),
                              (522, 643, 1255, 776, 13), (1262, 643, 1750, 798, 13)):
        d.polygon([(x * 4, y * 4) for x, y in ((x0 + c, y0), (x1 - c, y0), (x1, y0 + c), (x1, y1 - c),
                                               (x1 - c, y1), (x0 + c, y1), (x0, y1 - c), (x0, y0 + c))], fill=255)
    alpha = np.asarray(m.resize((W, H), Image.LANCZOS).filter(ImageFilter.GaussianBlur(1))).copy()
    # Winged title plate: rough outline, refined on the pixels
    t = Image.new('L', (W, H), 0)
    ImageDraw.Draw(t).polygon([(612, 6), (660, 14), (692, 24), (698, 9), (1048, 9), (1060, 24), (1084, 14), (1134, 6),
                               (1130, 30), (1110, 52), (1082, 68), (1050, 76), (938, 78), (938, 88), (926, 102),
                               (830, 102), (816, 88), (816, 78), (700, 76), (664, 68), (636, 50), (616, 30)], fill=255)
    t = np.asarray(t)
    k = np.ones((9, 9), np.uint8)
    g = np.full((H, W), cv2.GC_BGD, np.uint8)
    g[cv2.dilate(t, k) > 0] = cv2.GC_PR_BGD
    g[t > 0] = cv2.GC_PR_FGD
    g[cv2.erode(t, k) > 0] = cv2.GC_FGD
    g[102:] = cv2.GC_BGD
    box = np.s_[0:115, 590:1160]
    sub = np.ascontiguousarray(g[box])
    cv2.grabCut(np.ascontiguousarray(rgb[box][..., ::-1]), sub, None, np.zeros((1, 65)), np.zeros((1, 65)), 5, cv2.GC_INIT_WITH_MASK)
    plate = np.where((sub == cv2.GC_FGD) | (sub == cv2.GC_PR_FGD), 255, 0).astype(np.uint8)
    alpha[box] = np.maximum(alpha[box], cv2.GaussianBlur(plate, (3, 3), 0))
    return Image.fromarray(np.dstack([rgb, alpha]))


save(cut_panels(base), 'panels.webp')


def lift(a, box, name=None, size=None):
    """The picture painted on a button, separated from the button by colour (GrabCut)."""
    x0, y0, x1, y1 = box
    p = 14                                               # ring of sure background around it
    rgb = np.clip(a[max(y0 - p, 0):y1 + p, x0 - p:x1 + p], 0, 255).astype(np.uint8)
    top = min(p, y0)
    g = np.full(rgb.shape[:2], cv2.GC_BGD, np.uint8)
    g[top:top + y1 - y0, p:p + x1 - x0] = cv2.GC_PR_FGD
    cv2.grabCut(np.ascontiguousarray(rgb[..., ::-1]), g, None, np.zeros((1, 65)), np.zeros((1, 65)), 8, cv2.GC_INIT_WITH_MASK)
    m = ((g == cv2.GC_FGD) | (g == cv2.GC_PR_FGD)).astype(np.uint8)
    m = cv2.morphologyEx(m, cv2.MORPH_OPEN, np.ones((3, 3), np.uint8))
    n, lab, st, _ = cv2.connectedComponentsWithStats(m)
    m = np.isin(lab, [i for i in range(1, n) if st[i, cv2.CC_STAT_AREA] > 90]).astype(np.uint8)
    cs, _ = cv2.findContours(m, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_NONE)
    m = cv2.drawContours(np.zeros_like(m), cs, -1, 1, -1)
    im = Image.fromarray(np.dstack([rgb, cv2.GaussianBlur(m * 255., (3, 3), 0)]).astype(np.uint8))
    if name:
        im = im.crop(im.getbbox())
        save(im, name, 92, (round(im.width * size / im.height), size))
    return im


# Category buttons: an empty gold and blue plate (stretched by CSS border-image) and the four icons
tabs = load('tabs.webp')
plain = tabs.copy()
for x0 in (11, 509, 1006, 1503):
    clean(plain, x0 + 32, 238, x0 + 462, 412, pad=5, blur=3)
for name, x0 in (('tab_gold.webp', 11), ('tab_blue.webp', 509)):
    m = Image.new('L', (490 * 2, 204 * 2), 0)
    ImageDraw.Draw(m).rounded_rectangle((2, 2, 978, 405), 104, fill=255)
    sprite(plain[230:434, x0:x0 + 490], name, m.resize((490, 204), Image.LANCZOS), (260, 108), 92)
lift(tabs, (40, 243, 217, 393), 'tab_all.webp', 84)
lift(tabs, (543, 247, 695, 393), 'tab_attack.webp', 84)
lift(tabs, (1033, 246, 1172, 396), 'tab_defense.webp', 84)
lift(tabs, (1541, 243, 1700, 394), 'tab_support.webp', 84)

# Battle chat bar (2000x200 of the picture, shown about 720 px wide)
src = Image.open(HERE / 'src/chat_bar.webp').convert('RGBA').crop((0, 243, 2000, 443))
alpha = np.asarray(src)[..., 3].astype(np.float32)
bar = np.asarray(src)[..., :3].astype(np.float32).copy()
Y = 243
clean(bar, 436, 320 - Y, 1232, 384 - Y, pad=6, blur=5)   # placeholder
side = np.median(bar[:, 366:374], axis=1)[:, None]        # "Đội": the plate right of it goes on
bar[310 - Y:378 - Y, 207:368] = side[310 - Y:378 - Y]
noicon = bar.copy()
noicon[291 - Y:408 - Y, 100:366] = side[291 - Y:408 - Y]
tank = lift(bar, (88, 294 - Y, 207, 390 - Y))
OUT2 = OUT.parent / 'battle_chat'
OUT2.mkdir(exist_ok=True)
Image.fromarray(np.dstack([np.clip(bar, 0, 255), np.where(alpha < 12, 0, alpha)]).astype(np.uint8)).resize((1500, 150), Image.LANCZOS).save(OUT2 / 'bar.webp', quality=92, method=6)


# Buttons without their caption
def button(src, poly, tx0, tx1, y0=770, y1=838):
    a = src.copy()
    clean(a, tx0, y0, tx1, y1, pad=8, blur=3)
    x = [p[0] for p in poly]
    box = (min(x), 754, max(x), 860)
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).crop(box)
    m = Image.new('L', (im.width * 4, im.height * 4), 0)
    ImageDraw.Draw(m).polygon([((px - box[0]) * 4, (py - box[1]) * 4) for px, py in poly], fill=255)
    im.putalpha(m.resize(im.size, Image.LANCZOS).filter(ImageFilter.GaussianBlur(.8)))
    return im


def tint(im, hue=None, sat=1.0, val=1.0):
    a = np.asarray(im).astype(np.float32) / 255
    rgb, al = a[..., :3], a[..., 3:]
    mx, mn = rgb.max(-1), rgb.min(-1)
    d = np.where(mx - mn == 0, 1, mx - mn)
    h = np.select([mx == rgb[..., 0], mx == rgb[..., 1]],
                  [((rgb[..., 1] - rgb[..., 2]) / d) % 6, (rgb[..., 2] - rgb[..., 0]) / d + 2],
                  (rgb[..., 0] - rgb[..., 1]) / d + 4) / 6
    s = np.where(mx == 0, 0, (mx - mn) / np.where(mx == 0, 1, mx)) * sat
    if hue is not None:
        h = hue(h)
    v = mx * val
    i = np.floor(h * 6).astype(int) % 6
    f = h * 6 - np.floor(h * 6)
    p, q, t = v * (1 - s), v * (1 - f * s), v * (1 - (1 - f) * s)
    out = np.stack([np.choose(i, [v, q, p, p, t, v]), np.choose(i, [t, v, v, q, p, p]),
                    np.choose(i, [p, p, t, v, v, q])], -1)
    return Image.fromarray((np.clip(np.concatenate([out, al], -1), 0, 1) * 255).astype(np.uint8))


gold = button(mine, [(604, 806), (640, 757), (1132, 757), (1169, 806), (1132, 856), (640, 856)], 712, 1086)
blue = button(enemy, [(573, 803), (616, 755), (1158, 755), (1201, 803), (1158, 852), (616, 852)], 700, 1072, 768, 838)
save(gold, 'btn_gold.webp', 92)
save(tint(gold, lambda h: (h * .28 - .015) % 1, 1.0, .95), 'btn_red.webp', 92)
save(blue, 'btn_blue.webp', 92)
save(tint(blue, None, .38, .72), 'btn_idle.webp', 92)

# Skin showroom: the painted tank goes, light rings go back on the floor.
room = skin[188:552, 485:1287].copy()
h, w = room.shape[:2]
clean(room, 150, 8, 660, 62, blur=3)                     # caption
flat_y = 250
k = room.copy()
clean(k, 214, 48, 640, flat_y, pad=6, blur=9)
room[:, :182] = room[:, :-183:-1]                          # the right hologram on both sides
k[:, :182] = room[:, :182]
# keep the two holograms, blend the filled centre in softly
mask = Image.new('L', (w, h), 0)
ImageDraw.Draw(mask).rounded_rectangle((222, 50, 622, 262), 40, fill=255)
mask = np.asarray(mask.filter(ImageFilter.GaussianBlur(9))).astype(np.float32)[..., None] / 255
floor = np.array([10, 32, 96], np.float32)
k[flat_y:] = floor
room = room * (1 - mask) + k * mask
room[250:] = np.array([3, 14, 62], np.float32)           # skin cards sit here
im = Image.fromarray(np.clip(room, 0, 255).astype(np.uint8))
glow = Image.new('RGBA', (w * 2, h * 2), (0, 0, 0, 0))
g = ImageDraw.Draw(glow)
for rx, ry, col, wd in ((330, 52, (178, 92, 255, 235), 5), (268, 41, (64, 214, 255, 245), 8),
                        (214, 32, (64, 214, 255, 190), 4), (160, 23, (160, 240, 255, 150), 3)):
    g.ellipse((802 - 2 * rx, 2 * (212 - ry), 802 + 2 * rx, 2 * (212 + ry)), outline=col, width=wd * 2)
soft = glow.filter(ImageFilter.GaussianBlur(14))
im = im.convert('RGBA')
disc = Image.new('RGBA', (w * 2, h * 2), (0, 0, 0, 0))
ImageDraw.Draw(disc).ellipse((802 - 660, 2 * 160, 802 + 660, 2 * 264), fill=(12, 44, 130, 215))
for layer in (disc.filter(ImageFilter.GaussianBlur(10)), soft, soft, glow.filter(ImageFilter.GaussianBlur(1.6))):
    im.alpha_composite(layer.resize((w, h), Image.LANCZOS))
save(im.convert('RGB'), 'room.webp', 86)


# Tank card backgrounds, 2x
def tile(name, ring, tint_):
    W, H, S = 296, 248, 2
    y = np.linspace(0, 1, H * S)[:, None]
    x = np.linspace(-1, 1, W * S)[None, :]
    a = np.zeros((H * S, W * S, 3), np.float32)
    up = np.exp(-((x / .75) ** 2 + ((y - .42) / .42) ** 2))[..., None]
    a[:] = np.array([2, 16, 66]) + up * np.array(tint_)
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).convert('RGBA')
    lay = Image.new('RGBA', im.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(lay)
    cx, cy = W * S // 2, int(H * S * .74)
    for rx, ry, al, wd in ((262, 78, 235, 8), (226, 62, 130, 5), (180, 46, 200, 5)):
        d.ellipse((cx - rx, cy - ry, cx + rx, cy + ry), outline=(*ring, al), width=wd)
    rng = np.random.default_rng(3)
    for _ in range(26):
        px, hh = rng.integers(40, W * S - 40), int(rng.integers(20, 110))
        py = int(cy - rng.integers(0, 190))
        d.line((px, py, px, py - hh), fill=(*ring, int(rng.integers(40, 130))), width=3)
    disc = Image.new('RGBA', im.size, (0, 0, 0, 0))
    ImageDraw.Draw(disc).ellipse((cx - 250, cy - 72, cx + 250, cy + 72), fill=(*ring, 70))
    for l in (disc.filter(ImageFilter.GaussianBlur(12)), lay.filter(ImageFilter.GaussianBlur(12)), lay):
        im.alpha_composite(l)
    save(im.convert('RGB').resize((W, H), Image.LANCZOS), name, 86)


tile('tile_blue.webp', (70, 200, 255), (4, 60, 150))
tile('tile_violet.webp', (150, 150, 255), (92, 30, 170))
tile('tile_gold.webp', (255, 214, 90), (30, 60, 140))

# Map panel (469x134): the island art of the battle loading screen, cut to the panel's shape
(OUT / 'maps').mkdir(exist_ok=True)
for path in sorted((OUT.parent / 'battle_loading').glob('pvp_bg_*.jpg')):
    im = Image.open(path).convert('RGB').crop((40, 110, 1240, 453)).resize((938, 268), Image.LANCZOS)
    im.save(OUT / 'maps' / (path.stem.replace('pvp_bg_', '') + '.webp'), quality=82, method=6)

# The channel button in "both teams" colours, laid over the baked gold one
x0, y0, x1, y1 = 76, 291 - Y, 395, 408 - Y
plate = Image.fromarray(np.clip(noicon[y0:y1, x0:x1], 0, 255).astype(np.uint8)).convert('RGBA')
m = Image.new('L', (plate.width * 2, plate.height * 2), 0)
ImageDraw.Draw(m).rounded_rectangle((5, 5, plate.width * 2 - 9, plate.height * 2 - 9), 44, fill=255)
plate.putalpha(m.resize(plate.size, Image.LANCZOS))
plate = tint(plate, lambda h: (h + .27) % 1, .85, .98)
layer = Image.new('RGBA', src.size, (0, 0, 0, 0))
layer.paste(tank, (88 - 14, 294 - Y - 14))
plate.alpha_composite(layer.crop((x0, y0, x1, y1)))
plate.resize((round(plate.width * .75), round(plate.height * .75)), Image.LANCZOS).save(OUT2 / 'channel_all.webp', quality=92, method=6)
print('battle_chat', [(f.name, f.stat().st_size // 1024) for f in OUT2.iterdir()])
