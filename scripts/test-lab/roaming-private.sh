#!/usr/bin/env bash
set -euo pipefail
export PATH=/usr/local/bin:/usr/sbin:/usr/bin:/bin
[[ $# == 2 && $1 =~ ^(vault-)?(et|mosh)$ && $EUID == 0 && -x $2 && ${FOCUS_CASE:-click-split} =~ ^((click|direct)-(combo|split)|late)$ ]] || {
    echo 'Usage (root): FOCUS_CASE=direct-split bash roaming-private.sh [vault-]et|[vault-]mosh /path/to/netcatty-gpui' >&2
    exit 2
}
binary=$(realpath "$2")
lab=$(dirname "$(realpath "$0")")
for tool in unshare ip sshd ssh-keygen xvfb-run Xvfb xauth xdotool xlsatoms busctl dbus-run-session; do
    command -v "$tool" >/dev/null
done
if [[ ${1#vault-} == et ]]; then
    command -v et etserver etterminal
else
    command -v mosh-client mosh-server
fi
df -B1 / "$binary" /tmp
(( $(df -B1 --output=avail / | tail -1) > 68*1024**3 + 64*1024**2 ))
(( $(awk '/MemAvailable/ {print $2}' /proc/meminfo) > 7*1024**2 ))
trap 'df -B1 / /tmp' EXIT
env -i PATH="$PATH" LANG=C.UTF-8 FOCUS_CASE="${FOCUS_CASE:-click-split}" OLDNET="$(readlink /proc/self/ns/net)" OLDMNT="$(readlink /proc/self/ns/mnt)" \
    timeout -k 5 110 unshare -nmpf --mount-proc --kill-child bash -seu -- "$1" "$binary" "$lab" <<'PRIVATE'
test $$ = 1
test "$(readlink /proc/self/ns/net)" != "$OLDNET"
test "$(readlink /proc/self/ns/mnt)" != "$OLDMNT"
mount --make-rprivate /
mount -t tmpfs -o size=240m,mode=1777 tmpfs /tmp
mount -t tmpfs -o size=16m tmpfs /run
mount -t tmpfs -o size=8m tmpfs /var/log
mkdir /run/sshd
test "$(ip -o link show | wc -l)" = 1
ip link set lo up
ip -br addr
ulimit -c 0
mkdir -m700 /tmp/{runtime,home,config,cache,data,state}
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/runtime XDG_DATA_HOME=/tmp/data XDG_STATE_HOME=/tmp/state
export XDG_CACHE_HOME=/tmp/cache XDG_CONFIG_HOME=/tmp/config DBUS_SYSTEM_BUS_ADDRESS=unix:path=/tmp/absent
export MESA_SHADER_CACHE_DISABLE=true ET_NO_TELEMETRY=1
/usr/bin/python3 -B -c 'import gi; gi.require_version("Atspi", "2.0")'
mkdir /tmp/lab
chown 48891 /tmp/lab
{ getent passwd root sshd nobody; echo 'roamlab:*:48891:48891::/tmp/lab:/bin/bash'; } >/tmp/passwd
mount --bind /tmp/passwd /etc/passwd
echo 'if [[ $- == *i* ]]; then trap '\''echo $$ > /tmp/lab/ended'\'' EXIT; echo $$ > /tmp/lab/ready; fi' >/tmp/lab/.bashrc
cp /tmp/lab/.bashrc /tmp/lab/.bash_profile
for key in client server; do ssh-keygen -q -t ed25519 -N '' -f /tmp/"$key"; done
cp /tmp/client.pub /tmp/lab/authorized_keys
chown 48891 /tmp/lab/authorized_keys
/usr/sbin/sshd -f /dev/null -h /tmp/server -p 24491 -o ListenAddress=127.0.0.1 \
    -o PidFile=/tmp/sshd.pid -o AllowUsers=roamlab -o PasswordAuthentication=no \
    -o DisableForwarding=yes -o AuthorizedKeysFile=/tmp/lab/authorized_keys -E /tmp/ssh.log
if [[ ${1#vault-} == et ]]; then
    et --version
    etserver --bindip=127.0.0.1 --port=24492 --telemetry=false --logdir=/tmp >/tmp/server.log 2>&1 &
    for attempt in {1..50}; do
        if grep -q '0100007F:5FAC .* 0A ' /proc/net/tcp; then break; fi
        sleep .1
    done
    grep -q '0100007F:5FAC .* 0A ' /proc/net/tcp || { echo 'No ET listener' >&2; exit 1; }
fi
xvfb-run -a -s '-screen 0 1440x1000x24 -nolisten tcp' dbus-run-session -- \
    /usr/bin/python3 -Bu "$3/roaming-private.py" "$1" "$2"
PRIVATE
