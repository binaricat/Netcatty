#!/bin/bash
set -euo pipefail
app="$PWD/stage/Netcatty.app"
version=$(plutil -extract NetcattyVersion raw -o - "$app/Contents/Info.plist")
base="dist/Netcatty-$version-mac-${TARGET_ID#darwin-}"
work=$(mktemp -d)
keychain="$work/build.keychain-db"
cleanup() {
  if [[ -f "$keychain" ]]; then security delete-keychain "$keychain"; fi
  rm -rf "$work"
}
trap cleanup EXIT
identity=-
options=(--force --timestamp=none)
if [[ ${1:-} == --sign ]]; then
  : "${CSC_LINK:?}" "${CSC_KEY_PASSWORD:?}" "${APPLE_ID:?}" "${APPLE_APP_SPECIFIC_PASSWORD:?}"
  [[ "$APPLE_TEAM_ID" == H7WS5L2ML4 ]]
  printf '%s' "${CSC_LINK#*,}" | base64 -D > "$work/sign.p12"
  password=$(openssl rand -hex 32)
  security create-keychain -p "$password" "$keychain"
  security set-keychain-settings -lut 7200 "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  security import "$work/sign.p12" -k "$keychain" -P "$CSC_KEY_PASSWORD" -T /usr/bin/codesign
  rm "$work/sign.p12"
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
  security list-keychains -d user -s "$keychain" "$HOME/Library/Keychains/login.keychain-db"
  identity=$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application: .*H7WS5L2ML4/{print $2}')
  [[ ${#identity} == 40 ]]
  options=(--force --timestamp --options runtime --keychain "$keychain")
fi
sign() { codesign "${options[@]}" --sign "$identity" "$1"; }
# Preserve the legacy helper lookup path, with the native recovery executable.
fw="$app/Contents/Frameworks/Squirrel.framework"
v="$fw/Versions/A"
mkdir -p "$v/Resources"
cp target/release/macos_recovery "$v/Resources/ShipIt"
ln -s A "$fw/Versions/Current"
ln -s Versions/Current/Resources "$fw/Resources"
ln -s Versions/Current/Squirrel "$fw/Squirrel"
printf 'void netcatty_recovery(void) {}\n' | clang -dynamiclib -x c - -o "$v/Squirrel" -install_name @rpath/Squirrel.framework/Versions/A/Squirrel
plist="$v/Resources/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string com.netcatty.app.recovery "$plist"
plutil -insert CFBundlePackageType -string FMWK "$plist"
plutil -insert CFBundleExecutable -string Squirrel "$plist"
plutil -insert CFBundleVersion -string "$(plutil -extract CFBundleVersion raw -o - "$app/Contents/Info.plist")" "$plist"
sign "$v/Resources/ShipIt"
sign "$fw"
sign "$app/Contents/Frameworks/libcrypto.dylib"
sign "$app/Contents/Frameworks/libssl.dylib"
res="$app/Contents/Resources"
for file in "$res"/media/"$TARGET_ID"/ff{mpeg,probe,play} "$res"/et/darwin-universal/et "$res"/mosh/darwin-universal/mosh-client; do
  sign "$file"
done
notarize() {
  python3 scripts/packaging/notary-submit.py "$1"
  xcrun stapler staple "$2"
  xcrun stapler validate "$2"
}
complete_bundle() {
  local bundle="$1" role="$2"
  sign "$bundle"
  codesign --verify --deep --strict "$bundle"
  if [[ "$identity" != - ]]; then
    ditto -c -k --zlibCompressionLevel 1 --keepParent "$bundle" "$work/upload-$role.zip"
    notarize "$work/upload-$role.zip" "$bundle"
    spctl -a -t exec -vv "$bundle"
  fi
}
arch=${TARGET_ID#darwin-}
[[ ! -e "$res/rollback.zip" && ! -L "$res/rollback.zip" ]]
if [[ ${QUICK_PREVIEW:-false} == true && "$identity" == - ]]; then
  complete_bundle "$app" native
  ditto -c -k --zlibCompressionLevel 1 --keepParent "$app" "$base.zip"
  exit 0
fi
# RC downloads use only the native ZIP and DMG. The dedicated ZIP-only
# request still produces a signed migration package for offline testing.
if [[ "$version" != *-rc.* || ${2:-} == --zip-only ]]; then
  case "$arch" in
    arm64) rollback_digest=930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7 ;;
    x64) rollback_digest=5f1d96c1afd0e18e59db4166e1b49f92b141444d4225bd943d3ff2867b18c0de ;;
    *) exit 1 ;;
  esac
  # The canonical native bundle has no legacy payload. Clone the nested signed
  # components BEFORE sealing the outer envelope; never modify a sealed app.
  migration="$work/migration/Netcatty.app"
  mkdir -p "$work/migration"
  ditto "$app" "$migration"
  # Even ad-hoc CI tests carry the authentic offline rescue bytes, but their
  # outer signature is never eligible for a production Electron update.
  rollback="$migration/Contents/Resources/rollback.zip"
  curl -fsSL --retry 4 "https://github.com/binaricat/Netcatty/releases/download/v1.2.4/Netcatty-1.2.4-mac-$arch.zip" -o "$rollback"
  echo "$rollback_digest  $rollback" | shasum -a 256 -c -
  ditto -xk "$rollback" "$work/verified-rollback"
  python3 scripts/check-macos-handoff.py "$work/verified-rollback/Netcatty.app"
  spctl -a -t exec -vv "$work/verified-rollback/Netcatty.app"
  migration_zip="dist/Netcatty-$version-migration-mac-$arch.zip"
  complete_bundle "$migration" migration
  ditto -c -k --keepParent "$migration" "$migration_zip"
  if [[ ${2:-} == --zip-only ]]; then
    [[ "$identity" != - ]]
    exit 0
  fi
fi
complete_bundle "$app" native
ditto -c -k --keepParent "$app" "$base.zip"
if [[ "$version" != *-rc.* ]]; then
  python3 scripts/packaging/mac_package_roles.py "$base.zip" "$migration_zip" "$arch"
fi
python3 scripts/package-macos-dmg.py --app "$app" --output "$base.dmg"
if [[ "$identity" != - ]]; then
  codesign --timestamp -s "$identity" "$base.dmg"
  notarize "$base.dmg" "$base.dmg"
fi
# Inspect the actual mounted DMG as well, not merely the input stage.
mkdir "$work/mount"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$work/mount" "$base.dmg"
trap 'hdiutil detach "$work/mount" || true; cleanup' EXIT
mounted="$work/mount/Netcatty.app"
[[ ! -e "$mounted/Contents/Resources/rollback.zip" && ! -L "$mounted/Contents/Resources/rollback.zip" ]]
codesign --verify --deep --strict "$mounted"
cmp "$app/Contents/MacOS/Netcatty" "$mounted/Contents/MacOS/Netcatty"
cmp "$app/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt" "$mounted/Contents/Frameworks/Squirrel.framework/Versions/A/Resources/ShipIt"
hdiutil detach "$work/mount"
trap cleanup EXIT
