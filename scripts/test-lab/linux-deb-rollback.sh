#!/usr/bin/env bash
# Trusted official amd64 DEB and local GPUI binary only. Never install on the host.
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
export LC_ALL=C
[[ $# -ge 2 && $EUID == 0 && $(dpkg --print-architecture) == amd64 ]]
deb=$(realpath "$1")
app=$(realpath "$2")
shift 2 # Optional trusted distribution DEBs missing from the runner's package inventory.
[[ $(dpkg-deb -f "$deb" Package) == netcatty ]]
version=$(dpkg-deb -f "$deb" Version)
case "$version:$(sha256sum <"$deb" | cut -d' ' -f1)" in
    1.2.3:8132424e616fda316336c84547497c6003d97ed55f62c6932bbd683c927b019e|\
    1.2.4:8aae00c109bb6c4dee1fd10d791aec4cd17ecea7022456187dab5f498bd4c2b4) ;;
    *) echo 'Unexpected Electron release' >&2; exit 1 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
root=$tmp/root
pkg=$tmp/candidate
mkdir -p "$root"/{usr/bin,etc/alternatives,var/lib/dpkg/{updates,info,alternatives,triggers},var/log,dev,home/test} "$pkg"/{DEBIAN,opt/Netcatty}
ln -s usr/bin "$root/bin"
mkdir "$root/usr/sbin"
cp /usr/sbin/{ldconfig,start-stop-daemon} "$root/usr/sbin/"
touch "$root/dev/null"
cp /var/lib/dpkg/status "$root/var/lib/dpkg/status"
cp /var/lib/dpkg/info/*.list "$root/var/lib/dpkg/info/"
! grep -qx 'Package: netcatty' "$root/var/lib/dpkg/status" || exit 1
for exe in /usr/bin/{bash,dash,update-alternatives,ln,rm,chmod,readlink}; do
    cp "$exe" "$root/usr/bin/"
    ldd "$exe" | awk '/=> \//{print $3} $1 ~ /^\//{print $1}' | xargs cp -L --parents -t "$root"
done
ln -s dash "$root/bin/sh"
if (( $# )); then
    unshare -mn dpkg --root="$root" --log="$root/var/log/dpkg.log" --no-triggers -i "$@"
fi
profile=$root/home/test
mkdir -p "$profile/.config/netcatty/Local Storage/leveldb" "$profile/.local/share/netcatty-gpui/backups"
echo synthetic >"$profile/.config/netcatty/Local Storage/leveldb/CURRENT"
echo old-backup >"$profile/.config/netcatty/backup.enc"
inventory() {
    find "$profile" -type f -print0 | sort -z | xargs -0 sha256sum
}
inventory >"$tmp/profile"
install -m755 "$app" "$pkg/opt/Netcatty/netcatty"
cat >"$pkg/DEBIAN/control" <<EOF
Package: netcatty
Version: 1.2.5~gpui.lab1
Architecture: amd64
Maintainer: Lab <lab@example.invalid>
Description: Disposable upgrade fixture only
EOF
printf '%s\n' '#!/bin/sh' '[ ! -f /etc/fail-configure ] || exit 73' 'exec update-alternatives --install /usr/bin/netcatty netcatty /opt/Netcatty/netcatty 100' >"$pkg/DEBIAN/postinst"
chmod 755 "$pkg/DEBIAN/postinst"
dpkg-deb -Znone --build "$pkg" "$tmp/test.deb"
manager=(dpkg --root="$root" --log="$root/var/log/dpkg.log" --no-triggers)
status() {
    dpkg-query --admindir="$root/var/lib/dpkg" -W -f='${Status} ${Version}' netcatty
}
installed() {
    [[ $(status) == "install ok installed $1" ]]
    [[ $(readlink "$root/usr/bin/netcatty") == /etc/alternatives/netcatty ]]
    [[ $(readlink "$root/etc/alternatives/netcatty") == /opt/Netcatty/netcatty ]]
    inventory | cmp - "$tmp/profile"
}
install_check() {
    unshare -mn "${manager[@]}" -i "$1"
    installed "$2"
}
install_check "$deb" "$version"
sha256sum "$root/opt/Netcatty/netcatty" >"$tmp/original"
# A private bind mount makes the kernel reject replacement of this exact file.
if unshare -mn bash -ec 'mount --bind "$1" "$1"; shift; exec "$@"' _ \
    "$root/opt/Netcatty/netcatty" "${manager[@]}" -i "$tmp/test.deb" >"$tmp/busy" 2>&1; then
    exit 1
fi
grep -E "backup link of './opt/Netcatty/netcatty'.*Invalid cross-device link" "$tmp/busy"
sha256sum -c "$tmp/original"
inventory | cmp - "$tmp/profile"
echo "after failed replacement: $(status)"
installed "$version"
[[ $(stat -c %a "$root/opt/Netcatty/chrome-sandbox") == 4755 ]]
install_check "$deb" "$version"
touch "$root/etc/fail-configure"
if unshare -mn "${manager[@]}" -i "$tmp/test.deb" >"$tmp/failed" 2>&1; then
    exit 1
fi
grep -F 'exit status 73' "$tmp/failed"
[[ $(status) == 'install ok half-configured 1.2.5~gpui.lab1' ]]
inventory | cmp - "$tmp/profile"
rm "$root/etc/fail-configure"
unshare -mn "${manager[@]}" --configure netcatty
installed 1.2.5~gpui.lab1
cmp "$root/opt/Netcatty/netcatty" "$app"
[[ ! -e $root/opt/Netcatty/chrome-sandbox ]]
native=$profile/.local/share/netcatty-gpui
echo new-vault >"$native/vault.json"
echo protected >"$native/backups/before_restore.enc"
echo pending >"$native/.electron-first-window"
inventory >"$tmp/profile"
install_check "$deb" "$version"
sha256sum -c "$tmp/original"
[[ $(stat -c %a "$root/opt/Netcatty/chrome-sandbox") == 4755 ]]
install_check "$tmp/test.deb" 1.2.5~gpui.lab1
cmp "$root/opt/Netcatty/netcatty" "$app"
echo "verified $version: replacement failure, configure retry, downgrade and re-upgrade"
