"""Cut the white flag out of the vote mock-up. Usage: python cut_flag.py <mock.webp>"""
import sys
import numpy as np
from PIL import Image
im = Image.open(sys.argv[1]).convert('RGB')
k = im.size[0] / 1672
a = np.asarray(im.crop(tuple(round(v * k) for v in (124, 88, 322, 236)))).astype(float)
# The panel is dark blue: flag and pole are the pixels with strong red.
alpha = np.clip((a[..., 0] - 45) / 70, 0, 1)
bg = np.array([4, 26, 84.])
rgb = np.clip((a - bg * (1 - alpha[..., None])) / np.maximum(alpha[..., None], .05), 0, 255)
out = Image.fromarray(np.dstack([rgb, alpha * 255]).astype('uint8'), 'RGBA')
out = out.crop(out.getchannel('A').point(lambda v: 255 * (v > 20)).getbbox())
out.save('D:/BANGBANG_RUST/web_override/surrender/flag.webp', quality=92, method=6)
print(out.size)
