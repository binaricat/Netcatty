#!/usr/bin/env bash
# Exercise this process's own menu on macOS. No global keyboard or mouse input.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
outdir="${NETCATTY_BASELINE_OUT:-$PWD/target/plugin-baseline}"
mkdir -p "$outdir"
out="$(mktemp -d "$(cd "$outdir" && pwd)/application-menu.XXXXXX")"
echo "$out"
mkdir "$out/home" "$out/tmp" "$out/profile"
binary="${NETCATTY_MENU_BINARY:-}"
if [[ -z "$binary" ]]; then
    export CMAKE_POLICY_VERSION_MINIMUM=3.5 CARGO_PROFILE_DEV_DEBUG=0
    if [[ -x target/cmake-tools/cmake/data/bin/cmake ]]; then
        export CMAKE="$PWD/target/cmake-tools/cmake/data/bin/cmake"
    fi
    cargo +1.100.1 --config profile.dev.package.netcatty-gpui.incremental=true build \
        --locked --offline --features ui-tests --example verify_plugin_menu -p netcatty-gpui -j4
    binary="${CARGO_TARGET_DIR:-$PWD/target}/debug/examples/verify_plugin_menu"
fi
shasum -a 256 "$binary" > "$out/binary.sha256"
HOME="$out/home" CFFIXED_USER_HOME="$out/home" TMPDIR="$out/tmp" NETCATTY_UI_TEST_PROFILE="$out/profile" \
    python3 - "$binary" <<'PY' 2>&1 | tee "$out/run.log"
import os, subprocess, sys
count = int(os.environ.get("NETCATTY_COMMAND_CYCLES", "1"))
if count < 1:
    raise ValueError("NETCATTY_COMMAND_CYCLES must be positive")
cmd = [sys.argv[1]]
if os.environ.get("NETCATTY_MENU_LEAKS") == "1":
    cmd = ["/usr/bin/leaks", "--noContent", "--atExit", "--", *cmd]
subprocess.run(cmd, check=True, timeout=45 + 3 * count)
PY
grep -Fq "PASS: ${NETCATTY_COMMAND_CYCLES:-1} AppKit dispatches" "$out/run.log"
if [[ "${NETCATTY_MENU_LEAKS:-0}" == 1 ]]; then
    grep -Fq "0 leaks for 0 total leaked bytes" "$out/run.log"
fi
