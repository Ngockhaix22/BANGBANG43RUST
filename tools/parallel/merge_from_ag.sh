#!/bin/bash
# Fast & safe merge gate: syncs changed files from D:\BANGBANG_RUST_AG into a persistent
# snapshot with the CLEAN main DB, runs cargo test ONCE, runs smart byte-diff checks
# (skips 40-tank diff when no combat/engine files changed; runs changed kits or full parallel
# diff when engine files changed; pass --full to force all kits), then copies ONLY modified
# files into D:\BANGBANG_RUST so Cargo incremental cache stays warm.
#
# Usage (Git Bash, from anywhere):
#   tools/parallel/merge_from_ag.sh [--apply] [--full]
set -euo pipefail

MAIN=/d/BANGBANG_RUST
AG=/d/BANGBANG_RUST_AG
SNAP="${TMPDIR:-/tmp}/bb_ag_snapshot_cache"

APPLY=0
FULL_DIFF=0
for arg in "$@"; do
  case "$arg" in
    --apply) APPLY=1 ;;
    --full) FULL_DIFF=1 ;;
  esac
done

mkdir -p "$SNAP"

# 1. Incremental sync AG -> SNAP (only writes changed files; deletes removed ones; preserves mtimes for Cargo cache!)
#    Also prints what changed between MAIN and AG so we know whether combat/engine diffs are needed.
CHANGE_REPORT=$(python - "$MAIN" "$AG" "$SNAP" <<'PY'
import os, sys, shutil, filecmp

main_dir, ag_dir, snap_dir = sys.argv[1], sys.argv[2], sys.argv[3]
roots = ["src", "tests", "tools", "fixtures", "web_override"]
top_files = ["Cargo.toml", "Cargo.lock", "build.rs"]

def iter_files(base):
    out = set()
    for tf in top_files:
        p = os.path.join(base, tf)
        if os.path.isfile(p):
            out.add(tf)
    for r in roots:
        rp = os.path.join(base, r)
        if not os.path.isdir(rp):
            continue
        for dirpath, dirnames, filenames in os.walk(rp):
            dirnames[:] = [d for d in dirnames if d not in ("target", ".diff_tmp", "__pycache__")]
            for fn in filenames:
                if fn.endswith(".bak"):
                    continue
                rel = os.path.relpath(os.path.join(dirpath, fn), base).replace("\\", "/")
                out.add(rel)
    return out

ag_files = iter_files(ag_dir)
snap_files = iter_files(snap_dir)

# Remove stale files in SNAP
for rel in sorted(snap_files - ag_files):
    p = os.path.join(snap_dir, rel)
    if os.path.isfile(p):
        os.remove(p)

# Copy only changed/new files AG -> SNAP
updated_snap = 0
for rel in sorted(ag_files):
    src = os.path.join(ag_dir, rel)
    dst = os.path.join(snap_dir, rel)
    if not os.path.isfile(dst) or not filecmp.cmp(src, dst, shallow=False):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(src, dst)
        updated_snap += 1

# Always mirror clean MAIN data/ and *.md into SNAP (only if changed)
main_data = os.path.join(main_dir, "data")
snap_data = os.path.join(snap_dir, "data")
os.makedirs(snap_data, exist_ok=True)
for fn in os.listdir(main_data):
    sp = os.path.join(main_data, fn)
    dp = os.path.join(snap_data, fn)
    if os.path.isfile(sp) and (not os.path.isfile(dp) or not filecmp.cmp(sp, dp, shallow=False)):
        shutil.copyfile(sp, dp)
for fn in os.listdir(main_dir):
    if fn.endswith(".md"):
        sp = os.path.join(main_dir, fn)
        dp = os.path.join(snap_dir, fn)
        if os.path.isfile(sp) and (not os.path.isfile(dp) or not filecmp.cmp(sp, dp, shallow=False)):
            shutil.copyfile(sp, dp)

# Classify changes between MAIN and AG
main_files = iter_files(main_dir)
changed = []
for rel in sorted(ag_files | main_files):
    mp = os.path.join(main_dir, rel)
    ap = os.path.join(ag_dir, rel)
    if not os.path.isfile(mp) or not os.path.isfile(ap) or not filecmp.cmp(mp, ap, shallow=False):
        changed.append(rel)

core_engine = False
changed_kits = []
rust_changed = False
for rel in changed:
    if rel.endswith(".rs") or rel in ("Cargo.toml", "Cargo.lock", "build.rs"):
        rust_changed = True
    if rel.startswith("src/engine/kits/") and rel.endswith(".rs") and rel != "src/engine/kits/mod.rs":
        changed_kits.append(rel)
    elif (
        rel.startswith("src/engine/")
        or rel in ("src/sixcube.rs", "src/protocol.rs", "src/bot.rs", "src/pve.rs")
        or rel.startswith("tools/diff/")
        or rel.startswith("fixtures/")
    ):
        core_engine = True

print(f"CHANGED_COUNT={len(changed)}")
print(f"UPDATED_SNAP={updated_snap}")
print(f"RUST_CHANGED={1 if rust_changed else 0}")
print(f"CORE_ENGINE={1 if core_engine else 0}")
print("CHANGED_KITS=" + ",".join(changed_kits))
PY
)
eval "$CHANGE_REPORT"
echo "[merge] changed_vs_main=$CHANGED_COUNT updated_snap=$UPDATED_SNAP rust=$RUST_CHANGED core_engine=$CORE_ENGINE kits=${CHANGED_KITS:-none}"

