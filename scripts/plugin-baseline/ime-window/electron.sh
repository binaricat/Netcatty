#!/usr/bin/env bash
# Opt-in. Keys go only to the isolated harness's own key window.
set -euo pipefail
[[ $# == 2 && $(uname -s) == Darwin ]] || {
  echo "usage on macOS: bash electron.sh MONITOR_REF CONNECTION_REF" >&2
  exit 2
}
here=$(cd "$(dirname "$0")" && pwd)
outdir="${NETCATTY_BASELINE_OUT:-$here/../../../target/plugin-baseline}"
mkdir -p "$outdir"
out=$(mktemp -d "$(cd "$outdir" && pwd)/electron-pinyin.XXXXXX")
echo "$out"
export NETCATTY_BASELINE_OUT="$out"
export NETCATTY_ELECTRON_PINYIN=1
include="${NODE_INCLUDE:-$(dirname "$(command -v node)")/../include/node}"
clang -fobjc-arc -framework AppKit -bundle -undefined dynamic_lookup -I"$include" \
  "$here/pinyin.m" -o "$out/pinyin.node"
node "$here/../monitor/ime.mjs" "$1" "$2" 2>&1 | tee "$out/electron.log"
[[ $(grep -c '^PASS: system Pinyin Return, blur and refocus$' "$out/electron.log") == 2 ]]
