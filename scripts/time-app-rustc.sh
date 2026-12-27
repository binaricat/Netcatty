#!/bin/sh
# Set RUSTC_WRAPPER="$PWD/scripts/time-app-rustc.sh" for dev-macos.py build
# or test --offline --no-run. Warm each target before measuring an edit.
# Edit a shared app literal between runs: changing the wrapper alone may be
# a Cargo cache hit. Discard the first rebuild after switching either way.
# -Ztime-passes changes compiler behavior. Compare with unwrapped wall time;
# nested passes and parallel LLVM work must not be summed.
set -eu
if [ "${2-}" = --crate-name ] && [ "${3-}" = netcatty_gpui ]; then
    export RUSTC_BOOTSTRAP=netcatty_gpui
    exec /usr/bin/time -p "$@" -Ztime-passes
fi
exec "$@"
