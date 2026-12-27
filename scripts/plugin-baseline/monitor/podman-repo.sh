#!/bin/bash
# Prepare a local signed APK mirror. Only this preparation step needs network.
set -euo pipefail
image=docker.io/library/alpine:latest
container image inspect "$image" | grep -q 'sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc'
repo=$(mktemp -d "${TMPDIR:-/tmp}/monitor-apk.XXXXXXXX")
name=nc-apk-$(uuidgen | tr A-Z a-z)
base=https://cdn.alpinelinux.org/v3.25
for section in main community; do
  mkdir -p "$repo/$section/aarch64"
  curl -fsSL --retry 2 "$base/$section/aarch64/APKINDEX.tar.gz" -o "$repo/$section/aarch64/APKINDEX.tar.gz"
done
container run --network none --name "$name" -d "$image" sleep 300 >/dev/null
cleanup() {
  container stop "$name" >/dev/null || container stop "$name" >/dev/null
  container delete "$name" >/dev/null
}
trap cleanup EXIT
container cp "$repo/." "$name:/tmp/" >/dev/null
# Let apk authenticate both indices and resolve all dependencies.
container exec "$name" apk fetch --url --recursive --simulate --no-network \
  --repositories-file /dev/null -X /tmp/main -X /tmp/community podman=6.2.1-r0 |
  sed 's@^/tmp/@@' | grep -E '^(main|community)/aarch64/[a-zA-Z0-9._+-]+\.apk$' > "$repo/packages"
grep -qx 'community/aarch64/podman-6\.2\.1-r0\.apk' "$repo/packages"
export base repo
xargs -P6 -n1 sh -ec 'curl -fsSL --retry 2 --max-time 180 "$base/$1" -o "$repo/$1"' _ < "$repo/packages"
printf '%s\n' "$repo"
