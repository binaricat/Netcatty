#!/bin/bash
# Usage: check.sh /absolute/path/to/GPUI-ui-test-binary [sdk-workspace]
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${1:?Pass the GPUI UI test binary}
sdk=${2:-"$root"}
fixture=$root/scripts/plugin-baseline/importer
mkdir -p "$root/target/plugin-baseline"
run=$(mktemp -d "$root/target/plugin-baseline/importer.XXXXXXXX")
echo "$run"
cd "$fixture"
shasum -a 256 netcatty.plugin.json src/index.tsx >"$run/original.sha256"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$fixture" "$run/inventory.ncpkg"
shasum -a 256 -c "$run/original.sha256"
mkdir "$run/profile"
export HOME="$run/profile" TMPDIR="$run/profile" CFFIXED_USER_HOME="$run/profile"
export NETCATTY_TEST_IMPORTER_NCPKG="$run/inventory.ncpkg"
cd "$root/app"
"$bin" --test-threads=1 --nocapture vault_plugin_import::tests::installed_importer | tee "$run/interaction.log"
grep -q 'test result: ok. 1 passed' "$run/interaction.log"
