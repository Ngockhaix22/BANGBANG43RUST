#!/bin/bash
# Single-player PvE packet differential. Args: MAP TANK END_MS SEED
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${TMPDIR:-/tmp}/bb_pve_diff"
mkdir -p "$WORK"
cp "$ROOT/data/bangbang_test.sqlite3" "$WORK/py_copy.sqlite3"
cp "$HERE/diff_pve.py" "$HERE/cmp_pve.py" "$WORK/"
export BB_PVE_MAP=${1:-201} BB_PVE_TANK=${2:-10000001} BB_PVE_END=${3:-60000} BB_PVE_SEED=${4:-7}
(cd "$WORK" && PYTHONIOENCODING=utf-8 python -I diff_pve.py py_out.json | tail -1)
W="$(cd "$WORK" && pwd -W 2>/dev/null || pwd)"
(cd "$ROOT" && BB_DIFF_OUT="$W/rs_out.json" cargo test --lib diff_pve_single_player -- --ignored >/dev/null)
(cd "$WORK" && python cmp_pve.py)
