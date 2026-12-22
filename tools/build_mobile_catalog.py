#!/usr/bin/env python3
"""Sinh catalog PvE rut gon cho dien thoai (KHONG mat du lieu).

  python -I tools/build_mobile_catalog.py <html5 goc> <thu muc xuat>

Doc m81314_assets_catalog.json, ghi m81314_mobile.generated.json (+ .gz).
- 'frames' lap lai mo ta anh hang chuc nghin lan -> bang asset chung + chuoi so theo doan.
- 'source.sha256' la ma cua catalog GOC: cac catalog khac ghim ma nay, nen PHAI sinh lai
  tren tung moi truong (local va VPS co catalog goc khac nhau). Khong chep file qua lai.
- m81314_mobile.rev.json chua phien ban; ghi SAU CUNG de client khong thay rev khi file chua co.
Client bung lai trong web_override/html5/m81314_assets.js.
"""
import gzip
import hashlib
import json
import os
import sys

SRC = "m81314_assets_catalog.json"
OUT = "m81314_mobile.generated.json"
REV = "m81314_mobile.rev.json"
FORMAT = 1
KEYS = ["sx", "sy", "w", "h", "offsetX", "offsetY", "sourceFrame", "empty", "url", "asset"]


def is_num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def packable(frames):
    return isinstance(frames, list) and len(frames) > 0 and all(
        isinstance(f, dict) and list(f) == KEYS and isinstance(f["empty"], bool)
        and isinstance(f["asset"], dict) and f["asset"].get("url") == f["url"]
        and all(is_num(f[k]) for k in KEYS[:7]) for f in frames)


def main():
    src_dir, out_dir = sys.argv[1], sys.argv[2]
    raw = open(os.path.join(src_dir, SRC), "rb").read()
    sha = hashlib.sha256(raw).hexdigest()
    catalog = json.loads(raw.decode("utf-8"))
    assets, index = [], {}
    stats = {"frames": 0, "runs": 0}

    def pack(frames):
        # Moi doan: [so khung, sx, sy, w, h, offsetX, offsetY, sourceFrame dau, empty, asset]
        out, prev, last = [], None, None
        for f in frames:
            key = json.dumps(f["asset"], ensure_ascii=False)
            if key not in index:
                index[key] = len(assets)
                assets.append(f["asset"])
            sig = [f[k] for k in KEYS[:6]] + [int(f["empty"]), index[key]]
            if sig == prev and f["sourceFrame"] == last + 1:
                out[-10] += 1
            else:
                out += [1, *sig[:6], f["sourceFrame"], sig[6], sig[7]]
                stats["runs"] += 1
            prev, last = sig, f["sourceFrame"]
        stats["frames"] += len(frames)
        return {"$frames": out}

    def walk(v):
        if isinstance(v, dict):
            return {k: pack(c) if k == "frames" and packable(c) else walk(c) for k, c in v.items()}
        if isinstance(v, list):
            return [walk(c) for c in v]
        return v

    catalog["derivedAssets"] = walk(catalog["derivedAssets"])
    body = json.dumps({"source": {"sha256": sha, "bytes": len(raw)}, "assets": assets, "catalog": catalog},
                      ensure_ascii=False, separators=(",", ":"))
    rev = hashlib.sha256(body.encode("utf-8")).hexdigest()[:10]
    data = ('{"format":%d,"rev":"%s",' % (FORMAT, rev) + body[1:]).encode("utf-8")
    gz = gzip.compress(data, 9, mtime=0)
    target = os.path.join(out_dir, OUT)
    # Ghi .gz truoc file chinh: nginx gzip_static khong duoc tra ban cu cho URL moi.
    rev_blob = json.dumps({"rev": rev, "source": sha}).encode()
    for path, blob in ((target + ".gz", gz), (target, data), (os.path.join(out_dir, REV), rev_blob)):
        with open(path + ".tmp", "wb") as fh:
            fh.write(blob)
        os.replace(path + ".tmp", path)
    print("OK rev=%s goc=%s\n  %.1fMB -> %.1fMB, gz %.2fMB -> %.2fMB; %d khung, %d doan, %d anh" % (
        rev, sha[:12], len(raw) / 1048576, len(data) / 1048576,
        len(gzip.compress(raw, 6)) / 1048576, len(gz) / 1048576, stats["frames"], stats["runs"], len(assets)))


if __name__ == "__main__":
    main()
