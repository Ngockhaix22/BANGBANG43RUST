#!/bin/bash
# Differential test: original Python engine vs Rust engine, same script, byte-by-byte packets.
# usage: tools/diff/run_diff.sh TANK_A TANK_B [SCRIPT=script.json]   (e.g. 10000001 10000001 script2.json)
# script.json: Iron Man hand-made sequence; script2.json: all slots cycled on target 2 for 40s.
# Python runs on a COPY of data/bangbang_test.sqlite3 (BB_DATABASE) with bytecode writes
# disabled, so d:\BANGBANG is never modified.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${TMPDIR:-/tmp}/bb_diff"; mkdir -p "$WORK"
cp "$ROOT/data/bangbang_test.sqlite3" "$WORK/py_copy.sqlite3"
SCRIPT=${3:-script.json}
cp "$HERE/diff_py.py" "$HERE/cmp.py" "$WORK/"
cp "$HERE/$SCRIPT" "$WORK/script.json"
export BB_DIFF_A=$1 BB_DIFF_B=$2
(cd "$WORK" && PYTHONIOENCODING=utf-8 python -I diff_py.py script.json py_out.json >/dev/null)
W=$(cd "$WORK" && pwd -W 2>/dev/null || pwd)
(cd "$ROOT" && BB_DIFF_SCRIPT="$W/script.json" BB_DIFF_OUT="$W/rs_out.json" cargo test --lib diff_ironman -- --ignored >/dev/null)
(cd "$WORK" && python cmp.py)
