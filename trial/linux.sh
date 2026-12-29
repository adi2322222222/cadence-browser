#!/bin/bash
# Finds out why a page hangs, and saves pages.
mkdir -p out; echo 0 | sudo tee /proc/sys/kernel/yama/ptrace_scope
save() { # name address
    mkdir -p "save/$1"; curl -sL --compressed -A "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0" "$2" -o "save/$1/index.html"
    grep -oE '(src|href)="[^"]+\.js[^"]*"' "save/$1/index.html" | sed -E 's/^(src|href)="//;s/"$//;s/&amp;/\&/g' | sort -u | head -60 > "save/$1/list"
    n=0; while read -r a; do n=$((n+1)); case "$a" in //*) a="https:$a";; /*) a="$(echo "$2" | cut -d/ -f1-3)$a";; esac
        echo "$n $a" >> "save/$1/names"; curl -sL --compressed --max-time 20 "$a" -o "save/$1/$n.js"; done < "save/$1/list"
}
save streamable https://streamable.com/moo; save npr https://www.npr.org/podcasts/510289/planet-money
tar cJf save.tar.xz save; ls -l save.tar.xz; base64 -w 8000 save.tar.xz | sed 's/^/DATA save /'
export RUST_LOG=error,hedgewren_media=trace
echo https://www.npr.org/podcasts/510289/planet-money > one.txt; echo https://streamable.com/moo > two.txt
xvfb-run -n 91 target/debug/examples/zz_sites out two.txt 0 1 > two.log 2>&1 &
xvfb-run -n 92 target/debug/examples/zz_sites out one.txt 0 1 > one.log 2>&1 &
sleep 60
for turn in 1 2; do for pid in $(pgrep -x zz_sites); do echo "#### $turn $pid $(tr '\0' ' ' < /proc/$pid/cmdline)"; sudo timeout 100 gdb -p "$pid" -batch -ex "set print frame-arguments none" -ex "thread apply all -s bt 40" 2>/dev/null > bt.txt; grep -A44 '^Thread.*[Ss]cript' bt.txt; done; sleep 5; done
wait; grep -v EGL two.log; echo ONE; grep -v EGL one.log
exit 0
