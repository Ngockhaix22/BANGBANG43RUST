#!/bin/bash
# Claude's merge gate: snapshot D:\BANGBANG_RUST_AG, test it with the CLEAN main DB, run the
# byte-diff suite, and only then copy code into the main tree (after a backup).
# usage (Git Bash, from anywhere): tools/parallel/merge_from_ag.sh [--apply]
# Never copies data/ (AG's live-test DB drifts: wallets hit caps, rows change) nor docs/port/.
set -e
MAIN=/d/BANGBANG_RUST
AG=/d/BANGBANG_RUST_AG
SNAP=${TMPDIR:-/tmp}/bb_ag_snapshot
rm -rf "$SNAP"; mkdir -p "$SNAP"
(cd "$AG" && tar --exclude='./target*' --exclude=./.diff_tmp --exclude=./data -cf - src tests tools fixtures web_override Cargo.toml Cargo.lock build.rs) | (cd "$SNAP" && tar xf -)
mkdir -p "$SNAP/data"; cp "$MAIN"/data/* "$SNAP/data/"
cp "$MAIN"/*.md "$SNAP/" 2>/dev/null || true
export CARGO_TARGET_DIR="$MAIN/target_ag_snapshot"
(cd "$SNAP" && cargo test 2>&1 | grep -E "FAILED|panicked|test result" | grep -v " 0 passed")
if (cd "$SNAP" && cargo test 2>&1 | grep -q "FAILED"); then echo "MERGE BLOCKED: tests fail"; exit 1; fi
export TMPDIR=${TMPDIR:-/tmp}
fail=0
for p in "10000001 10000001" "10000001 10000001 script5.json"; do
  r=$(cd "$SNAP" && tools/diff/run_diff.sh $p 2>&1 | tail -1); echo "$p: $r"; [[ $r == identical* ]] || fail=1
done
for f in "$SNAP"/src/engine/kits/*.rs; do
  t=$(grep -o "^//! kit: [0-9]*" "$f" | grep -o "[0-9]*$") || continue
  [ -n "$t" ] || continue
  r=$(cd "$SNAP" && tools/diff/run_diff.sh $t 10000001 script5.json 2>&1 | tail -1)
  [[ $r == identical* ]] || { echo "kit $t: $r"; fail=1; }
done
r=$(cd "$SNAP" && tools/diff/run_bot_diff.sh 4 10000001,10000056,10000019,10000031 120000 7 2>&1 | tail -1); echo "bot: $r"; [[ $r == identical* ]] || fail=1
[ $fail = 0 ] || { echo "MERGE BLOCKED: byte diff"; exit 1; }
if [ "$1" = "--apply" ]; then
  (cd "$SNAP" && tar -cf - src tests tools fixtures web_override Cargo.toml Cargo.lock build.rs) | (cd "$MAIN" && tar xf -)
  echo "MERGED (git-tracked, no D:\\ backup folder created)"
else
  echo "OK to merge — rerun with --apply"
fi
