#!/bin/bash
# Fast incremental VPS deploy for Bang Bang 43 Rust Server.
# - Compares local D:\BANGBANG_RUST vs VPS by SHA-256 and uploads ONLY changed files
#   (preserving untouched .rs mtimes so Cargo incremental release cache stays warm!).
# - If only web_override/ changed: finishes in ~2-3 seconds with ZERO Rust rebuild & ZERO downtime.
# - If Rust/Cargo files changed: hot-backups VPS DB, runs fast incremental release build,
#   restarts bangbang.service, and verifies live HTTP 200 health.
#
# Usage (Git Bash):
#   tools/deploy_vps.sh [--force-build]
set -euo pipefail

MAIN=/d/BANGBANG_RUST
VPS_HOST="${VPS_HOST:-root@160.250.180.219}"
VPS_DIR="${VPS_DIR:-/home/bb43srv/bangbang_rust}"
FORCE_BUILD=0
for arg in "$@"; do
  case "$arg" in
    --force-build) FORCE_BUILD=1 ;;
  esac
done

T0=$(date +%s)
cd "$MAIN"

# 1. Fetch remote SHA-256 manifest in 1 fast SSH call
REMOTE_MANIFEST=$(ssh -o BatchMode=yes "$VPS_HOST" "python3 - '$VPS_DIR'" <<'PY'
import os, sys, hashlib, json
base = sys.argv[1]
roots = ["src", "web_override"]
top = ["Cargo.toml", "Cargo.lock", "build.rs"]
res = {}
def hash_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()
for tf in top:
    p = os.path.join(base, tf)
    if os.path.isfile(p):
        res[tf] = hash_file(p)
for r in roots:
    rp = os.path.join(base, r)
    if not os.path.isdir(rp):
        continue
    for dp, dns, fns in os.walk(rp):
        dns[:] = [d for d in dns if d not in ("downloads", "out", "__pycache__")]
        for fn in fns:
            if fn.endswith((".bak", ".generated.json", ".generated.json.gz", "m81314_mobile.rev.json")):
                continue
            full = os.path.join(dp, fn)
            rel = os.path.relpath(full, base).replace("\\", "/")
            res[rel] = hash_file(full)
print(json.dumps(res))
PY
)

# 2. Compute exact changed file list locally
CHANGED_LIST_FILE="/tmp/bb_vps_changed_$$.txt"
trap 'rm -f "$CHANGED_LIST_FILE"' EXIT

DIFF_INFO=$(REMOTE_MANIFEST="$REMOTE_MANIFEST" python - "$MAIN" "$CHANGED_LIST_FILE" <<'PY'
import os, sys, hashlib, json
base, out_path = sys.argv[1], sys.argv[2]
remote = json.loads(os.environ["REMOTE_MANIFEST"])
roots = ["src", "web_override"]
top = ["Cargo.toml", "Cargo.lock", "build.rs"]

def hash_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()

changed = []
rust_changed = False
for tf in top:
    p = os.path.join(base, tf)
    if os.path.isfile(p) and remote.get(tf) != hash_file(p):
        changed.append(tf)
        rust_changed = True
for r in roots:
    rp = os.path.join(base, r)
    if not os.path.isdir(rp):
        continue
    for dp, dns, fns in os.walk(rp):
        dns[:] = [d for d in dns if d not in ("downloads", "out", "__pycache__")]
        for fn in fns:
            if fn.endswith((".bak", ".generated.json", ".generated.json.gz", "m81314_mobile.rev.json")):
                continue
            full = os.path.join(dp, fn)
            rel = os.path.relpath(full, base).replace("\\", "/")
            if remote.get(rel) != hash_file(full):
                changed.append(rel)
                if rel.endswith(".rs"):
                    rust_changed = True

with open(out_path, "w", encoding="utf-8", newline="\n") as f:
    for rel in changed:
        f.write(rel + "\n")

print(f"UPLOAD_COUNT={len(changed)}")
print(f"RUST_CHANGED={1 if rust_changed else 0}")
PY
)
eval "$DIFF_INFO"
echo "[deploy] changed_files=$UPLOAD_COUNT rust_changed=$RUST_CHANGED force_build=$FORCE_BUILD"

