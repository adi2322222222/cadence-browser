#!/bin/bash
# `parts.sh use` comes after fetching the finished parts, and `parts.sh trim` before saving them.
set -euo pipefail
cd "$(dirname "$0")/../.."
known=target/crates.txt

# One line for each crate of ours. The first word changes if anything in that crate does.
list() {
    git ls-tree HEAD crates/ third_party/ | awk '{ print $3, $4 }'
}

case $1 in
use)
    # Cargo builds a crate again if its files are newer than the finished part, and after a checkout all
    # files are new. So those that are still the same get an old date.
    [ -f "$known" ] || { echo "There are no finished parts."; exit 0; }
    list | while read -r content crate; do
        if grep --quiet --line-regexp --fixed-strings "$content $crate" "$known"; then
            find "$crate" -exec touch -d 2020-01-01 {} +
            echo "unchanged: $crate"
        else
            echo "changed: $crate"
        fi
    done
    ;;
trim)
    # The finished programs would be most of it: each of the 50 test programs has all of Servo inside.
    for folder in target/* relay/target/*; do
        [ -d "$folder/deps" ] || continue
        find "$folder" -maxdepth 1 -type f -delete
        rm -rf "$folder/examples" "$folder/incremental"
        rm -f "$folder"/deps/*.exe
    done
    list > "$known"
    du -sh target relay/target || true
    ;;
esac
