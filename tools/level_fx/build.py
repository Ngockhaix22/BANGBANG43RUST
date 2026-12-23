"""Animated WebP of the six level-badge effects, drawn from the original Flash files (read only).

Lists show many badges at once and one Flash player per badge is far too slow there.
Each movie is a 14-frame timeline without scripts. Frame n is rendered by Ruffle from a
one-frame copy of the movie (the ShowFrame tags before n removed), at twice the size.
Effects 1-3 are placed with the overlay blend mode, which is black on an empty stage: they are drawn
plainly here and `m8_assets.js` blends them with the badge (CSS mix-blend-mode).

  python build.py http://127.0.0.1:8190      (a running local server, for its copy of Ruffle)
"""
import base64, io, json, pathlib, struct, subprocess, sys, tempfile
from PIL import Image

HERE = pathlib.Path(__file__).parent
WWW = pathlib.Path('D:/BANGBANG/www')
OUT = HERE.parents[1] / 'web_override/html5/level_fx'


def frames(data):
    """One single-frame movie per frame of an uncompressed SWF."""
    assert data[:3] == b'FWS'
    p = 8 + (5 + (data[8] >> 3) * 4 + 7) // 8
    rate, count = struct.unpack('<HH', data[p:p + 4])
    head, tags, p = data[:p], [], p + 4
    while p < len(data):
        start, code = p, struct.unpack('<H', data[p:p + 2])[0]
        size, p = code & 63, p + 2
        if size == 63:
            size, p = struct.unpack('<I', data[p:p + 4])[0], p + 4
        p += size
        raw = data[start:p]
        if code >> 6 == 70 and raw[3 if code & 63 != 63 else 7] & 6 == 2 and raw[-1] == 13:  # PlaceObject3, overlay
            raw = raw[:-1] + b'\0'
        tags.append((code >> 6, raw))
    for wanted in range(1, count + 1):
        body, seen = b'', 0
        for code, raw in tags:
            if code == 1:
                seen += 1
                if seen < wanted:
                    continue
                body += raw + b'\0\0'
                break
            body += raw
        movie = head + struct.pack('<HH', rate, 1) + body
        yield movie[:4] + struct.pack('<I', len(movie)) + movie[8:]


assets = json.loads((WWW / 'html5/m83_presentation_catalog.json').read_text('utf-8'))['assets']
jobs = []
for n in range(1, 7):
    movie = assets[f'chrome.charLevelEffect{n}']['nativeMovie']
    x0, y0, x1, y1 = movie['viewport']
    data = (WWW / movie['url'].lstrip('/')).read_bytes()
    jobs.append({'n': n, 'w': (x1 - x0) * 2, 'h': (y1 - y0) * 2,
                 'swf': [base64.b64encode(f).decode() for f in frames(data)]})
with tempfile.TemporaryDirectory() as tmp:
    tmp = pathlib.Path(tmp)
    (tmp / 'jobs.json').write_text(json.dumps(jobs))
    subprocess.run(['node', str(HERE / 'render.mjs'), str(tmp), sys.argv[1]], check=True)
    OUT.mkdir(exist_ok=True)
    for job in jobs:
        sheet, w, h = Image.open(io.BytesIO((tmp / f"{job['n']}.png").read_bytes())).convert('RGBA'), job['w'], job['h']
        shots = [sheet.crop((i % 5 * w, i // 5 * h, i % 5 * w + w, i // 5 * h + h)) for i in range(len(job['swf']))]
        file = OUT / f"level_fx_{job['n']}.webp"
        shots[0].save(file, save_all=True, append_images=shots[1:], duration=42, loop=0, quality=88, method=6, minimize_size=True)
        print(file.name, shots[0].size, len(shots), file.stat().st_size, 'bytes')