export CARGO_TARGET_DIR="$MAIN/target_ag_snapshot"
export TMPDIR="${TMPDIR:-/tmp}"

# 2. Run cargo test ONCE (only if Rust files changed or --full; still runs tests cleanly!)
if [ "$RUST_CHANGED" = "1" ] || [ "$FULL_DIFF" = "1" ]; then
  TEST_LOG="$TMPDIR/bb_merge_test.log"
  set +e
  (cd "$SNAP" && cargo test --offline) >"$TEST_LOG" 2>&1
  TEST_RC=$?
  set -e
  grep -E "FAILED|panicked|test result" "$TEST_LOG" | grep -v " 0 passed" || true
  if [ "$TEST_RC" -ne 0 ] || grep -q "FAILED" "$TEST_LOG"; then
    echo "MERGE BLOCKED: tests fail (see $TEST_LOG)"
    tail -n 40 "$TEST_LOG"
    exit 1
  fi
else
  echo "[merge] cargo test: skipped (no Rust files changed)"
fi

# 3. Smart byte-diff gate
fail=0
if [ "$FULL_DIFF" = "1" ] || [ "$CORE_ENGINE" = "1" ]; then
  echo "[merge] running FULL combat byte-diff suite (parallel)..."
  for p in "10000001 10000001" "10000001 10000001 script5.json"; do
    r=$(cd "$SNAP" && tools/diff/run_diff.sh $p 2>&1 | tail -1)
    echo "$p: $r"
    [[ $r == identical* ]] || fail=1
  done
  KIT_IDS=()
  for f in "$SNAP"/src/engine/kits/*.rs; do
    t=$(grep -o "^//! kit: [0-9]*" "$f" | grep -o "[0-9]*$") || continue
    [ -n "$t" ] && KIT_IDS+=("$t")
  done
  if [ "${#KIT_IDS[@]}" -gt 0 ]; then
    DIFF_OUT="$TMPDIR/bb_kit_diffs.log"
    rm -f "$DIFF_OUT"
    printf "%s\n" "${KIT_IDS[@]}" | xargs -P 4 -I{} bash -c '
      KTMP="$3/kit_$2"
      mkdir -p "$KTMP"
      r=$(cd "$1" && TMPDIR="$KTMP" tools/diff/run_diff.sh "$2" 10000001 script5.json 2>&1 | tail -1)
      rm -rf "$KTMP"
      if [[ "$r" != identical* ]]; then
        echo "kit $2: $r"
      fi
    ' _ "$SNAP" {} "$TMPDIR" | tee "$DIFF_OUT"
    if [ -s "$DIFF_OUT" ]; then
      fail=1
    else
      echo "kits (${#KIT_IDS[@]}): all identical"
    fi
  fi
  r=$(cd "$SNAP" && tools/diff/run_bot_diff.sh 4 10000001,10000056,10000019,10000031 120000 7 2>&1 | tail -1)
  echo "bot: $r"
  [[ $r == identical* ]] || fail=1
elif [ -n "$CHANGED_KITS" ]; then
  echo "[merge] running targeted kit byte-diff for changed kits: $CHANGED_KITS"
  for p in "10000001 10000001" "10000001 10000001 script5.json"; do
    r=$(cd "$SNAP" && tools/diff/run_diff.sh $p 2>&1 | tail -1)
    echo "$p: $r"
    [[ $r == identical* ]] || fail=1
  done
  IFS=',' read -ra KFILES <<< "$CHANGED_KITS"
  for kf in "${KFILES[@]}"; do
    t=$(grep -o "^//! kit: [0-9]*" "$SNAP/$kf" | grep -o "[0-9]*$") || continue
    [ -n "$t" ] || continue
    for sc in "" "script5.json"; do
      r=$(cd "$SNAP" && tools/diff/run_diff.sh $t 10000001 $sc 2>&1 | tail -1)
      echo "kit $t ${sc:-default}: $r"
      [[ $r == identical* ]] || fail=1
    done
  done
  r=$(cd "$SNAP" && tools/diff/run_bot_diff.sh 4 10000001,10000056,10000019,10000031 120000 7 2>&1 | tail -1)
  echo "bot: $r"
  [[ $r == identical* ]] || fail=1
else
  echo "[merge] byte-diff: skipped (no engine/combat changes; use --full to force)"
fi

[ "$fail" = "0" ] || { echo "MERGE BLOCKED: byte diff"; exit 1; }

# 4. Incremental apply SNAP -> MAIN (copies ONLY changed files so MAIN Cargo cache stays warm!)
if [ "$APPLY" = "1" ]; then
  python - "$SNAP" "$MAIN" <<'PY'
import os, sys, shutil, filecmp

snap_dir, main_dir = sys.argv[1], sys.argv[2]
roots = ["src", "tests", "tools", "fixtures", "web_override"]
top_files = ["Cargo.toml", "Cargo.lock", "build.rs"]

def iter_files(base):
    out = set()
    for tf in top_files:
        p = os.path.join(base, tf)
        if os.path.isfile(p):
            out.add(tf)
    for r in roots:
        rp = os.path.join(base, r)
        if not os.path.isdir(rp):
            continue
        for dirpath, dirnames, filenames in os.walk(rp):
            dirnames[:] = [d for d in dirnames if d not in ("target", ".diff_tmp", "__pycache__")]
            for fn in filenames:
                if fn.endswith(".bak"):
                    continue
                rel = os.path.relpath(os.path.join(dirpath, fn), base).replace("\\", "/")
                out.add(rel)
    return out

snap_files = iter_files(snap_dir)
main_files = iter_files(main_dir)

removed = 0
for rel in sorted(main_files - snap_files):
    # Preserve VPS/local download installers in web_override/downloads
    if rel.startswith("web_override/downloads/"):
        continue
    p = os.path.join(main_dir, rel)
    if os.path.isfile(p):
        os.remove(p)
        removed += 1

copied = 0
for rel in sorted(snap_files):
    src = os.path.join(snap_dir, rel)
    dst = os.path.join(main_dir, rel)
    if not os.path.isfile(dst) or not filecmp.cmp(src, dst, shallow=False):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(src, dst)
        copied += 1

print(f"MERGED (incremental: {copied} updated, {removed} removed; no D:\\ backup folder created)")
PY
else
  echo "OK to merge — rerun with --apply"
fi
