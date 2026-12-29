#!/usr/bin/env bash
# Run from the repository root with both native packages in dist/.
set -euo pipefail
docker run --rm -v "$PWD/dist:/packages:ro" almalinux:8@sha256:768bedc30fe0a536adb0a65d2eddb7caad364e514fbddd0ae9e026975f590342 bash -eu -c '
  dnf install -y --setopt=install_weak_deps=False /packages/*.rpm
  test "$(getconf GNU_LIBC_VERSION)" = "glibc 2.28"
  test "$(readlink -f /usr/bin/netcatty)" = /usr/lib/netcatty/netcatty
  export LD_BIND_NOW=1
  PATH="" /usr/bin/netcatty --check-bundled-assets
  for tool in /usr/lib/netcatty/resources/media/*/ff{mpeg,probe,play}; do
    PATH="" "$tool" -version >/dev/null
  done
'
docker run --rm -v "$PWD/dist:/packages:ro" ubuntu:24.04 bash -eu -c '
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y --no-install-recommends /packages/*.deb
  PATH="" /usr/bin/netcatty --check-bundled-assets
  for tool in /usr/lib/netcatty/resources/media/*/ff{mpeg,probe,play}; do
    PATH="" "$tool" -version >/dev/null
  done
'
