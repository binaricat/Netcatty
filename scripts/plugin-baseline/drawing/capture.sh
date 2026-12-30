#!/usr/bin/env bash
# Run the offline drawing workers first, then replay native pointer input.
set -euo pipefail
cd "$(dirname "$0")/../../.."
host="${NETCATTY_HOST_ROOT:-$PWD/../netcatty}"
binary="${NETCATTY_TEST_BINARY:-}"
if [[ -z "$binary" ]]; then
    binary="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
fi
report="$(node --expose-gc scripts/plugin-baseline/drawing/replay.mjs)"
printf '%s\n' "$report"
out="$(printf '%s\n' "$report" | sed -n 's/^Packages and results: //p')"
test -f "$out/replay.json"
export NETCATTY_SOURCE_PACKAGES="$out" NETCATTY_BASELINE_OUT="$out" NETCATTY_BASELINE_LOCALE=en SEED=0
for plugin in orbit ridge; do
    for width in 760 1100; do
        theme=light
        if [[ "$width" == 1100 ]]; then theme=dark; fi
        NETCATTY_BASELINE_PLUGIN="$plugin" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme" \
            "$binary" --ignored native_plugin_viewport --test-threads=1 2>&1 | tee "$out/$plugin-$width.log"
    done
done
"$host/node_modules/.bin/electron" --force-color-profile=srgb scripts/plugin-baseline/drawing/pixels.cjs "$out" --dark 2>&1 | tee "$out/check.log"
