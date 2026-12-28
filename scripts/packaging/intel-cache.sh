#!/usr/bin/env bash
# Cargo 1.100.1 groups fingerprints and intermediates by package under build/.
# Stage only crates.io packages from the lockfile, never workspace binaries,
# patched path dependencies, registry credentials, or the handoff.
set -euo pipefail
archive="$RUNNER_TEMP/intel-deps.tar.zst"
list="$RUNNER_TEMP/intel-deps.list"
python3 - > "$list" <<'PY'
from pathlib import Path
import tomllib

packages = tomllib.loads(Path("Cargo.lock").read_text())["package"]
registry = "registry+https://github.com/rust-lang/crates.io-index"
allowed = {p["name"] for p in packages if p.get("source") == registry}
allowed -= {p["name"] for p in packages if p.get("source") != registry}
for root in (Path("target/release/build"), Path("target/x86_64-apple-darwin/release/build")):
    for path in sorted(root.iterdir()):
        if path.name in allowed and path.is_dir() and not path.is_symlink():
            print(path)
PY
test -s "$list"
tar -cf - -T "$list" | zstd -T2 -3 -o "$archive"
bytes=$(wc -c < "$archive")
echo "Intel dependency snapshot: $bytes bytes"
if (( bytes <= 1024 * 1024 * 1024 )); then
  echo 'ready=true' >> "$GITHUB_OUTPUT"
else
  echo "::warning::Skipping Intel cache larger than 1 GiB"
fi
