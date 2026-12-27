#!/usr/bin/env bash
# Compare real isolated Electron number events and native GPUI controls.
# No user profile, vault, credentials or external hosts are involved.
set -euo pipefail
[[ $# == 2 && -x "$1" && -f "$2/monitor.revision" ]] || {
  echo "usage: $0 TEST_BINARY MONITOR_REFERENCE_ROOT" >&2
  exit 2
}
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
parent="$(cd "$parent" && pwd)"
out="$(mktemp -d "$parent/alert-rules.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
export NETCATTY_MONITOR_RULES=1 NETCATTY_BASELINE_WIDTH="${NETCATTY_BASELINE_WIDTH:-760}"
[[ "$NETCATTY_BASELINE_WIDTH" == 760 || "$NETCATTY_BASELINE_WIDTH" == 1100 ]] || {
  echo "NETCATTY_BASELINE_WIDTH must be 760 or 1100" >&2
  exit 2
}
export NETCATTY_BASELINE_PLUGIN=monitor NETCATTY_BASELINE_FLEET=1
node "$here/alert-rules.mjs" "$2"
ref=("$out"/monitor-alert-rules.*)
bash "$here/alert-rules-package.sh" "$out"
shasum -a 256 "$1" "$out/monitor.ncpkg" > "$out/inputs.sha256"
for locale in en zh-CN; do
  for theme in light dark; do
    export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme"
    node --expose-gc "$here/replay.mjs" --source "$out/source-monitor" --locale "$locale" --theme "$theme" \
      --rules "${ref[0]}/$locale/$theme-rules.json" --out "$out/original/$locale/$theme" --rounds 2
    "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$out/$locale-$theme.log"
  done
done
node "$here/alert-rules-compare.mjs" "$out"
