#!/usr/bin/env bash
# NETCATTY_SOURCE_PACKAGES=/path/to/fresh/graph-packages \
#   scripts/plugin-baseline/db/graph-check.sh /path/to/test-binary [--strict]
# For the additional keyboard, overlap, pan and double-click sequence, export NETCATTY_GRAPH_KEYBOARD=1
# during BOTH graph-package.mjs and graph-check.sh. Use a fresh package directory.
# The separate drag-interruption test continues to use the default package.
# Runs an already built native test. See graph-package.mjs for the package and references.
# Each invocation creates an isolated directory under NETCATTY_BASELINE_OUT.
# Default checks geometry and image tolerances. --strict also requires the
# initial, fitted, zoomed and selected frames to be pixel-identical to the Electron reference.
set -euo pipefail
: "${NETCATTY_SOURCE_PACKAGES:?Supply the directory containing graph.ncpkg and graph-reference}"
binary="${NETCATTY_TEST_BINARY:-}"
if [[ $# -gt 0 && $1 != --strict ]]; then binary=$1; shift; fi
if [[ ! -x "$binary" || -d "$binary" || $# -gt 1 || ( $# -gt 0 && $1 != --strict ) ]]; then
    echo "Usage: graph-check.sh <test-binary> [--strict]" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
host="${NETCATTY_HOST_ROOT:-$root/../netcatty}"
NETCATTY_SOURCE_PACKAGES="$(cd "$NETCATTY_SOURCE_PACKAGES" && pwd)"
export NETCATTY_SOURCE_PACKAGES
for asset in graph.ncpkg graph.ncpkg.source.json graph-reference/electron.json; do
    if [[ ! -s "$NETCATTY_SOURCE_PACKAGES/$asset" ]]; then
        echo "Missing $asset. Build with graph-package.mjs first." >&2
        exit 2
    fi
done
stages=(home fit dialog selected)
if [[ ${NETCATTY_GRAPH_KEYBOARD:-0} == 1 ]]; then
    for stage in step stride overlap next back pan expand resume; do
        if [[ ! -s "$NETCATTY_SOURCE_PACKAGES/graph-reference/graph-$stage-640-light-en.png" ]]; then
            echo "Missing $stage reference. Set NETCATTY_GRAPH_KEYBOARD=1 and rebuild graph-package.mjs." >&2
            exit 2
        fi
        stages+=("$stage")
    done
fi
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
NETCATTY_BASELINE_OUT="$(mktemp -d "$parent/graph-check.XXXXXXXX")"
export NETCATTY_BASELINE_OUT
echo "Graph capture output: $NETCATTY_BASELINE_OUT"
export NETCATTY_BASELINE_PLUGIN=graph NETCATTY_BASELINE_WIDTH=640 TZ=UTC SEED=0
for locale in en zh-CN; do
    export NETCATTY_BASELINE_LOCALE="$locale"
    suffix=""
    if [[ $locale == zh-CN ]]; then suffix="-zh-CN"; fi
    for theme in light dark; do
        echo "Graph $locale $theme"
        if [[ ${NETCATTY_GRAPH_KEYBOARD:-0} == 1 ]]; then
            # Keep the pointer-drag assertions even when the keyboard run
            # moves the two nodes away from the original drag coordinates.
            mkdir -p "$NETCATTY_BASELINE_OUT/drag"
            NETCATTY_BASELINE_THEME="$theme" NETCATTY_GRAPH_KEYBOARD=0 NETCATTY_BASELINE_OUT="$NETCATTY_BASELINE_OUT/drag" \
                "$binary" --ignored native_plugin_viewport --test-threads=1
        fi
        NETCATTY_BASELINE_THEME="$theme" "$binary" --ignored native_plugin_viewport --test-threads=1
        for stage in "${stages[@]}"; do
            test -s "$NETCATTY_BASELINE_OUT/graph-$stage-640-$theme$suffix.png"
        done
    done
done
unset ELECTRON_RUN_AS_NODE
"$host/node_modules/.bin/electron" "$here/graph-compare.cjs" "$NETCATTY_SOURCE_PACKAGES" "$NETCATTY_BASELINE_OUT" "$@"
