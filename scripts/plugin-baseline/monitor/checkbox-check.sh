#!/usr/bin/env bash
# Example arguments: test binary, Monitor and Database reference roots.
# Reference data is offline and original. The native test uses a temporary profile.
set -euo pipefail
[[ $# == 3 && -x "$1" ]] || { echo "usage: $0 TEST_BINARY MONITOR_REF DATABASE_REF" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
host="${NETCATTY_HOST_ROOT:-$root}"
parent="${NETCATTY_BASELINE_OUT:-$root/target/plugin-baseline}"
mkdir -p "$parent"
out="$(mktemp -d "$parent/checkbox-check.XXXXXXXX")"
echo "Output $out"
export NETCATTY_VITE_NODE="${NETCATTY_VITE_NODE:-$(command -v node)}"
export PATH="$root/target/node-baseline:$PATH" TZ=UTC SEED=0 NETCATTY_BASELINE_EPOCH_MS=1797681600000
export NETCATTY_BASELINE_OUT="$out" NETCATTY_SOURCE_PACKAGES="$out"
unset NETCATTY_BASELINE_SEARCH NETCATTY_MONITOR_ALERT_FOCUS NETCATTY_MONITOR_RULES
bash "$here/../database/package.sh" "$out"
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
shasum -a 256 "$1" "$out/"*.ncpkg > "$out/inputs.sha256"
for plugin in database monitor; do
  export NETCATTY_BASELINE_PLUGIN="$plugin"
  if [[ "$plugin" == monitor ]]; then export NETCATTY_BASELINE_FLEET=1; else export NETCATTY_BASELINE_FLEET=0; fi
  for locale in en zh-CN; do
    for width in 1100 760; do
      for theme in light dark; do
        export NETCATTY_BASELINE_LOCALE="$locale" NETCATTY_BASELINE_WIDTH="$width" NETCATTY_BASELINE_THEME="$theme"
        log="$out/$plugin-$locale-$width-$theme.log"
        "$1" --ignored --test-threads=1 --nocapture original_checkbox_flow 2>&1 | tee "$log"
        grep -Fq 'closed checkbox focus and pointer released' "$log"
        grep -Fq 'test result: ok. 1 passed; 0 failed;' "$log"
      done
    done
  done
done
NETCATTY_CHECKBOX_TARGET="$out" node "$here/checkbox.mjs" "$2" "$3"
