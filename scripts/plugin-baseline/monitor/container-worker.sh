#!/bin/sh
# Invoked only in the private container guest. Build from its own Alpine files.
set -eu
cd /
case "$1" in
  docker) image=nc-monitor-worker:local ;;
  podman) image=localhost/nc-monitor-worker:local ;;
  *) exit 1 ;;
esac
tar -chf - bin/busybox lib/ld-musl-aarch64.so.1 | "$1" import - "$image"
engine=$1
cores=$2
if [ "$3" = user ]; then
  # Only share the PID namespace of this disposable, offline Linux guest.
  set -- --cgroup-parent=/monitor --pid=host
else
  set --
fi
"$engine" run "$@" --memory 128m -d --name queue-worker --network none --stop-timeout 3 "$image" /bin/busybox sh -c '
trap "echo nc-stop-停止; exit 0" TERM
mib=0
if [ -f /last ]; then read -r mib </last; fi
mib=$((mib+8))
echo "$mib" >/last
/bin/busybox rm -f /ready
payload=$(/bin/busybox head -c "$((mib*1048576))" /dev/zero | /bin/busybox tr "\000" x)
[ "${#payload}" = "$((mib*1048576))" ] || exit 1
if [ "$2" = 2 ]; then
  # Keep the workload in the offline guest and bound it even on test failure.
  for n in 1 2; do
    /bin/busybox timeout -s KILL 90 /bin/busybox yes >/dev/null &
  done
fi
echo "$mib" >/ready
echo nc-start-启动
while :; do
  if [ "$1" = docker ] && [ "$2" = 1 ]; then
    /bin/busybox head -c 4194304 /dev/zero | /bin/busybox sha256sum >/dev/null
  fi
  /bin/busybox sleep 0.1
done' worker "$engine" "$cores"
