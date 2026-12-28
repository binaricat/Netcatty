#!/usr/bin/env bash
set -euo pipefail
# Keep the runner's pinned Rust toolchain and cache, but use EL8 headers, CRT,
# native dependencies and linker. Never mount the user's Cargo credentials.
args=()
if [[ $1 == cargo ]]; then
  rust=$(rustc "+${RUST_TOOLCHAIN:?}" --print sysroot)
  registry=${CARGO_HOME:-$HOME/.cargo}/registry
  mkdir -p "$registry"
  args+=(-v "$rust:/rust:ro" -v "$registry:/tmp/registry" -e CARGO_HOME=/tmp
    -e PATH=/rust/bin:/usr/local/bin:/usr/bin:/bin -e CARGO_BUILD_JOBS -e CARGO_NET_RETRY
    -e CARGO_PROFILE_RELEASE_LTO -e CARGO_PROFILE_RELEASE_CODEGEN_UNITS
    -e VITE_SYNC_GITHUB_CLIENT_ID -e VITE_SYNC_GOOGLE_CLIENT_ID
    -e VITE_SYNC_GOOGLE_CLIENT_SECRET -e VITE_SYNC_ONEDRIVE_CLIENT_ID)
fi
exec docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp \
  -v "$PWD:/src" -w /src "${args[@]}" netcatty-builder:el8 "$@"
