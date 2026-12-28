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
version=$(plutil -extract CFBundleShortVersionString raw -o - stage/Netcatty.app/Contents/Info.plist)
native="dist/Netcatty-$version-mac-$arch.zip"
migration="dist/Netcatty-$version-migration-mac-$arch.zip"
native_app=""
if [[ ${SIGNED_ZIP_ONLY_TEST:-false} != true ]]; then
  ditto -xk "$native" "$root/native"
  native_app="$root/native/Netcatty.app"
  [[ ! -e "$native_app/Contents/Resources/rollback.zip" && ! -L "$native_app/Contents/Resources/rollback.zip" ]]
  python3 scripts/check-macos-handoff.py "$root/old/Netcatty.app" "$native_app"
  "$native_app/Contents/MacOS/Netcatty" --check-bundled-assets
  python3 scripts/packaging/mac_package_roles.py "$native" "$migration" "$arch"
fi
ditto -xk "$migration" "$root/new"
export NETCATTY_OLD_FIXTURE="$root/old/Netcatty.app"
export NETCATTY_SIGNED_FIXTURE="$root/new/Netcatty.app"
python3 scripts/check-macos-handoff.py "$NETCATTY_OLD_FIXTURE" "$NETCATTY_SIGNED_FIXTURE"
"$NETCATTY_SIGNED_FIXTURE/Contents/MacOS/Netcatty" --check-bundled-assets
helper="$NETCATTY_SIGNED_FIXTURE/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
# The rescue baseline travels inside the signed GPUI bundle, exactly matching
# the verified official arch-specific Electron ZIP. Never use network at first run.
cmp "$root/reference.zip" "$NETCATTY_SIGNED_FIXTURE/Contents/Resources/rollback.zip"
export NETCATTY_LEGACY_ROLLBACK_ZIP="$root/reference.zip"
# Exercise the real old signed Squirrel path with useUpdateBundleName=true,
# exactly as LaunchServices does for a default-named Electron installation.
# Do NOT launch either application or create a production GUI update job.
rename_test="$root/shipit-name-regression"
mkdir -p "$rename_test/installed" "$rename_test/update"
ditto "$NETCATTY_OLD_FIXTURE" "$rename_test/installed/Netcatty.app"
ditto "$NETCATTY_SIGNED_FIXTURE" "$rename_test/update/Netcatty.app"
python3 - "$rename_test" <<'PYTEST'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1]).resolve()
(root / "state.json").write_text(json.dumps(dict(
    targetBundleURL=(root / "installed/Netcatty.app").as_uri(),
    updateBundleURL=(root / "update/Netcatty.app").as_uri(),
    bundleIdentifier="com.netcatty.app", launchAfterInstallation=False,
    useUpdateBundleName=True)))
PYTEST
old_shipit="$rename_test/installed/Netcatty.app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
"$old_shipit" "com.netcatty.qa.bundle-name.$(uuidgen)" "$rename_test/state.json"
installed="$rename_test/installed/Netcatty.app"
test -d "$installed" && test ! -e "$rename_test/installed/netcatty-gpui.app"
[[ $(plutil -extract CFBundleExecutable raw -o - "$installed/Contents/Info.plist") == Netcatty ]]
[[ $(plutil -extract NetcattyNativeRuntime raw -o - "$installed/Contents/Info.plist") == gpui ]]
[[ $(plutil -extract CFBundleShortVersionString raw -o - "$installed/Contents/Info.plist") == $(plutil -extract CFBundleShortVersionString raw -o - "$NETCATTY_SIGNED_FIXTURE/Contents/Info.plist") ]]
test -x "$installed/Contents/Frameworks/Squirrel.framework/Resources/ShipIt"
python3 scripts/check-macos-handoff.py "$NETCATTY_OLD_FIXTURE" "$installed"
cmp "$root/reference.zip" "$installed/Contents/Resources/rollback.zip"
echo "Official ShipIt preserved default Netcatty.app, original launch entry and exact offline rescue"
# Run the helper independently. Inside Netcatty.app it would correctly
# detect an active ShipIt process and refuse to exchange the bundles.
export NC_EXTERNAL_HELPER="$root/standalone-recovery"
cp -p "$helper" "$NC_EXTERNAL_HELPER"
codesign --verify --strict "$NC_EXTERNAL_HELPER"
cargo +1.100.1 test --locked --release -p netcatty-macos-recovery --bin macos_recovery -- --ignored live_candidate_and_interrupted_monitor explicit_rescue_without_running_either_entry external_rescue recheck_live_source_and_recover_latest_pair legacy_post_replacement_health_and_failure --test-threads=1
# The native successor proof must use the actual slim candidate: no legacy
# rescue archive is present, and it must retain the exact signed prior native
# receipt instead of accepting a manually overwritten bundle.
# The private signed ZIP-only legacy lab retains its prior full fixture and
# runs this sixth test too. Standard split packages test the actual slim app.
NETCATTY_SIGNED_FIXTURE="${native_app:-$NETCATTY_SIGNED_FIXTURE}" cargo +1.100.1 test --locked --release -p netcatty-macos-recovery --bin macos_recovery -- --ignored native_successor_provenance_requires_retained_signed_native_receipt --test-threads=1