# 3a. Runs BEFORE the upload: once a new override is on disk the index hands out its ?v=ov-<hash>
# URL at once, and Cloudflare would cache the stock file under that URL for 30 days.
# Ensure nginx proxies all web_override HTML5 JS/Kurama assets & halo JSON catalogs on BOTH / and /html5/
LOCAL_OV=$(cd "$MAIN/web_override/html5" && ls *.js | sed 's/\.js$//' | tr '\n' ' ')
ssh -o BatchMode=yes "$VPS_HOST" "python3 - $LOCAL_OV" <<'PY'
import pathlib, re, subprocess, sys

cfg_path = pathlib.Path('/etc/nginx/sites-available/bangbang')
if cfg_path.is_file():
    orig = cfg_path.read_text(encoding='utf-8')
    # Every JS override that exists in web_override/html5 must be proxied to Rust; otherwise
    # nginx serves the stock file from /home/bb43srv/bangbang/www and the override is ignored.
    base_names = {'battle_input', 'battle_view', 'fvn_events', 'm6_assets', 'm7_robo_hud', 'm8_assets',
                  'm812_halos', 'm81327_pve_room', 'm81332_economy_protocol', 'm81332_economy_ui',
                  'm81337_rooms_ui', 'm81343_guild_skills', 'm81_guild_members', 'm81_guild_move',
                  'm81_military', 'm81_profile', 'm82_leaderboard', 'm83_battle_halo', 'm84_flow',
                  'm84_profile', 'm84_shop', 'm85_tank_ui', 'm8_account_ui', 'm8_garage', 'm8_ui',
                  'tank_appearance', 'tank_level_evolution'}
    ov_dir = pathlib.Path('/home/bb43srv/bangbang_rust/web_override/html5')
    if ov_dir.is_dir():
        base_names |= {f.stem for f in ov_dir.glob('*.js') if re.fullmatch(r'[A-Za-z0-9_]+', f.stem)}
    base_names |= {n for n in sys.argv[1:] if re.fullmatch(r'[A-Za-z0-9_]+', n)}
    js_alt = '|'.join(sorted(base_names))
    skin_dirs = {'kurama', 'deku', 'sasuke', 'trieuvan'}
    if ov_dir.is_dir():
        skin_dirs |= {d.name for d in ov_dir.iterdir() if d.is_dir() and re.fullmatch(r'[A-Za-z0-9_]+', d.name) and d.name != 'assets_fvn'}
    skin_alt = '|'.join(sorted(skin_dirs))
    new_block = '''    location ~ ^/(?:html5/)?(?:(?:''' + skin_alt + ''')/.+|(?:''' + js_alt + ''')\\.js|m81332_economy\\.css|(?:m812_halo_catalog|m83_presentation_catalog|m83_battle_halo_catalog)\\.json)$ {
        proxy_pass http://127.0.0.1:18083;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host $http_host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }'''
    pattern = re.compile(
        r'    location ~ \^/(?:\(\?:html5/\)\?|html5/)\(\?:[^\n]*m8_account_ui[^\n]*\)\$ \{\n.*?\n    \}',
        re.S,
    )
    if pattern.search(orig):
        s = pattern.sub(new_block, orig, count=1)
        if s != orig:
            cfg_path.write_text(s, encoding='utf-8')
            subprocess.run(['nginx', '-t'], check=True)
            subprocess.run(['systemctl', 'reload', 'nginx'], check=True)
            print('[deploy] nginx updated & reloaded for root + /html5/ overrides, halos & kurama!')
        else:
            print('[deploy] nginx root + /html5/ override proxy already up to date')
    else:
        print('[deploy] WARN: nginx override location block not matched; please inspect /etc/nginx/sites-available/bangbang')
PY

