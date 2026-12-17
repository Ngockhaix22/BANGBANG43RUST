#!/bin/bash
# Bot AI differential test: Python legacy bot_ai vs Rust engine::bot on a PK map.
# usage: tools/diff/run_bot_diff.sh [MAP=4] [TANKS=10000001 | t1,t2,t3,t4] [END_MS=60000] [SEED=7]
# actors: 1 = idle human (camp 1), 2 = ally bot, 3/4 = enemy bots; a short list repeats.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${TMPDIR:-/tmp}/bb_bot_diff"; mkdir -p "$WORK"
cp "$ROOT/data/bangbang_test.sqlite3" "$WORK/py_copy.sqlite3"
cp "$HERE/diff_bot.py" "$HERE/cmp.py" "$WORK/"
# Optional: BB_BOT_DEBUG=<actor>:<from_ms>:<to_ms> dumps that bot's brain to py_dbg.json / rs_dbg.json.
export BB_BOT_MAP=${1:-4} BB_BOT_TANK=${2:-10000001} BB_BOT_END=${3:-60000} BB_BOT_SEED=${4:-7}
(cd "$WORK" && PYTHONIOENCODING=utf-8 python -I diff_bot.py py_out.json | tail -1)
W=$(cd "$WORK" && pwd -W 2>/dev/null || pwd)
(cd "$ROOT" && BB_DIFF_OUT="$W/rs_out.json" cargo test --lib diff_bot_pk -- --ignored >/dev/null)
(cd "$WORK" && python cmp.py)
