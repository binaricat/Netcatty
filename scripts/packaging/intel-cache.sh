#!/usr/bin/env bash
# Only run after the verified handoff, in a secret-free main branch job.
set -euo pipefail
target=x86_64-apple-darwin
archive="$RUNNER_TEMP/intel-deps.tar.zst"
# Include patched path dependencies as well as the workspace. A fresh
# checkout must rebuild every local crate, even with identical mtimes.
packages=()
while read -r package; do
  packages+=(-p "$package")
done < <(python3 -c 'import tomllib
for p in tomllib.load(open("Cargo.lock", "rb"))["package"]:
    if "source" not in p:
        print(p["name"])')
(( ${#packages[@]} > 0 ))
cargo "+$RUST_TOOLCHAIN" clean --locked --release --target "$target" "${packages[@]}"
# Never archive the top-level executables, Cargo home or timing reports.
paths=()
for profile in target/release "target/$target/release"; do
  for sub in deps build .fingerprint; do
    paths+=("$profile/$sub")
  done
done
if find "${paths[@]}" \( -name 'netcatty*' -o -name 'libnetcatty*' -o -name 'macos_recovery*' \) -print | grep .; then
  echo "::warning::Local Cargo outputs remain, skipping Intel cache"
  exit 0
fi
tar -cf - "${paths[@]}" | zstd -T2 -3 -o "$archive"
bytes=$(stat -f %z "$archive")
echo "Intel dependency snapshot: $bytes bytes"
if (( bytes <= 1024 * 1024 * 1024 )); then
  echo 'ready=true' >> "$GITHUB_OUTPUT"
else
  echo "::warning::Skipping Intel cache larger than 1 GiB"
fi
