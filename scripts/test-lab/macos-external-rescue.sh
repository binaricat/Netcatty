#!/bin/bash
set -euo pipefail
[[ $(uname -s) == Darwin && $EUID != 0 ]]
: "${NETCATTY_OLD_FIXTURE:?1.2.3 Netcatty.app}" "${NETCATTY_SIGNED_FIXTURE:?1.2.4 Netcatty.app}"
unset NC_SWAP_FIXTURE NC_TEST_INTERRUPT
export CARGO_BUILD_JOBS=1 CARGO_NET_OFFLINE=true
args=(--offline --locked -p netcatty-macos-recovery --bin macos_recovery)
NC_EXTERNAL_HELPER="$(cargo build "${args[@]}" --message-format=json-render-diagnostics | python3 -c '
import json, sys
paths = [m["executable"] for m in map(json.loads, sys.stdin) if m.get("executable") and m["target"]["name"] == "macos_recovery"]
assert len(paths) == 1
print(paths[0])')"
test -x "$NC_EXTERNAL_HELPER"
export NC_EXTERNAL_HELPER
cargo test "${args[@]}" -- --include-ignored --nocapture --test-threads=1 rescue:: snapshot_refuses
