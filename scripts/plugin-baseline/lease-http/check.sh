#!/bin/bash
# Pass the transport unit test executable and optionally the SDK workspace.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
bin=${1:?Pass the absolute path of the netcatty-transport test binary}
sdk=${2:-"$root"}
mkdir -p "$root/target/plugin-baseline"
run=$(mktemp -d "$root/target/plugin-baseline/lease.XXXXXXXX")
echo "$run"
cd "$sdk/examples/plugins/lease-http"
shasum -a 256 netcatty.plugin.json browser.js >"$run/original.sha256"
node "$sdk/packages/plugin-sdk/experiments/react-source/build.mjs" "$PWD" "$run/lease.ncpkg"
shasum -a 256 -c "$run/original.sha256"
mkdir "$run/profile"
export HOME="$run/profile" TMPDIR="$run/profile" CFFIXED_USER_HOME="$run/profile"
export NETCATTY_TEST_LEASE_NCPKG="$run/lease.ncpkg"
"$bin" --test-threads=1 --ignored --nocapture sdk_lease_example_scoped_access_and_revocation 2>&1 | tee "$run/interaction.log"
grep -q 'test result: ok. 1 passed' "$run/interaction.log"
