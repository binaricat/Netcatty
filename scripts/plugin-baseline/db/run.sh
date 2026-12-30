#!/usr/bin/env bash
# Extract the immutable Electron-era plugin into a fresh test directory.
set -euo pipefail
cd "$(dirname "$0")/../../.."
mkdir -p target
work="$(mktemp -d "$PWD/target/db-source.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
git -C ../netcatty-database-plugin archive cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad | tar -xf - -C "$work"
(cd "$work" && npm ci --ignore-scripts --prefer-offline --no-audit --no-fund >&2)
(cd "$work" && node --expose-gc --import tsx "$OLDPWD/scripts/plugin-baseline/db/check.mjs" "$@")
