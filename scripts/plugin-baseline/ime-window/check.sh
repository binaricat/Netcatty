#!/usr/bin/env bash
# Runs one pinned plugin form. The interactive macOS session must
# support native windows. No system input source or clipboard changes.
set -euo pipefail
cd "$(dirname "$0")/../../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
outdir="${NETCATTY_BASELINE_OUT:-$PWD/target/plugin-baseline}"
mkdir -p "$outdir"
out="$(mktemp -d "$(cd "$outdir" && pwd)/ime-window.XXXXXX")"
echo "$out"
name="${1:-monitor}"
case "${NETCATTY_SYSTEM_PINYIN:-0}" in
  0|1) ;;
  *) echo "NETCATTY_SYSTEM_PINYIN must be 0 or 1" >&2; exit 2 ;;
esac
case "$name" in
  monitor)
    plugin="${NETCATTY_MONITOR_ROOT:-$PWD/../netcatty-monitor-plugin}"
    revision=d2fa46fc8c50318e1898b60d85cb168e7276d01b
    ;;
  database)
    plugin="${NETCATTY_DATABASE_ROOT:-$PWD/../netcatty-database-plugin}"
    revision=cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
    ;;
  *) echo "usage: $0 [monitor|database]" >&2; exit 2 ;;
esac
sdk="${NETCATTY_HOST_ROOT:-$PWD}/packages/plugin-sdk/experiments/react-source"
mkdir "$out/source" "$out/home" "$out/tmp" "$out/profile"
git -C "$plugin" archive "$revision" | tar -xf - -C "$out/source"
printf '%s\n' "$revision" >"$out/source.commit"
(cd "$out/source" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
node "$sdk/build.mjs" "$out/source" "$out/$name.ncpkg"
binary="${NETCATTY_IME_BINARY:-}"
if [[ -z "$binary" ]]; then
  export CMAKE_POLICY_VERSION_MINIMUM=3.5 CARGO_PROFILE_DEV_DEBUG=0
  if [[ -x target/cmake-tools/cmake/data/bin/cmake ]]; then export CMAKE="$PWD/target/cmake-tools/cmake/data/bin/cmake"; fi
  cargo +1.100.1 --config profile.dev.package.netcatty-gpui.incremental=true build \
    --locked --offline --features ui-tests --example verify_plugin_ime -p netcatty-gpui -j4
  binary="${CARGO_TARGET_DIR:-$PWD/target}/debug/examples/verify_plugin_ime"
fi
shasum -a 256 "$binary" "$out/$name.ncpkg" > "$out/versions.sha256"
HOME="$out/home" CFFIXED_USER_HOME="$out/home" TMPDIR="$out/tmp" NETCATTY_UI_TEST_PROFILE="$out/profile" \
  NETCATTY_IME_PLUGIN="$name" NETCATTY_IME_PACKAGE="$out/$name.ncpkg" python3 - "$binary" <<'PY' 2>&1 | tee "$out/run.log"
import subprocess, sys
subprocess.run([sys.argv[1]], check=True, timeout=45)
PY
grep -q '^PASS: closed while composing' "$out/run.log"
if [[ "${NETCATTY_SYSTEM_PINYIN:-0}" == 1 ]]; then
  # Do not silently pass with a binary from before the opt-in mode.
  grep -Fxq 'PASS: system Pinyin candidates closed with window' "$out/run.log"
  expected=5
  if [[ "$name" == database ]]; then expected=9; fi
  [[ "$(grep -c '^candidate panel visible near cursor ' "$out/run.log")" == "$expected" ]]
  fields=$(( (expected - 1) / 4 ))
  [[ "$(grep -c '^candidate at blur retained=' "$out/run.log")" == "$fields" ]]
  [[ "$(grep -c '^ready candidate dismissed$' "$out/run.log")" == "$((expected - fields))" ]]
fi
