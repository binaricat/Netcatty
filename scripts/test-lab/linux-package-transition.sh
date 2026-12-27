#!/usr/bin/env bash
# Run only on a disposable container, never against an installed user profile.
# Inputs must be locally supplied, release-verified AMD64 packages.
set -euo pipefail
if [ "$#" -ne 4 ]; then
  echo "Usage: $0 deb|rpm ELECTRON_PACKAGE NATIVE_PACKAGE NEXT_NATIVE_PACKAGE" >&2
  exit 2
fi
format=$1
case "$format" in
  deb) image=ubuntu:24.04 ;;
  rpm) image=fedora:43 ;;
  *) exit 2 ;;
esac
for package in "${@:2}"; do
  test -f "$package"
  sha256sum "$package"
done
docker run --rm -i --cap-drop=MAC_ADMIN --cap-drop=SYS_ADMIN \
  --security-opt no-new-privileges \
  --mount "type=bind,src=$(realpath "$2"),dst=/tmp/electron.$format,readonly" \
  --mount "type=bind,src=$(realpath "$3"),dst=/tmp/native.$format,readonly" \
  --mount "type=bind,src=$(realpath "$4"),dst=/tmp/next.$format,readonly" \
  "$image" sh -eu -s -- "$format" <<'CONTAINER'
format=$1
if [ "$format" = deb ]; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update
  install_package() { apt-get -y --allow-downgrades install "$1"; }
  remove_package() { apt-get -y remove netcatty; }
  installed_version() { dpkg-query -W netcatty; }
else
  install_package() { dnf -y install "$1"; }
  remove_package() { dnf -y remove netcatty; }
  installed_version() { rpm -q netcatty; }
fi
mkdir -p /home/lab/.config/netcatty
marker=/home/lab/.config/netcatty/marker
printf 'disposable profile marker\n' > "$marker"
digest=$(sha256sum "$marker")
verify_profile() { test "$(sha256sum "$marker")" = "$digest"; }
verify_native() {
  installed_version
  test "$(readlink -f /usr/bin/netcatty)" = /usr/lib/netcatty/netcatty
  test -x /usr/lib/netcatty/netcatty
  test ! -e /usr/lib/netcatty/netcatty-gpui
  test "$(readlink /opt/Netcatty/netcatty)" = /usr/lib/netcatty/netcatty-legacy-relauncher
  test "$(stat -c '%a' /usr/lib/netcatty/netcatty-legacy-relauncher)" = 755
  PATH="" /usr/bin/netcatty --check-bundled-assets
  verify_profile
}
verify_electron() {
  installed_version
  test "$(readlink -f /usr/bin/netcatty)" = /opt/Netcatty/netcatty
  test -x /usr/bin/netcatty
  verify_profile
}
install_package "/tmp/electron.$format"
verify_electron
install_package "/tmp/native.$format"
verify_native
# Simulate exactly the obsolete owned launcher symlink from the previous
# native preview; the next package must repair it even if the target is gone.
rm -- /usr/bin/netcatty
ln -s ../lib/netcatty/netcatty-gpui /usr/bin/netcatty
install_package "/tmp/next.$format"
verify_native
if [ "$format" = rpm ]; then
  dnf -y downgrade /tmp/electron.rpm
else
  install_package /tmp/electron.deb
fi
verify_electron
install_package "/tmp/native.$format"
verify_native
remove_package
test ! -e /usr/bin/netcatty
test ! -L /usr/bin/netcatty
verify_profile
# A fresh native installation must not overwrite an unrelated local path.
printf 'unrelated fixture\n' > /usr/bin/netcatty
if install_package "/tmp/native.$format"; then
  # RPM can report success despite a failed posttransaction scriptlet.
  test "$format" = rpm
fi
test "$(cat /usr/bin/netcatty)" = "unrelated fixture"
verify_profile
echo "$format package transition regression PASS"
CONTAINER
