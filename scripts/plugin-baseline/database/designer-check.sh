#!/usr/bin/env bash
# Isolated original Database worker, Electron snapshots and native GPUI input.
set -euo pipefail
[[ $# -ge 1 && $# -le 2 && -x "$1" ]] || { echo "usage: $0 GPUI_TEST_BINARY [SAVED_ELECTRON_REFERENCE]" >&2; exit 2; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$(cd "$parent" && pwd)/designer.XXXXXXXX")"
echo "Output $out"
python="${PYTHON:-python3}"
"$python" -c 'from PIL import Image'
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
export NETCATTY_BASELINE_EPOCH_MS=1797681600000 TZ=UTC SEED=0
mkdir "$out/tmp"
export TMPDIR="$out/tmp"
host="${NETCATTY_HOST_ROOT:-$root}"
repo="${DATABASE_REPO:-$root/../netcatty-database-plugin}"
revision=cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
work="$(mktemp -d "$out/db-source.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
git -C "$repo" archive "$revision" | tar -xf - -C "$work"
echo "$revision" > "$out/source.commit"
(cd "$work" && npm ci --offline --ignore-scripts --no-audit --no-fund)
node "$host/packages/plugin-sdk/experiments/react-source/build.mjs" "$work" "$out/database.ncpkg"
shasum -a 256 "$bin" "$out/database.ncpkg" > "$out/inputs.sha256"
if [[ $# == 2 ]]; then
  reference="$2"
else
  node "$here/designer-reference.mjs" "$work"
  references=("$out"/designer-reference.*)
  reference="${references[0]}"
fi
export NETCATTY_DB_ICONS=1 NETCATTY_DB_DANGER_ICON=1 NETCATTY_DB_DESIGNER=1
export NETCATTY_BASELINE_PLUGIN=database
for locale in en zh-CN; do
  for width in 760 1100; do
    for theme in light dark; do
      NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme" \
        "$bin" --ignored --test-threads=1 --nocapture native_plugin_viewport 2>&1 | tee "$out/$locale-$width-$theme.log"
    done
  done
done
"$python" "$here/designer-check.py" "$reference" "$out"
