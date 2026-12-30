#!/usr/bin/env bash
# Compare the unmodified V1 graph component in two isolated renderers.
# Inputs are fixture nodes, never a live database or a user's window.
set -euo pipefail
binary="${1:-${NETCATTY_TEST_BINARY:-}}"
[[ -x "$binary" && ! -d "$binary" ]] || { echo 'Usage: graph-overlap-check.sh TEST_BINARY [V1_SOURCE]' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
parent=${NETCATTY_BASELINE_OUT:-"$root/target/plugin-baseline"}
mkdir -p "$parent"
out=$(mktemp -d "$parent/graph-overlap.XXXXXXXX")
echo "$out"
export NETCATTY_GRAPH_KEYBOARD=1 NETCATTY_GRAPH_OVERLAP=1 NETCATTY_BASELINE_PLUGIN=graph
export NETCATTY_BASELINE_WIDTH=640 NETCATTY_SOURCE_PACKAGES="$out" NETCATTY_BASELINE_OUT="$out"
export TZ=UTC SEED=0
unset NETCATTY_GRAPH_REFERENCE_ONLY NETCATTY_GRAPH_BLUR NETCATTY_GRAPH_CYCLES
node "$here/graph-package.mjs" "${2:-$root/target/v1-design/database}" | tee "$out/reference.log"
for locale in en zh-CN; do
    for theme in light dark; do
        trace='sA eA sA sA sA sA sA sA sA sB eB sB sB'
        grep -Fxq "graph-overlap $theme $locale $trace" "$out/reference.log"
        log="$out/$locale-$theme.log"
        NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme" \
            "$binary" --ignored native_plugin_viewport --test-threads=1 --nocapture 2>&1 | tee "$log"
        grep -Fxq "graph overlap $trace, capture released" "$log"
        grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
        suffix=''
        if [[ $locale == zh-CN ]]; then suffix="-zh-CN"; fi
        for stage in stack-zoom stack-select stack-drag stack-release; do
            test -s "$out/graph-$stage-640-$theme$suffix.png"
        done
    done
done
