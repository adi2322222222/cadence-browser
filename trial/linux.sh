#!/bin/bash
# Finds out why a page hangs, and saves a page.
mkdir -p out save; cd save
A="Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0"
curl -sL --compressed -A "$A" https://streamable.com/moo -o index.html
B=https://ui-statics-cf.streamable.com/player/_next/static
for c in 3885.bb4ba49a04d9c4bd 3969.a3204fc5ec300bda 8812b6d6.00d866b798bbd8c6; do curl -sL --compressed "$B/chunks/$c.js" -o "$c.js"; done
grep -oE 'static/css/[a-z0-9]+\.css' index.html | sort -u | while read -r c; do curl -sL --compressed "${B%/static}/$c" -o "$(basename "$c")"; done
curl -sIL "$(grep -oE 'og:video" content="[^"]+' index.html | head -1 | cut -d'"' -f3 | sed 's/&amp;/\&/g')" > film.txt
curl -sL "$(grep -oE 'og:video" content="[^"]+' index.html | head -1 | cut -d'"' -f3 | sed 's/&amp;/\&/g')" -r 0-1500000 -o film.mp4
cd ..; ls -l save; tar cJf save.tar.xz save; base64 -w 8000 save.tar.xz | sed 's/^/DATA save /'
export RUST_LOG=error,hedgewren_media=trace ZZ_STUCK=1
echo https://www.npr.org/podcasts/510289/planet-money > one.txt
timeout 100 xvfb-run -n 92 target/debug/examples/zz_sites out one.txt 0 1 > one.log 2>&1
grep ZZSTACK one.log | cut -c1-400 | tail -60
grep ZZSTACK one.log | grep -oE 'https?://[^ ]+:[0-9]+:[0-9]+' | tail -25 | sort -u | while read -r place; do
    row=$(echo "$place" | rev | cut -d: -f2 | rev); column=$(echo "$place" | rev | cut -d: -f1 | rev); address=$(echo "$place" | rev | cut -d: -f3- | rev)
    curl -sL --compressed -A "$A" "$address" -o script.js; echo "@@@@ $place $(wc -c < script.js)"
    sed -n "${row}p" script.js | cut -c"$((column > 700 ? column - 700 : 1))-$((column + 500))"; done
exit 0
