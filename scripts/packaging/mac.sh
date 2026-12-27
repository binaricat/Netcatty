#!/bin/bash
set -euo pipefail
app="$PWD/stage/Netcatty.app"
version=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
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
cp target/release/examples/macos_recovery "$v/Resources/ShipIt"
ln -s A "$fw/Versions/Current"
ln -s Versions/Current/Resources "$fw/Resources"
ln -s Versions/Current/Squirrel "$fw/Squirrel"
printf 'void netcatty_recovery(void) {}\n' | clang -dynamiclib -x c - -o "$v/Squirrel" -install_name @rpath/Squirrel.framework/Versions/A/Squirrel
plist="$v/Resources/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleIdentifier -string com.netcatty.app.recovery "$plist"
plutil -insert CFBundlePackageType -string FMWK "$plist"
plutil -insert CFBundleExecutable -string Squirrel "$plist"
plutil -insert CFBundleVersion -string "$version" "$plist"
sign "$v/Resources/ShipIt"
sign "$fw"
sign "$app/Contents/Frameworks/libcrypto.dylib"
sign "$app/Contents/Frameworks/libssl.dylib"
res="$app/Contents/Resources"
# Direct legacy Squirrel updates replace the old app before launching GPUI.
# Only a production Developer ID package carries the exact, immutable, signed
# official Electron 1.2.4 compatibility rescue. Never fetch at upgrade time.
if [[ "$identity" != - ]]; then
  arch=${TARGET_ID#darwin-}
  case "$arch" in
    arm64) rollback_digest=930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7 ;;
    x64) rollback_digest=5f1d96c1afd0e18e59db4166e1b49f92b141444d4225bd943d3ff2867b18c0de ;;
    *) exit 1 ;;
  esac
  curl -fsSL --retry 4 "https://github.com/binaricat/Netcatty/releases/download/v1.2.4/Netcatty-1.2.4-mac-$arch.zip" -o "$res/rollback.zip"
  echo "$rollback_digest  $res/rollback.zip" | shasum -a 256 -c -
  ditto -xk "$res/rollback.zip" "$work/verified-rollback"
  python3 scripts/check-macos-handoff.py "$work/verified-rollback/Netcatty.app"
  spctl -a -t exec -vv "$work/verified-rollback/Netcatty.app"
fi
for file in "$res"/media/"$TARGET_ID"/ff{mpeg,probe,play} "$res"/et/darwin-universal/et "$res"/mosh/darwin-universal/mosh-client; do
  sign "$file"
done
sign "$app"
codesign --verify --deep --strict "$app"
notarize() {
  python3 scripts/packaging/notary-submit.py "$1"
  xcrun stapler staple "$2"
  xcrun stapler validate "$2"
}
if [[ "$identity" != - ]]; then
  ditto -c -k --keepParent "$app" "$work/upload.zip"
  notarize "$work/upload.zip" "$app"
  spctl -a -t exec -vv "$app"
fi
ditto -c -k --keepParent "$app" "$base.zip"
if [[ ${2:-} == --zip-only ]]; then
  [[ "$identity" != - ]]  # Explicit signed update-lab ZIP only, not a release.
  exit 0
fi
python3 scripts/package-macos-dmg.py --app "$app" --output "$base.dmg"
if [[ "$identity" != - ]]; then
  codesign --timestamp -s "$identity" "$base.dmg"
  notarize "$base.dmg" "$base.dmg"
fi
