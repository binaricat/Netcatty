#!/bin/bash
set -euo pipefail
arch=${TARGET_ID#darwin-}
case "$arch" in
  arm64) digest=930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7 ;;
  x64) digest=5f1d96c1afd0e18e59db4166e1b49f92b141444d4225bd943d3ff2867b18c0de ;;
  *) exit 1 ;;
esac
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
curl -fsSL --retry 4 "https://github.com/binaricat/Netcatty/releases/download/v1.2.4/Netcatty-1.2.4-mac-$arch.zip" -o "$root/reference.zip"
echo "$digest  $root/reference.zip" | shasum -a 256 -c -
ditto -xk "$root/reference.zip" "$root/old"
ditto -xk dist/Netcatty-*.zip "$root/new"
export NETCATTY_OLD_FIXTURE="$root/old/Netcatty.app"
export NETCATTY_SIGNED_FIXTURE="$root/new/Netcatty.app"
python3 scripts/check-macos-handoff.py "$NETCATTY_OLD_FIXTURE" "$NETCATTY_SIGNED_FIXTURE"
"$NETCATTY_SIGNED_FIXTURE/Contents/MacOS/netcatty-gpui" --check-bundled-assets
helper="$NETCATTY_SIGNED_FIXTURE/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
mkdir "$root/empty-home"
if HOME="$root/empty-home" "$helper" ___launch___ "$NETCATTY_SIGNED_FIXTURE" 2>"$root/refusal"; then
  echo "Unprotected launch should have failed" >&2
  exit 1
fi
grep -F 'Cannot establish the overwritten version after replacement.' "$root/refusal"
# Run the helper independently. Inside Netcatty.app it would correctly
# detect an active ShipIt process and refuse to exchange the bundles.
export NC_EXTERNAL_HELPER="$root/standalone-recovery"
cp -p "$helper" "$NC_EXTERNAL_HELPER"
codesign --verify --strict "$NC_EXTERNAL_HELPER"
cargo +1.100.1 test --locked --release -p netcatty-gpui --example macos_recovery -- --ignored live_candidate_and_interrupted_monitor explicit_rescue_without_running_either_entry external_rescue recheck_live_source_and_recover_latest_pair --test-threads=1
