#!/bin/bash
# Run the ignored GPUI history test against disposable loopback OpenSSH.
set -euo pipefail
[[ $EUID == 0 && $# == 1 && -x $1 ]] || { echo "Usage: sudo $0 /path/to/trusted-ui-test-binary" >&2; exit 2; }
exec 3<"$1"
exec env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin unshare --mount --propagation private --net --ipc --pid --fork --mount-proc /bin/bash -seu <<'LAB'
set -o pipefail
cd /
ulimit -c 0
ip link set lo up
for dir in /home /root /tmp /run /dev/shm /var/tmp /var/log; do
    mount -t tmpfs -o mode=755 tmpfs "$dir"
done
chmod 1777 /tmp /var/tmp /dev/shm
install -m755 /proc/self/fd/3 /run/ui-test
exec 3<&-
mkdir /run/sshd
install -d -m700 -o49001 -g49001 /home/testuser
install -d -m700 -o65534 -g65534 /home/runner
printf '#1700000000\nprintf fixture-history\n#1700000001\nprintf second-fixture\n' >/home/testuser/.bash_history
chown 49001:49001 /home/testuser/.bash_history
cat >/run/passwd <<'USERS'
root:x:0:0::/root:/bin/bash
sshd:x:49000:49000::/run/sshd:/usr/sbin/nologin
testuser:x:49001:49001::/home/testuser:/bin/bash
runner:x:65534:65534::/home/runner:/bin/bash
USERS
printf 'root:x:0:\nsshd:x:49000:\ntestuser:x:49001:\nrunner:x:65534:\n' >/run/group
umask 077
password=$(openssl rand -hex 24)
printf 'testuser:%s:19000:0:99999:7:::\n' "$(openssl passwd -6 -stdin <<<"$password")" >/run/shadow
for db in passwd group shadow; do mount --bind /run/"$db" /etc/"$db"; done
ssh-keygen -q -t ed25519 -N '' -f /run/host
cat >/run/config <<'CONFIG'
ListenAddress 127.0.0.1
Port 2222
PidFile /run/server.pid
HostKey /run/host
UsePAM no
PasswordAuthentication yes
PermitRootLogin no
AllowUsers testuser
DisableForwarding yes
AuthorizedKeysFile none
Subsystem sftp internal-sftp
CONFIG
/usr/sbin/sshd -D -e -f /run/config &
server=$!
trap 'kill "$server" 2>/dev/null || :; wait "$server" || :' EXIT
for i in {1..100}; do [[ -s /run/server.pid ]] && break; sleep .02; done
[[ -s /run/server.pid ]]
export HOME=/home/runner XDG_RUNTIME_DIR=/home/runner NETCATTY_HISTORY_TEST_PORT=2222
export NETCATTY_SSH_TEST_PASSWORD="$password"
cd "$HOME"
setpriv --reuid=65534 --regid=65534 --clear-groups --no-new-privs /run/ui-test --ignored --exact \
    shell::command_history::host_history_reads_the_focused_ssh_session_and_stays_out_of_the_vault \
    --test-threads=1 | tee /run/result
grep -q '^test result: ok. 1 passed;' /run/result
LAB
