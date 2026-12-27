#!/usr/bin/env bash
# Usage: bash search-check.sh TEST_BINARY MONITOR_REFERENCE_ROOT
# The bilingual reference contains the pinned V1 trees. All data is synthetic.
set -euo pipefail
[[ $# == 2 && -x "$1" && -f "$2/monitor.revision" ]] || {
    echo "usage: $0 TEST_BINARY MONITOR_REFERENCE_ROOT" >&2
    exit 2
}
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
host="${NETCATTY_HOST_ROOT:-$root}"
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$parent/search-check.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out" TZ=UTC SEED=0
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 NETCATTY_BASELINE_PLUGIN=monitor
export NETCATTY_BASELINE_FLEET=1 NETCATTY_BASELINE_SEARCH=1
node "$here/search.mjs" "$2" 2>&1 | tee "$out/electron.log"
src=$(mktemp -d "$out/fleet.XXXXXXXX")
trap 'rm -rf "$src"' EXIT
git -C "${MONITOR_REPO:-$root/../netcatty-monitor-plugin}" archive d2fa46fc8c50318e1898b60d85cb168e7276d01b | tar -xf - -C "$src"
(cd "$src" && npm ci --offline --ignore-scripts --no-audit --no-fund)
# Run the actual source before installing the synthetic GPUI data provider.
for locale in en zh-CN; do
    for theme in light dark; do
        node "$here/replay.mjs" --source "$src" --locale "$locale" --theme "$theme" \
            --search "$out"/monitor-search.*/"$locale/search.json" --rounds 1 \
            --out "$out/active-$locale-$theme"
    done
done
mv "$src/src" "$src/stock"
mkdir "$src/src"
mv "$src/stock" "$src/src/stock"
cp "$here/fleet-entry.tsx" "$src/src/index.tsx"
cp "$here/fleet.mjs" "$src/src/"
node "$host/packages/plugin-sdk/experiments/react-source/build.mjs" "$src" "$out/monitor.ncpkg"
shasum -a 256 "$1" "$out/monitor.ncpkg" > "$out/inputs.sha256"
for locale in en zh-CN; do
    for width in 760 1100; do
        for theme in light dark; do
            export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
            log="$out/$locale-$width-$theme.log"
            "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$log"
            grep -q 'test result: ok. 1 passed;' "$log"
            grep -q 'released seven search inputs and focus handles' "$log"
        done
    done
done
node "$here/search-compare.cjs" "$out"/monitor-search.* "$out" | tee "$out/comparison.log"
echo "Verified 16 Electron field traces and active view outcomes and 32 GPUI replays. Evidence in $out"
