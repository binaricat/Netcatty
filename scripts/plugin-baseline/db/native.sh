#!/usr/bin/env bash
# Use only disposable local fixtures. No running profile or existing database.
set -euo pipefail
[[ -x "${1:-}" && $# -ge 2 ]] || { echo "usage: $0 TEST_BINARY LANE..." >&2; exit 2; }
export NETCATTY_TEST_BINARY="$1"
shift
root="$(cd "$(dirname "$0")/../../.." && pwd)"
mkdir -p "$root/target/plugin-baseline"
out="$(mktemp -d "$root/target/plugin-baseline/native-db.XXXXXXXX")"
echo "$out"
bash "$root/scripts/plugin-baseline/database/package.sh" "$out"
export NETCATTY_SOURCE_PACKAGES="$out"
shasum -a 256 "$NETCATTY_TEST_BINARY" "$out/database.ncpkg" > "$out/inputs.sha256"
node "$root/scripts/plugin-baseline/db/native.mjs" "$@" 2>&1 | tee "$out/test.log"
