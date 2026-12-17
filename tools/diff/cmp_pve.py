import json
import sys

with open('py_out.json', encoding='utf-8') as f:
    py = json.load(f)
with open('rs_out.json', encoding='utf-8') as f:
    rs = json.load(f)

pp, rp = py['packets'], rs['packets']
if pp != rp:
    n = min(len(pp), len(rp))
    i = next((i for i in range(n) if pp[i] != rp[i]), n)
    print(f'packet mismatch at {i}; python={len(pp)} rust={len(rp)}')
    if i < n:
        print('python:', pp[i])
        print('rust:  ', rp[i])
    sys.exit(1)
if py['actors'] != rs['actors']:
    print('actor state mismatch')
    print('python:', py['actors'])
    print('rust:  ', rs['actors'])
    sys.exit(1)
print(f'identical: {len(pp)} packets, {len(py["actors"])} actors')
