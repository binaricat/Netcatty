#!/usr/bin/env bash
# Compare real Tab navigation over the V1 alert form in isolation.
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
parent="$(cd "$parent" && pwd)"
out="$(mktemp -d "$parent/alert-focus.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
export NETCATTY_MONITOR_ALERT_FOCUS=1 NETCATTY_BASELINE_WIDTH="${NETCATTY_BASELINE_WIDTH:-760}"
[[ "$NETCATTY_BASELINE_WIDTH" == 760 || "$NETCATTY_BASELINE_WIDTH" == 1100 ]] || {
  echo "NETCATTY_BASELINE_WIDTH must be 760 or 1100" >&2
  exit 2
}
export NETCATTY_BASELINE_PLUGIN=monitor NETCATTY_BASELINE_FLEET=1
node "$here/alert-focus.mjs" "$2"
src=$(mktemp -d "$out/fleet.XXXXXXXX")
trap 'rm -rf "$src"' EXIT
git -C "${MONITOR_REPO:-$root/../netcatty-monitor-plugin}" archive d2fa46fc8c50318e1898b60d85cb168e7276d01b | tar -xf - -C "$src"
(cd "$src" && npm ci --offline --ignore-scripts --no-audit --no-fund)
mv "$src/src" "$src/stock"
mkdir "$src/src"
mv "$src/stock" "$src/src/stock"
cp "$here/fleet-entry.tsx" "$src/src/index.tsx"
cp "$here/fleet.mjs" "$src/src/"
node "$host/packages/plugin-sdk/experiments/react-source/build.mjs" "$src" "$out/monitor.ncpkg"
shasum -a 256 "$1" "$out/monitor.ncpkg" > "$out/inputs.sha256"
for locale in en zh-CN; do
  for theme in light dark; do
    export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme"
    log="$out/$locale-$theme.log"
    "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$log"
    grep -q 'test result: ok. 1 passed;' "$log"
    grep -q 'released 19 alert fields and focus handles' "$log"
  done
done
node "$here/alert-focus-compare.cjs" "$out"/monitor-alert-focus.* "$out" | tee "$out/comparison.log"
