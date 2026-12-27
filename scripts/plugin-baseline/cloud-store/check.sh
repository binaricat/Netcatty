#!/bin/bash
# Build a page-less sync provider using the public SDK and install it in an isolated test window.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${1:?Pass the absolute GPUI test binary}
sdk=${2:-"$root"}
mkdir -p "$root/target/plugin-baseline"
run=$(mktemp -d "$root/target/plugin-baseline/cloud.XXXXXXXX")
echo "$run"
cd "$root/crates/netcatty-transport/src/sync/plugin/tests"
shasum -a 256 netcatty.plugin.json store.js >"$run/original.sha256"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$PWD" "$run/store.ncpkg"
shasum -a 256 -c "$run/original.sha256"
mkdir "$run/profile"
export HOME="$run/profile" TMPDIR="$run/profile" CFFIXED_USER_HOME="$run/profile" SEED=0
export NETCATTY_TEST_CLOUD_NCPKG="$run/store.ncpkg"
cd "$root/app"
"$bin" --test-threads=1 --nocapture shell::sync_settings_tests::plugin_cloud 2>&1 | tee "$run/interaction.log"
grep -q 'test result: ok. 1 passed' "$run/interaction.log"
