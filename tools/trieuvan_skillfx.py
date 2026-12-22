"""Install the Triệu Vân SSS skill effects (TrieuVan_SieuPham_FX.zip) into web_override/html5/trieuvan.

Input: the unzipped pack (default D:/BANGBANG/assets/trieuvan_skin_design/fx_v1) with fx/<name>.json + .png
(same descriptor format as the game's derived SWF atlases) and icon/*.jpg.
Output:
  trieuvan/fx/<name>.webp   atlases re-encoded as lossy WebP (alpha kept) — much lighter than PNG
  trieuvan/fx/bullet_zhaoyun01.png  basic bullet, stays PNG (battle store only treats bare .png URLs as images)
  trieuvan/icon/*.jpg       skill + buff icons
  trieuvan/fx_variants.js   TRIEUVAN_FX keyed by the native file name, every image with sha256 + bytes

Usage: python -I tools/trieuvan_skillfx.py [pack_dir]
"""
import hashlib, json, shutil, sys
from pathlib import Path
from PIL import Image

PACK = Path(sys.argv[1] if len(sys.argv) > 1 else 'D:/BANGBANG/assets/trieuvan_skin_design/fx_v1')
DIR = Path(__file__).resolve().parent.parent / 'web_override' / 'html5' / 'trieuvan'
VER = 1
QUALITY = 88

def sha(p): return hashlib.sha256(p.read_bytes()).hexdigest()

(DIR / 'fx').mkdir(parents=True, exist_ok=True)
(DIR / 'icon').mkdir(exist_ok=True)
variants, total = {}, 0
for js in sorted((PACK / 'fx').glob('*.json')):
    d = json.loads(js.read_text(encoding='utf8'))
    src = PACK / 'fx' / (js.stem + '.png')
    out = DIR / 'fx' / (js.stem + '.webp')
    Image.open(src).convert('RGBA').save(out, 'WEBP', quality=QUALITY, alpha_quality=90, method=6)
    a = d['asset']
    new = {**a, 'url': f'/html5/trieuvan/fx/{out.name}?v={VER}', 'sha256': sha(out), 'bytes': out.stat().st_size,
           'category': 'derived-swf-atlas'}

    def swap(o):  # the atlas URL is repeated in assets[] and in every frame: retarget each copy
        if isinstance(o, list): return [swap(x) for x in o]
        if not isinstance(o, dict): return o
        r = {k: swap(v) for k, v in o.items()}
        if o.get('url') == a['url']:  # keep all other keys: frames also hold sx/sy/w/h/offsets
            r.update({k: new[k] for k in ('url', 'sha256', 'bytes') if k in o})
        return r
    geometry = lambda fr: [{k: v for k, v in f.items() if k not in ('url', 'asset')} for f in fr]
    before = geometry(d['frames'])
    d = swap(d)
    assert geometry(d['frames']) == before and all('w' in f for f in before), js.stem
    assert f'/html5/trieuvan/fx/{js.stem}.png' not in json.dumps(d), js.stem
    d['provenance'] = {**d.get('provenance', {}), 'variant': 3006716}
    variants[Path(d['sourceLogical']).name] = d
    total += out.stat().st_size
    print(f'{js.stem:22} {src.stat().st_size//1024:5} KB png -> {out.stat().st_size//1024:5} KB webp')
b = PACK / 'fx' / 'bullet_zhaoyun01.png'
if b.exists():
    dst = DIR / 'fx' / b.name
    shutil.copy2(b, dst)
    w, h = Image.open(dst).size
    variants['bullet_zhaoyun01.png'] = {'png': {'url': f'/html5/trieuvan/fx/{b.name}', 'width': w, 'height': h,
                                                 'sha256': sha(dst), 'bytes': dst.stat().st_size, 'exists': True,
                                                 'category': 'original'}}
    total += dst.stat().st_size
for ic in sorted((PACK / 'icon').glob('*.jpg')):
    shutil.copy2(ic, DIR / 'icon' / ic.name)
(DIR / 'fx_variants.js').write_text(
    '// Triệu Vân SSS skill effects (TrieuVan_SieuPham_FX.zip), keyed by native file name. Built by tools/trieuvan_skillfx.py.\n'
    '// Every image carries sha256 (battle store refuses images without it); the bullet keeps a bare .png URL.\n'
    'export const TRIEUVAN_FX = ' + json.dumps(variants, ensure_ascii=False, separators=(',', ':')) + ';\n', encoding='utf8')
print('total', total // 1024, 'KB,', len(variants), 'variants')
