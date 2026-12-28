#!/usr/bin/env bash
# Runs web platform tests (Linux):
#
#   tests/web-platform/run.sh [folder to download the tests to]
#
# These are the ones about cookies and stored data, in about two minutes. It fails if a result
# differs from `expected.txt`, which lists every test that doesn't pass and why.
#
#   tests/web-platform/run.sh --security [folder to download the tests to]
#
# These are the ones about what websites may do to each other, in about an hour. It fails if one
# of the folders has fewer passes than `security.txt` says. A few of them change from run to run, so
# three of each folder may be missing, and one in a hundred.
set -euo pipefail

security=
if [ "${1:-}" = --security ]; then
  security=yes
  shift
fi

commit=5586ceee286b694f0ee2e57012d107cf21e4ab11
here=$(cd "$(dirname "$0")" && pwd)
tests=${1:-$here/../../target/web-platform-tests}
browsers=8

if [ ! -d "$tests" ]; then
  git clone --quiet --no-checkout --depth 1 --filter=blob:none --sparse \
    https://github.com/web-platform-tests/wpt.git "$tests"
fi
cd "$tests"
folders=(cookies webstorage websockets)
if [ $security ]; then
  mapfile -t folders < <(grep -v '^#' "$here/security.txt" | cut -f1)
fi
git sparse-checkout set common docs fonts images interfaces media resources tools websockets \
  html/browsers/browsing-the-web "${folders[@]}"
git fetch --quiet --depth 1 --filter=blob:none origin "$commit"
git checkout --quiet --force --detach "$commit"
cp "$here/report.js" resources/testharnessreport.js
cp "$here/driver.js" resources/testdriver-vendor.js

(cd "$here/../.." && cargo build --release --locked --workspace --example web_platform_tests)
runner=${CARGO_TARGET_DIR:-$here/../../target}/release/examples/web_platform_tests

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
if [ $security ]; then
  # One file can be many tests, and only the index knows which.
  python3 wpt manifest --no-download --path "$results/index" > /dev/null 2>&1
  jq -r 'def pages(path): to_entries[] | (path + .key) as $here | .value |
    if type == "object" then pages($here + "/") else .[1:][][0] // $here end;
    .items.testharness | pages("")' "$results/index" |
    grep -f <(printf '^/\\?%s/\n' "${folders[@]}") | sed 's#^/##'
else
  find cookies/{samesite,samesite-none-secure,schemeful-same-site} webstorage websockets/cookies \
    -name '*.html' -not -name '*-manual.html' -not -path '*/resources/*' -not -path '*/support/*' \
    -not -name 'localstorage-about-blank-3P-iframe-opens-3P-window.partitioned.html'
fi | sort -u |
  sed -E 's#^.*\.(https|serviceworker)\..*$#https://web-platform.test:8443/&#; t; s#^#http://web-platform.test:8000/#' |
  split -n "r/$browsers" - "$results/part-"
# The test websites are on this computer, so a proxy can't reach them.
unset http_proxy https_proxy HTTP_PROXY HTTPS_PROXY
export HOST_FILE=$results/hosts
for part in "$results"/part-*; do
  # A new browser now and then: if one crashes, only a few pages are missing.
  xargs -d '\n' -n 25 "$runner" tools/certs/cacert.pem < "$part" > "$part.txt" 2> /dev/null &
  running+=($!)
done
for browser in "${running[@]}"; do
  wait "$browser" || { echo "A browser crashed."; [ $security ] || exit 1; }
done

cat "$results"/part-*.txt | sort > "$results/all"
echo "$(grep -c $'\tPASS\t' "$results/all") tests passed"
if [ $security ]; then
  fewer=
  while IFS=$'\t' read -r folder before _; do
    # An error of a whole page is no test.
    of=$(cut -f1,2 "$results/all" | grep "^/$folder/" | grep -v $'\tERROR$' || true)
    passed=$(grep -c $'\tPASS$' <<< "$of" || true)
    printf '%s\t%s\t%s\n' "$folder" "$passed" "$(grep -c . <<< "$of" || true)"
    [ $((passed + 3 + before / 100)) -ge "$before" ] || fewer="$fewer $folder"
  done < <(grep -v '^#' "$here/security.txt")
  [ -z "$fewer" ] || { echo "Fewer than before:$fewer"; exit 1; }
  exit
fi
# The reason for a failure can contain a random number, so it is not compared.
grep -v $'\tPASS\t' "$results/all" | cut -f1-3 | sort > "$results/other"
if ! diff <(grep -v -e '^#' -e '^$' "$here/expected.txt" | sort) "$results/other"; then
  echo "These lines differ from expected.txt. The reasons are:"
  grep -v $'\tPASS\t' "$results/all"
  exit 1
fi
