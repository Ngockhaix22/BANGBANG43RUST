import json
import sys

with open('py_out.json', encoding='utf-8') as f:
    py = json.load(f)
with open('rs_out.json', encoding='utf-8') as f:
    rs = json.load(f)
if py == rs:
    print(f'identical: {len(py)} ranked bot loadouts')
    raise SystemExit(0)
for key in sorted(set(py) | set(rs)):
    if py.get(key) != rs.get(key):
        print(f'first mismatch: {key}')
        p, r = py.get(key), rs.get(key)
        for field in sorted(set(p or {}) | set(r or {})):
            if (p or {}).get(field) != (r or {}).get(field):
                pv, rv = (p or {}).get(field), (r or {}).get(field)
                print(f'  {field}: python={str(pv)[:180]} rust={str(rv)[:180]}')
                if isinstance(pv, list) and isinstance(rv, list):
                    i = next((i for i, pair in enumerate(zip(pv, rv)) if pair[0] != pair[1]), min(len(pv), len(rv)))
                    print(f'    first list difference at {i}; lengths {len(pv)} / {len(rv)}')
        break
sys.exit(1)
