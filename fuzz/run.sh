#!/bin/bash
# Runs all programs for a minute each, or one for as long as you say. README.md says more.
set -euo pipefail
cd "$(dirname "$0")/.."

programs=${1:-$(cd fuzz/fuzz_targets && ls | sed 's/\.rs$//')}
seconds=${2:-60}

for program in $programs; do
    found=fuzz/corpus/$program
    mkdir -p "$found" "fuzz/start/$program"
    # The programs for messages write their own first inputs, because Servo's messages change.
    HEDGEWREN_START=$found cargo +nightly-2026-12-15 fuzz run --sanitizer none "$program" \
        "$found" "fuzz/start/$program" -- \
        -max_total_time="$seconds" -timeout=10 -rss_limit_mb=2048 -max_len=16384 -print_final_stats=1
done
