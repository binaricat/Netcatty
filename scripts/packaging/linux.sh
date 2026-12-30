#!/usr/bin/env bash
set -euo pipefail
umask 022
arch=$(uname -m)
case "$arch" in
  aarch64)
    goarch=arm64
    runtime=9a72a744d221576c9347ec074243acc5c3c7568896b12714e0e82e9f0bf47900
    nfpm=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde ;;
  x86_64)
    goarch=amd64
    runtime=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
    nfpm=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15 ;;
  *) exit 1 ;;
esac
tools=$(mktemp -d)
trap 'rm -rf "$tools"' EXIT
fetch() {
  curl -fsSL --retry 4 "$1" -o "$tools/$2"
  echo "$3  $tools/$2" | sha256sum -c -
}
fetch "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$arch" runtime "$runtime"
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
base="dist/Netcatty-$version-linux"
app=stage/AppDir
mkdir -p "$app/usr/"{lib,bin,share/applications,share/icons/hicolor/512x512/apps}
mv stage/Netcatty "$app/usr/lib/netcatty"
# Cargo and the shared staging tool retain their internal bin name. The
# released Linux executable follows the existing Netcatty app identity.
mv -- "$app/usr/lib/netcatty/netcatty-gpui" "$app/usr/lib/netcatty/netcatty"
ln -s ../lib/netcatty/netcatty "$app/usr/bin/netcatty"
ln -s usr/bin/netcatty "$app/AppRun"
cp build/icons/512x512.png "$app/usr/share/icons/hicolor/512x512/apps/netcatty.png"
ln -s usr/share/icons/hicolor/512x512/apps/netcatty.png "$app/netcatty.png"
ln -s netcatty.png "$app/.DirIcon"
cat > "$app/usr/share/applications/netcatty.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Netcatty
Exec=netcatty %U
Icon=netcatty
StartupWMClass=netcatty
Categories=Network;TerminalEmulator;
MimeType=x-scheme-handler/ssh;x-scheme-handler/telnet;x-scheme-handler/jms;
DESKTOP
ln -s usr/share/applications/netcatty.desktop "$app/netcatty.desktop"
image="$base-$arch.AppImage"
# -noappend can truncate an existing output even when -offset is set.
compression=(-comp zstd)
if [[ ${QUICK_PREVIEW:-false} == true ]]; then compression+=(-Xcompression-level 3); fi
mksquashfs "$app" "$tools/filesystem" -noappend -all-root "${compression[@]}"
cat "$tools/runtime" "$tools/filesystem" > "$image"
readelf -h "$image"
chmod +x "$image"
builder=(bash scripts/packaging/linux-builder.sh)
"${builder[@]}" "$image" --appimage-extract-and-run --check-bundled-assets
unsquashfs -no-progress -offset "$(stat -c %s "$tools/runtime")" -d "$tools/image" "$image"
test "$(realpath "$tools/image/AppRun")" = "$tools/image/usr/lib/netcatty/netcatty"
diff -qr "$app/usr/lib/netcatty" "$tools/image/usr/lib/netcatty"
if [[ ${QUICK_PREVIEW:-false} == true ]]; then exit 0; fi
fetch "https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_${arch/aarch64/arm64}.tar.gz" nfpm.tar.gz "$nfpm"
tar -C "$tools" -xf "$tools/nfpm.tar.gz" nfpm
# The distribution-native entry link must be maintained by the package hooks,
# not owned by the payload. On downgrade, older RPM versions recreate an
# alternatives-managed link before the native payload is removed.
rm "$app/usr/bin/netcatty"
# Electron's distribution updater launches its old image a second time as a
# relauncher helper. This fixed-path compatibility relay is only needed for
# distribution packages, not AppImage's independent replacement mechanism.
"${builder[@]}" cc -std=c11 -O2 -Wall -Wextra -Werror -fPIE -pie -Wl,-z,relro,-z,now \
  scripts/packaging/linux-legacy-relauncher.c \
  -o "$app/usr/lib/netcatty/netcatty-legacy-relauncher"
