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
out="$(mktemp -d "$parent/wall-keys.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
export NETCATTY_BASELINE_PLUGIN=monitor NETCATTY_BASELINE_FLEET=1
unset NETCATTY_BASELINE_SEARCH NETCATTY_MONITOR_ALERT_FOCUS NETCATTY_MONITOR_RULES NETCATTY_BASELINE_GRID_SORT
cp "$3" "$out/monitor.ncpkg"
shasum -a 256 "$1" "$out/monitor.ncpkg" > "$out/inputs.sha256"
node "$here/wall-keys.mjs" "$2" | tee "$out/electron.log"
for locale in en zh-CN; do
  for width in 760 1100; do
    for theme in light dark; do
      for key in enter space; do
        dest="$out/$locale-$width-$theme-$key"
        mkdir "$dest"
        NETCATTY_BASELINE_OUT="$dest" NETCATTY_BASELINE_WIDTH="$width" \
          NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme" \
          NETCATTY_MONITOR_WALL_KEYS="$key" \
          "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$dest/test.log"
        grep -Fq "wallboard $key events (1, 0)" "$dest/test.log"
        grep -Fq 'test result: ok. 1 passed;' "$dest/test.log"
      done
    done
  done
done
echo "16 wallboard activations passed"
