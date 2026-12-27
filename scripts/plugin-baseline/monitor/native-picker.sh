#!/usr/bin/env bash
# Dispatch only to the isolated, hidden AppKit window. No system input events.
set -euo pipefail
cd "$(dirname "$0")/../../.."
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/netcatty-picker.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/source" "$work/home" "$work/tmp" "$work/profile"
sdk="${NETCATTY_HOST_ROOT:-$PWD}/packages/plugin-sdk/experiments/react-source"
name="${1:-monitor}"
case "$name" in
    monitor) revision=d2fa46fc8c50318e1898b60d85cb168e7276d01b ;;
    database) revision=cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad ;;
    *) echo "Use monitor or database" >&2; exit 2 ;;
esac
git -C "../netcatty-$name-plugin" archive "$revision" | tar -xf - -C "$work/source"
(cd "$work/source" && npm ci --prefer-offline --ignore-scripts --no-audit --no-fund)
node "$sdk/build.mjs" "$work/source" "$work/$name.ncpkg" --release
binary="${NETCATTY_PICKER_BINARY:-}"
if [[ -z "$binary" ]]; then
    export CMAKE_POLICY_VERSION_MINIMUM=3.5 CARGO_PROFILE_DEV_DEBUG=0
    cargo +1.100.1 --config profile.dev.package.netcatty-gpui.incremental=true build \
        --locked --offline --features ui-tests --example verify_plugin_picker -p netcatty-gpui -j4
    binary="${CARGO_TARGET_DIR:-$PWD/target}/debug/examples/verify_plugin_picker"
fi
HOME="$work/home" CFFIXED_USER_HOME="$work/home" TMPDIR="$work/tmp" \
    NETCATTY_UI_TEST_PROFILE="$work/profile" NETCATTY_PICKER_PACKAGE="$work/$name.ncpkg" \
    python3 - "$binary" "$name" <<'PY' | tee "$work/result"
import os, subprocess, sys
for phase in (["save", "restore"] if sys.argv[2] == "database" else [""]):
    subprocess.run([sys.argv[1]], check=True, timeout=75,
                   env=dict(os.environ, NETCATTY_NATIVE_SQLITE=phase))
PY
if [[ "$name" == database ]]; then
    grep -Fxq 'PASS SQLite draft saved' "$work/result"
    grep -Fxq 'PASS SQLite draft restored' "$work/result"
else
    grep -Fxq 'PASS Monitor native host selection and release' "$work/result"
fi
