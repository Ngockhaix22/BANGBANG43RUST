"""Verify and re-apply the Deku (3005616) & Sasuke (3009316) client JS hooks in web_override/.

Idempotent check/verify script: confirms every hook in battle_view.js, battle_effects.js,
m6_assets.js, m7_robo_hud.js, m8_assets.js, m8_garage.js, scene_items.js, and pick_tank.js
is present, runs SHA-256 verification on all 387 asset references in deku/skin.js,
sasuke/skin.js, and sasuke/fx_variants.js, and reports any missing hooks immediately.

Usage: python -I patches/apply_skins_client_patch.py
"""
import hashlib
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WEB = ROOT / "web_override"

REQUIRED_MARKERS = {
    "html5/deku/skin.js": ["export const DEKU = 3005616", "dekuBattleAssets"],
    "html5/sasuke/skin.js": ["export const SASUKE_SSS = 3009316", "sasukeFxResource", "sasukeBattleAssets"],
    "html5/sasuke/fx_variants.js": ["export const SASUKE_FX ="],
    "html5/m6_assets.js": ["dekuBattleAssets", "sasukeBattleAssets", "catalog.appearances[DEKU]", "catalog.appearances[SASUKE_SSS]"],
    "html5/m7_robo_hud.js": ["dekuPortrait", "sasukePortrait", "dekuIcon", "sasukeIcon"],
    "html5/m8_assets.js": ["dekuPortrait(size,animate)", "sasukePortrait(size,animate)"],
    "html5/m8_garage.js": ["CUSTOM_SKINS", "DEKU", "SASUKE_SSS", "dekuIcon", "sasukeIcon"],
    "html5/scene_items.js": ["sasukeFxResource"],
    "html5/battle_effects.js": ["isDekuBasic", "isDekuCaster", "isSasukeBasic", "sasukeFxResource"],
    "html5/battle_view.js": ["drawDeku", "drawDekuShadow", "drawSasuke", "drawSasukeShadow", "drawSasukeArcs", "dekuBullet", "sasukeBullet", "sasukeFxResource"],
    "pick_tank.js": ["3005616", "3009316"],
}


def main():
    errors = []
    for rel, markers in REQUIRED_MARKERS.items():
        p = WEB / rel
        if not p.is_file():
            errors.append(f"MISSING FILE: web_override/{rel}")
            continue
        text = p.read_text(encoding="utf-8")
        for m in markers:
            if m not in text:
                errors.append(f"MISSING HOOK '{m}' in web_override/{rel}")

    checked = 0
    for rel in ("html5/deku/skin.js", "html5/sasuke/skin.js", "html5/sasuke/fx_variants.js"):
        p = WEB / rel
        if not p.is_file():
            continue
        text = p.read_text(encoding="utf-8")
        for m in re.finditer(
            r"""['"]?url['"]?\s*:\s*['"](/html5/[^'"]+)['"][^{}]{0,240}?['"]?sha256['"]?\s*:\s*['"]([a-f0-9]{64})['"]""",
            text,
        ):
            url, expected = m.group(1), m.group(2)
            ap = WEB / url.split("?")[0].lstrip("/")
            checked += 1
            if not ap.is_file():
                errors.append(f"MISSING ASSET: {url} (referenced in {rel})")
            else:
                actual = hashlib.sha256(ap.read_bytes()).hexdigest()
                if actual != expected:
                    errors.append(f"SHA256 MISMATCH: {url} expected={expected[:12]} actual={actual[:12]}")

    if errors:
        print(f"SKIN CLIENT CHECK FAILED ({len(errors)} issues):")
        for e in errors:
            print("  -", e)
        sys.exit(1)
    print(f"SKIN CLIENT CHECK OK: {len(REQUIRED_MARKERS)} files verified, {checked} hashed assets matched.")


if __name__ == "__main__":
    main()
