#!/usr/bin/env bash
# Isolated workbench tests. Never open a host file or a saved connection.
set -euo pipefail
[[ $# == 2 && -x "$1" && -f "$2/database.ncpkg" ]] || {
  echo "usage: $0 TEST_BINARY SOURCE_PACKAGE_FOLDER" >&2
  exit 2
}
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
base="$root/target/plugin-baseline"
out="$(mktemp -d "$base/icons-table.XXXXXXXX")"
echo "Output $out"
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$2"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
export NETCATTY_DB_TABLE_ACTIONS=1 NETCATTY_DB_ICONS=1 NETCATTY_DB_DANGER_ICON=1
export NETCATTY_BASELINE_PLUGIN=database NETCATTY_BASELINE_WIDTH=1100
shasum -a 256 "$1" "$2/database.ncpkg" > "$out/inputs.sha256"
node "$here/icons-danger-reference.mjs" "$root/target/v1-design/database"
for locale in en zh-CN; do
  for theme in light dark; do
    NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_THEME="$theme" \
      "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$out/$locale-$theme.log"
  done
done
node "$here/icons-table-check.cjs" "$out"/icons-table-reference.* "$out"
