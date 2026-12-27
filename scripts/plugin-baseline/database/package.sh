#!/usr/bin/env bash
# Build the exact V1 source in a fresh directory and discard its dependencies.
set -euo pipefail
root="$(cd "$(dirname "$0")/../../.." && pwd)"
out="${1:?output directory}"
[[ -d "$out" && ! -e "$out/database.ncpkg" ]]
host="${NETCATTY_HOST_ROOT:-$root}"
repo="${DATABASE_REPO:-$root/../netcatty-database-plugin}"
rev=cfa6dcf0997df30c1bb7a0abf1e1d49992e73cad
python3 - "$repo" "$rev" "$out" "$host/packages/plugin-sdk/experiments/react-source/build.mjs" <<'PYTHON'
import pathlib, subprocess, sys, tempfile
repo, rev, output, builder = sys.argv[1:]
with tempfile.TemporaryDirectory(dir=output, prefix="database.") as directory:
    archive = subprocess.check_output(["git", "-C", repo, "archive", rev])
    subprocess.run(["tar", "-xf", "-"], cwd=directory, input=archive, check=True)
    subprocess.run(["npm", "ci", "--offline", "--ignore-scripts", "--no-audit", "--no-fund"], cwd=directory, check=True)
    subprocess.run(["node", builder, directory, pathlib.Path(output) / "database.ncpkg"], check=True)
PYTHON
