#!/usr/bin/env bash
# Compare the unmodified V1 graph component in two isolated renderers.
# Inputs are fixture nodes, never a live database or a user's window.
set -euo pipefail
binary="${1:-${NETCATTY_TEST_BINARY:-}}"
[[ -x "$binary" && ! -d "$binary" ]] || { echo 'Usage: graph-blur-check.sh TEST_BINARY [V1_SOURCE]' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
parent=${NETCATTY_BASELINE_OUT:-"$root/target/plugin-baseline"}
mkdir -p "$parent"
out=$(mktemp -d "$parent/graph-blur.XXXXXXXX")
echo "$out"
export NETCATTY_GRAPH_KEYBOARD=1 NETCATTY_GRAPH_BLUR=1 NETCATTY_BASELINE_PLUGIN=graph
export NETCATTY_BASELINE_WIDTH=640 NETCATTY_SOURCE_PACKAGES="$out" NETCATTY_BASELINE_OUT="$out"
export TZ=UTC SEED=0
unset NETCATTY_GRAPH_REFERENCE_ONLY
node "$here/graph-package.mjs" "${2:-$root/target/v1-design/database}" | tee "$out/reference.log"
for locale in en zh-CN; do
    for theme in light dark; do
        trace='sA sB sC sB sA'
        grep -Fxq "graph-blur $theme $locale three trusted focus losses $trace" "$out/reference.log"
        log="$out/$locale-$theme.log"
        NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme" \
            "$binary" --ignored native_plugin_viewport --test-threads=1 --nocapture 2>&1 | tee "$log"
        grep -Fxq "graph callbacks $trace, capture released" "$log"
        grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
        suffix=''
        if [[ $locale == zh-CN ]]; then suffix="-zh-CN"; fi
        for stage in pan-blur drag-before-blur drag-blur reselected; do
            test -s "$out/graph-$stage-640-$theme$suffix.png"
        done
    done
done
