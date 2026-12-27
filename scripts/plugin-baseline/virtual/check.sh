#!/usr/bin/env bash
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
binary="${1:-${NETCATTY_TEST_BINARY:-}}"
[[ -x "$binary" ]] || { echo "usage: $0 TEST_BINARY" >&2; exit 2; }
export NETCATTY_SOURCE_PACKAGES
NETCATTY_SOURCE_PACKAGES="$(node "$here/build.mjs")"
export NETCATTY_BASELINE_OUT="$NETCATTY_SOURCE_PACKAGES"
export NETCATTY_BASELINE_PLUGIN=virtual NETCATTY_BASELINE_WIDTH=760 NETCATTY_BASELINE_LOCALE=en NETCATTY_BASELINE_THEME=light
echo "$NETCATTY_BASELINE_OUT"
"$binary" native_plugin_viewport --ignored --test-threads=1 --nocapture | tee "$NETCATTY_BASELINE_OUT/test.log"
grep -q '1 passed; 0 failed' "$NETCATTY_BASELINE_OUT/test.log"
