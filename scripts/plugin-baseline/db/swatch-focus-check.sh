#!/usr/bin/env bash
# Pass the output of swatch-focus-reference.mjs and a normal V1 Database package.
set -euo pipefail
if [[ $# != 3 || ! -x "$1" || ! -f "$2/database.ncpkg" || ! -d "$3/en/electron-database" ]]; then
  echo "Usage: $0 TEST_BINARY PACKAGES REFERENCE" >&2
  exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
parent="${NETCATTY_BASELINE_OUT:-$here/../../../target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$parent/swatch-focus-check.XXXXXXXX")"
echo "Output $out"
export NETCATTY_SOURCE_PACKAGES="$2" NETCATTY_BASELINE_OUT="$out" TZ=UTC SEED=0
export NETCATTY_BASELINE_PLUGIN=database NETCATTY_BASELINE_PICKER=1 NETCATTY_BASELINE_SWATCH_FOCUS=1
export NETCATTY_BASELINE_EPOCH_MS=1797681600000
shasum -a 256 "$1" "$2/database.ncpkg" > "$out/inputs.sha256"
for language in en zh-CN; do
  for width in 1100 760; do
    for theme in light dark; do
      export NETCATTY_BASELINE_LOCALE="$language" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
      log="$out/$language-$width-$theme.log"
      "$1" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$log"
      grep -Fq 'test result: ok. 1 passed;' "$log"
      grep -Fq 'released swatches and form inputs' "$log"
    done
  done
done
host="${NETCATTY_HOST_ROOT:-$here/../../../../netcatty}"
env -u ELECTRON_RUN_AS_NODE "$host/node_modules/.bin/electron" "$here/swatch-focus-check.cjs" "$3" "$out"