chmod 0755 "$app/usr/lib/netcatty/netcatty-legacy-relauncher"
python3 scripts/packaging/check-linux-abi.py "$app/usr/lib/netcatty"
cat > "$tools/nfpm.yml" <<CONFIG
name: netcatty
arch: $goarch
platform: linux
version_schema: none
maintainer: Netcatty <support@netcatty.com>
description: Netcatty SSH workspace
license: GPL-3.0-only
# Let the native installer resolve desktop libraries on minimal installations.
overrides:
  deb:
    recommends: ["libwebkit2gtk-4.1-0"]
    scripts:
      postinstall: $PWD/scripts/packaging/linux-restore-entry.sh
      postremove: $PWD/scripts/packaging/linux-remove-entry.sh
    depends: ["libc6 (>= 2.28)", "zlib1g", "libgcc-s1 | libgcc1", "libasound2t64 | libasound2", "libfontconfig1", "libxkbcommon-x11-0", "libx11-xcb1", "libx11-6", "libxi6", "libxrender1", "libxcb-randr0", "libxcb-shape0", "libxcb-xfixes0", "libwayland-client0", "libvulkan1", "libdbus-1-3", "libudev1", "xdg-utils"]
  rpm:
    # EL8 ships only WebKitGTK 4.0. Keep the rest of the desktop installable.
    recommends: [webkit2gtk4.1]
    scripts:
      postremove: $PWD/scripts/packaging/linux-remove-entry.sh
    rpm:
      scripts:
        posttrans: $PWD/scripts/packaging/linux-restore-entry.sh
    # Minimal EL8 needs the EGL software fallback when Vulkan finds no GPU.
    depends: ["glibc >= 2.28", zlib, libgcc, alsa-lib, fontconfig, libxkbcommon-x11, libX11-xcb, libX11, libXi, libXrender, libxcb, libwayland-client, vulkan-loader, mesa-libEGL, mesa-dri-drivers, dbus-libs, systemd-libs, xdg-utils]
  archlinux:
    recommends: ["webkit2gtk-4.1: embedded host browser"]
    scripts:
      postinstall: $PWD/scripts/packaging/linux-restore-entry.sh
      postremove: $PWD/scripts/packaging/linux-remove-entry.sh
    archlinux:
      scripts:
        postupgrade: $PWD/scripts/packaging/linux-restore-entry.sh
    depends: ["glibc>=2.28", zlib, alsa-lib, fontconfig, libxkbcommon-x11, libx11, libxi, libxrender, libxcb, wayland, vulkan-icd-loader, dbus, systemd-libs, xdg-utils]
contents:
  - src: $PWD/$app/usr
    dst: /usr
    type: tree
CONFIG
pids=()
for format in deb rpm archlinux; do
  case $format in
    deb) file="$base-$goarch.deb" ;;
    rpm) file="$base-$arch.rpm" ;;
    archlinux)
      # Preserve the legacy electron-builder x64 artifact identity.
      pacarch=$arch; if [[ $arch == x86_64 ]]; then pacarch=x64; fi
      file="$base-$pacarch.pacman" ;;
  esac
  # dpkg and RPM sort tilde before final; libalpm uses an attached alpha suffix.
  pkgver=${version/-rc./\~rc.}
  if [[ $format == archlinux ]]; then pkgver=${version/-rc./rc}; fi
  cp "$tools/nfpm.yml" "$tools/$format.yml"
  echo "version: $pkgver" >> "$tools/$format.yml"
  "$tools/nfpm" package --config "$tools/$format.yml" --packager "$format" --target "$file" &
  pids+=("$!")
done
for pid in "${pids[@]}"; do wait "$pid"; done
dpkg-deb -x "$base-$goarch.deb" "$tools/probe"
dpkg-deb -f "$base-$goarch.deb" Depends | grep -F 'libc6 (>= 2.28)'
rpm_requires=$("${builder[@]}" rpm -qpR "$base-$arch.rpm")
for dep in 'glibc >= 2.28' mesa-libEGL mesa-dri-drivers; do
  grep -Fx "$dep" <<< "$rpm_requires"
done
mkdir "$tools/rpm"
"${builder[@]}" rpm2cpio "$base-$arch.rpm" | (cd "$tools/rpm" && cpio -idm --no-absolute-filenames)
for pkg in probe rpm; do
  diff -qr "$app/usr/lib/netcatty" "$tools/$pkg/usr/lib/netcatty"
done
"$tools/probe/usr/lib/netcatty/netcatty" --check-bundled-assets

# Legacy Electron clients resolve these per-architecture channels. Generate
# only after all package bytes are finalized; native signed feeds are separate.
if [[ $version != *-rc.* ]]; then
  python3 scripts/packaging/linux-electron-feed.py --dist dist --version "$version" --arch "$arch" --epoch "${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
fi