# 3b. Phone-only PvE catalog: generated from the VPS's OWN stock catalog (its sha256 is pinned by
# the other catalogs and differs from the local one), so it is never uploaded.
# Skipped when it already matches. Phones fall back to the full catalog when it is absent.
scp -q -o BatchMode=yes "$MAIN/tools/build_mobile_catalog.py" "$VPS_HOST:/tmp/bb_build_mobile_catalog.py"
ssh -o BatchMode=yes "$VPS_HOST" "bash -s" <<'REMOTE'
set -euo pipefail
W=/home/bb43srv/bangbang/www/html5
OUT="$W/m81314_mobile.generated.json"
SHA=$(sha256sum "$W/m81314_assets_catalog.json" | cut -d' ' -f1)
if [ -f "$OUT" ] && [ -f "$OUT.gz" ] && grep -qs "$SHA" "$W/m81314_mobile.rev.json"; then
  echo "[deploy] mobile catalog already up to date"
else
  rm -f "$W/m81314_mobile.rev.json"
  nice -n 10 python3 -I /tmp/bb_build_mobile_catalog.py "$W" "$W"
  chown bb43srv:bb43srv "$OUT" "$OUT.gz" "$W/m81314_mobile.rev.json"
fi
rm -f /tmp/bb_build_mobile_catalog.py
REMOTE

# 3c. Upload ONLY changed files (no untouched mtimes dirtied!)
if [ "$UPLOAD_COUNT" -gt 0 ]; then
  echo "[deploy] uploading $UPLOAD_COUNT changed file(s)..."
  tar -czf - -T "$CHANGED_LIST_FILE" | ssh -o BatchMode=yes "$VPS_HOST" \
    "tar -xzmf - -C '$VPS_DIR' && chown -R bb43srv:bb43srv '$VPS_DIR/src' '$VPS_DIR/web_override' '$VPS_DIR/Cargo.toml' '$VPS_DIR/Cargo.lock' '$VPS_DIR/build.rs'"
  echo "[deploy] upload done"
fi

# 4. Build & restart ONLY when Rust/Cargo changed (or --force-build)
if [ "$RUST_CHANGED" = "1" ] || [ "$FORCE_BUILD" = "1" ]; then
  echo "[deploy] backing up VPS DB & running incremental release build..."
  ssh -o BatchMode=yes "$VPS_HOST" "bash -s" <<'REMOTE'
set -euo pipefail
VPS_DIR=/home/bb43srv/bangbang_rust
mkdir -p "$VPS_DIR/backups"
TS=$(date +%Y%m%d_%H%M%S)
python3 - "$VPS_DIR" "$TS" <<'PY'
import sqlite3, sys
d, ts = sys.argv[1], sys.argv[2]
src = sqlite3.connect(f'{d}/data/bangbang.sqlite3')
dst = sqlite3.connect(f'{d}/backups/bangbang_pre_deploy_{ts}.sqlite3')
src.backup(dst)
dst.close()
src.close()
print(f"DB_BACKUP_OK: bangbang_pre_deploy_{ts}.sqlite3")
PY
# Keep only the 5 most recent pre_deploy backups to save VPS disk space
ls -1t "$VPS_DIR"/backups/bangbang_pre_deploy_*.sqlite3 2>/dev/null | tail -n +6 | xargs -r rm -f
cd "$VPS_DIR"
export PATH="$HOME/.cargo/bin:/usr/local/cargo/bin:$PATH"
cargo build --release --bin bangbang_server
chown -R bb43srv:bb43srv "$VPS_DIR/target" "$VPS_DIR/backups"
systemctl restart bangbang.service
sleep 2
systemctl is-active bangbang.service
python3 - <<'PY'
import urllib.request
for path in ['/html5/', '/login_override/admin/panel.js']:
    with urllib.request.urlopen('http://127.0.0.1:18083' + path, timeout=5) as r:
        print(f'HEALTH_OK {r.status} {path}')
PY
REMOTE
else
  echo "[deploy] assets-only sync: ZERO Rust rebuild, ZERO server restart!"
fi

T1=$(date +%s)
echo "[deploy] DONE in $((T1 - T0))s"
