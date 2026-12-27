#!/usr/bin/env bash
# Exercise one V1 source tree on the native plugin platform.
set -euo pipefail
cd "$(dirname "$0")/../../.."
sdk="${NETCATTY_HOST_ROOT:-$PWD}"
source_dir="$sdk/examples/plugins/source-notebook"
mkdir -p target
work="$(mktemp -d "$PWD/target/notebook.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
export NETCATTY_SOURCE_PACKAGES="$work"
(cd "$source_dir" && shasum -a 256 netcatty.plugin.json src/* >"$work/src.sha256")
node "$source_dir/build.mjs" "$work/electron.ncpkg"
node scripts/plugin-baseline/notebook/check-electron.mjs "$sdk" "$work"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$source_dir" "$work/notebook.ncpkg"
node -e 'require("node:assert/strict").deepEqual(require(process.argv[1]).diagnostics, [])' "$work/notebook.ncpkg.diagnostics.json"
(cd "$source_dir" && shasum -c "$work/src.sha256")
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" scripts/plugin-baseline/measurement "$work/measurement.ncpkg"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" scripts/plugin-baseline/fieldbook "$work/fieldbook.ncpkg"
binary="${NETCATTY_TEST_BINARY:-}"
if [[ -z "$binary" ]]; then
    binary="$(CARGO_NET_OFFLINE=true python3 -B scripts/dev-macos.py test --offline --print-test-binary | tail -1)"
fi
"$binary" --ignored shell::plugin_settings_tests::source_notebook:: --nocapture | tee "$work/result"
grep -q 'test result: ok. 4 passed;' "$work/result"
