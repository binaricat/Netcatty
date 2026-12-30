#!/bin/bash
# macOS arm64, Apple container. No desktop login or external listener.
set -euo pipefail
: "${NETCATTY_TEST_BINARY:?Set the GPUI UI test binary path}"
package=${1:?Pass monitor.ncpkg}
image=docker.io/library/alpine:latest
container image inspect "$image" | grep -q 'sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc'
tmp=$(mktemp -d "${TMPDIR:-/tmp}/nc-probes.XXXXXXXX")
name=nc-probe-$(uuidgen | tr A-Z a-z)
repo=${NETCATTY_DESKTOP_REPO:-"$tmp/repo"}
mkdir -p "$repo"
cleanup() {
  container stop "$name" >/dev/null || true
  container delete "$name" >/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT
container run --network none -v "$repo:/repo:ro" --name "$name" -d "$image" sleep 600 >/dev/null
packages=(xrdp=0.10.6.1-r0 tigervnc=1.16.2-r1)
if [[ -z "${NETCATTY_DESKTOP_REPO:-}" ]]; then
  base=https://cdn.alpinelinux.org/v3.25
  for section in main community; do
    mkdir -p "$repo/$section/aarch64"
    curl -fsSL --retry 2 "$base/$section/aarch64/APKINDEX.tar.gz" -o "$repo/$section/aarch64/APKINDEX.tar.gz"
  done
  container exec "$name" apk fetch --url --recursive --simulate --no-network \
    --repositories-file /dev/null -X /repo/main -X /repo/community "${packages[@]}" |
    sed 's@^/repo/@@' | grep -E '^(main|community)/aarch64/[a-zA-Z0-9._+-]+\.apk$' > "$tmp/packages"
  export base repo
  xargs -P6 -n1 sh -ec 'curl -fsSL --retry 2 --max-time 90 "$base/$1" -o "$repo/$1"' _ < "$tmp/packages"
fi
container exec "$name" apk add --no-network --repositories-file /dev/null \
  -X /repo/main -X /repo/community "${packages[@]}"
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$tmp/key.pem" -out "$tmp/cert.pem" \
  -days 1 -subj /CN=localhost 2>/dev/null
tar -cf - -C "$tmp" key.pem cert.pem | container exec -i "$name" tar -xf - -C /etc/xrdp
container exec "$name" sh -ec 'mkdir -p /run/xrdp; umask 077; head -c 15 /dev/urandom | base64 | vncpasswd -f >/tmp/pass'
container exec -d "$name" xrdp --nodaemon
container exec -d "$name" Xvnc :1 -localhost -nolisten tcp -rfbauth /tmp/pass
container exec "$name" sh -ec 'for n in $(seq 1 50); do
  if netstat -lnt | grep -q ":3389 " && netstat -lnt | grep -q ":5901 "; then exit 0; fi
  sleep .1
done; exit 1'
python3 -B "$(dirname "$0")/desktop-probes.py" "$name" "$package" "$NETCATTY_TEST_BINARY"
