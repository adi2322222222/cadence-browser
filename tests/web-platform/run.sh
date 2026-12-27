#!/usr/bin/env bash
# Runs the web platform tests about cookies and stored data (Linux, about two minutes):
#
#   tests/web-platform/run.sh [folder to download the tests to]
#
# It fails if a result differs from `expected.txt`, which lists every test that doesn't pass
# and why.
set -euo pipefail

commit=5586ceee286b694f0ee2e57012d107cf21e4ab11
here=$(cd "$(dirname "$0")" && pwd)
tests=${1:-$here/../../target/web-platform-tests}
browsers=8

if [ ! -d "$tests" ]; then
  git clone --quiet --no-checkout --depth 1 --filter=blob:none --sparse \
    https://github.com/web-platform-tests/wpt.git "$tests"
fi
cd "$tests"
git sparse-checkout set common cookies docs images resources tools webstorage websockets
git fetch --quiet --depth 1 --filter=blob:none origin "$commit"
git checkout --quiet --force --detach "$commit"
cp "$here/report.js" resources/testharnessreport.js
cp "$here/driver.js" resources/testdriver-vendor.js

(cd "$here/../.." && cargo build --release --locked --workspace --example web_platform_tests)
runner=$here/../../target/release/examples/web_platform_tests

results=$(mktemp -d)
python3 wpt make-hosts-file 127.0.0.1 > "$results/hosts" 2> /dev/null
# A group of its own, because the server leaves the programs it started behind.
setsid python3 wpt serve --no-h2 --config "$here/server.json" > "$results/server.log" 2>&1 &
server=$!
trap 'kill -- -$server; wait $server || true; rm -rf "$results"' EXIT
for port in 8000 8443 8888 8889; do
  until (exec 3<> "/dev/tcp/127.0.0.1/$port") 2> /dev/null; do
    kill -0 $server || { cat "$results/server.log"; exit 1; }
    sleep 0.2
  done
done

# Tests that a person has to do by hand can't run here. One more is left out: it starts to
# listen for a message from a frame after the frame can have sent it, so it only works sometimes.
find cookies/{samesite,samesite-none-secure,schemeful-same-site} webstorage websockets/cookies \
  -name '*.html' -not -name '*-manual.html' -not -path '*/resources/*' -not -path '*/support/*' \
  -not -name 'localstorage-about-blank-3P-iframe-opens-3P-window.partitioned.html' |
  sort |
  sed -E 's#^.*\.https\..*$#https://web-platform.test:8443/&#; t; s#^#http://web-platform.test:8000/#' |
  split -n "r/$browsers" - "$results/part-"
# The test websites are on this computer, so a proxy can't reach them.
unset http_proxy https_proxy HTTP_PROXY HTTPS_PROXY
export HOST_FILE=$results/hosts
for part in "$results"/part-*; do
  mapfile -t addresses < "$part"
  "$runner" tools/certs/cacert.pem "${addresses[@]}" > "$part.txt" 2> /dev/null &
  running+=($!)
done
wait "${running[@]}"

cat "$results"/part-*.txt | sort > "$results/all"
echo "$(grep -c $'\tPASS\t' "$results/all") tests passed"
# The reason for a failure can contain a random number, so it is not compared.
grep -v $'\tPASS\t' "$results/all" | cut -f1-3 | sort > "$results/other"
if ! diff <(grep -v -e '^#' -e '^$' "$here/expected.txt" | sort) "$results/other"; then
  echo "These lines differ from expected.txt. The reasons are:"
  grep -v $'\tPASS\t' "$results/all"
  exit 1
fi
