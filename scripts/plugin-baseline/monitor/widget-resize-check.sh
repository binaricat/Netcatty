#!/usr/bin/env bash
# Pass the same offline Monitor Fleet package used by the checkbox replay.
set -euo pipefail
[[ $# == 3 && -x "$1" && -f "$2/monitor.revision" && -f "$3" ]] || {
  echo "usage: $0 TEST_BINARY MONITOR_REFERENCE_ROOT FLEET_NCPKG" >&2
  exit 2
}
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$parent/widget-resize.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
export NETCATTY_BASELINE_PLUGIN=monitor NETCATTY_BASELINE_FLEET=1
unset NETCATTY_BASELINE_SEARCH NETCATTY_MONITOR_ALERT_FOCUS NETCATTY_MONITOR_RULES NETCATTY_BASELINE_GRID_SORT NETCATTY_MONITOR_WALL_KEYS
cp "$3" "$out/monitor.ncpkg"
shasum -a 256 "$1" "$out/monitor.ncpkg" > "$out/inputs.sha256"
node "$here/widget-resize.mjs" "$2" | tee "$out/electron.log"
"$1" --test-threads=1 plain_button_clicks_once_with_or_without_ancestor_key_subscriptions \
  | tee "$out/buttons.log"
grep -Fq 'test result: ok. 1 passed;' "$out/buttons.log"
export NETCATTY_BASELINE_WIDTH=1100 NETCATTY_MONITOR_RESIZE_MENU=1
for locale in en zh-CN; do
  for theme in light dark; do
    dest="$out/$locale-$theme"
    mkdir "$dest"
    NETCATTY_BASELINE_OUT="$dest" NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme" \
      "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$dest/test.log"
    grep -Fq 'widget resize 1100 -> 760 -> 1100, keyboard reopen and release passed' "$dest/test.log"
    grep -Fq 'test result: ok. 1 passed;' "$dest/test.log"
  done
done
echo "4 live widget resize replays passed"
