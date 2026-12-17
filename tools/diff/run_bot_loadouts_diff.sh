#!/bin/bash
# Compare ranked bot loadouts at Bronze / Gold / Diamond-equivalent rating.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${TMPDIR:-/tmp}/bb_bot_loadouts_diff"
mkdir -p "$WORK"
cp "$ROOT/data/bangbang_test.sqlite3" "$WORK/py_copy.sqlite3"
cp "$HERE/diff_bot_loadouts.py" "$HERE/cmp_bot_loadouts.py" "$WORK/"
TANKS=${1:-10000001,10000019,10000029,10000030,10000031,10000032,10000034,10000036,10000037,10000039,10000042,10000043,10000045,10000046,10000047,10000049,10000053,10000056,10000061,10000062,10000063,10000064,10000065,10000066,10000071,10000072,10000075,10000076,10000081,10000085,10000086,10000087,10000088,10000090,10000092,10000097,10000106,10000110,10000113}
export BB_BOT_TANKS="$TANKS"
(cd "$WORK" && PYTHONIOENCODING=utf-8 python -I diff_bot_loadouts.py)
W="$(cd "$WORK" && pwd -W 2>/dev/null || pwd)"
(cd "$ROOT" && BB_LOADOUT_DB="$W/py_copy.sqlite3" BB_BOT_TANKS="$TANKS" BB_DIFF_OUT="$W/rs_out.json" cargo test --lib diff_ranked_bot_loadouts -- --ignored >/dev/null)
(cd "$WORK" && python cmp_bot_loadouts.py)
