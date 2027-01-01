#!/usr/bin/env bash
# Host-only real-provider CLI run. No app build, release, push, or credentials.
set -euo pipefail
cd "$(dirname "$0")/.."
name="${1:?usage: scripts/run-source-audit.sh RUN_NAME}"
[[ "$name" =~ ^[a-zA-Z0-9_-]+$ ]] || { echo 'RUN_NAME must be simple' >&2; exit 2; }
mkdir -p "audit-results/state-$name"/{config,data,cache}
export XDG_CONFIG_HOME="$PWD/audit-results/state-$name/config"
export XDG_DATA_HOME="$PWD/audit-results/state-$name/data"
export XDG_CACHE_HOME="$PWD/audit-results/state-$name/cache"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/playora-audit-target}"
"${HOME}/.cargo/bin/cargo" run --quiet --manifest-path playora-core/Cargo.toml --bin source_audit -- run "audit-results/$name.json" 2> "audit-results/$name.log"
node scripts/rank-source-audit.mjs "audit-results/$name.json"
python3 scripts/print-source-audit.py "audit-results/$name.json" | tee "audit-results/$name.table.txt"
python3 scripts/source-audit-diff.py audit-results/baseline.json "audit-results/$name.json" > "audit-results/$name.diff.txt"
echo "audit-results/$name.json audit-results/$name.diff.txt"
