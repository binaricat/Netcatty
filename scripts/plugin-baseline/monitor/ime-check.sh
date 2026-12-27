#!/usr/bin/env bash
# Usage: bash ime-check.sh TEST_BINARY SOURCE_PACKAGES MONITOR_REF CONNECTION_REF
# Both references must include en/ and zh-CN/. Supply normal offline packages,
# not the Fleet harness. No system input method or user profile is touched.
set -euo pipefail
if [[ $# != 4 || ! -x "$1" || ! -f "$2/monitor.ncpkg" || ! -f "$2/database.ncpkg" ]]; then
  echo "usage: $0 TEST_BINARY SOURCE_PACKAGES MONITOR_REF CONNECTION_REF" >&2
  exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
parent="${NETCATTY_BASELINE_OUT:-$here/../../../target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$parent/ime-check.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$2" TZ=UTC SEED=0
export NETCATTY_BASELINE_IME=1 NETCATTY_BASELINE_FLEET=0 NETCATTY_BASELINE_EPOCH_MS=1797681600000
shasum -a 256 "$1" "$2/database.ncpkg" "$2/monitor.ncpkg" > "$out/inputs.sha256"
node "$here/ime.mjs" "$3" "$4" 2>&1 | tee "$out/electron.log"
for locale in en zh-CN; do
  for width in 1100 760; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      for plugin in database monitor; do
        export NETCATTY_BASELINE_PLUGIN="$plugin"
        log="$out/$plugin-$locale-$width-$theme.log"
        "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$log"
        # Guard against an older executable that silently ignores the IME flag.
        grep -q 'test result: ok. 1 passed;' "$log"
        grep -q 'released .* form inputs and name focus' "$log"
        grep -Fq 'commits including late unmarks: ["🌱中文", "🌱中文lin"]' "$log"
      done
    done
  done
done
host="${NETCATTY_HOST_ROOT:-$here/../../../../netcatty}"
env -u ELECTRON_RUN_AS_NODE "$host/node_modules/.bin/electron" "$here/ime-compare.cjs" "$out"
echo "Verified 16 Electron fixtures and 16 GPUI replays. Evidence in $out"
