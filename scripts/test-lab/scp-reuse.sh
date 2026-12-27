#!/usr/bin/env bash
# Linux x86_64. Build scripts/test-lab/Dockerfile locally first. Pass the executable
# printed by cargo test --locked -p netcatty-transport --test scp_reuse --no-run.
set -euo pipefail
binary=$(realpath "${1:?expected the scp_reuse test executable}")
[[ -x $binary && $(basename "$binary") == scp_reuse-* ]]
image=${NETCATTY_TEST_SSH_IMAGE:-netcatty-gpui-test-host:local}
unset DOCKER_CONTEXT
export DOCKER_HOST=unix:///var/run/docker.sock
image=$(docker image inspect --format '{{.Id}}' "$image")
server= client=
cleanup() {
    if [[ $client ]]; then docker rm -f "$client" >/dev/null; fi
    if [[ $server ]]; then docker rm -f "$server" >/dev/null; fi
}
trap cleanup EXIT
create() {
    docker create --pull never --network "$1" --pids-limit 64 --entrypoint sleep "$image" infinity
}
server=$(create none)
client=$(create "container:$server")
for id in "$server" "$client"; do
    [[ $(docker inspect -f '{{len .Mounts}} {{.HostConfig.Privileged}}' "$id") == '0 false' ]]
    docker start "$id" >/dev/null
    [[ $(docker exec "$id" ls /sys/class/net) == lo ]]
    routes=$(docker exec "$id" ip route)
    [[ -z $routes ]]
done
echo 'Two disposable filesystems, no volumes, only loopback'

# Copy just the trusted test executable and its glibc runtime into the Alpine client.
loader=/lib64/ld-linux-x86-64.so.2
docker exec "$client" mkdir /probe
docker cp -L "$loader" "$client:/probe/loader"
libs=$("$loader" --list "$binary")
while read -r lib; do
    docker cp -L "$lib" "$client:/probe/${lib##*/}"
done < <(awk '$2 == "=>" && $3 ~ /^\// {print $3}' <<<"$libs")
docker cp "$binary" "$client:/probe/test"
docker exec "$client" chmod 755 /probe/test

# No SFTP subsystem. Only the disposable fixture account may authenticate.
docker exec "$server" adduser -D -s /bin/sh fixture
if [[ ${2:-} ]]; then
    docker cp "$(dirname "$0")/scp-asyncssh.py" "$server:/tmp/peer.py"
    docker exec "$server" mkdir /tmp/deps
    for wheel in "$2"/*.whl; do
        docker cp "$wheel" "$server:/tmp/pkg.whl"
        docker exec "$server" python3 -m zipfile -e /tmp/pkg.whl /tmp/deps
    done
    docker exec -du fixture -w /home/fixture "$server" sh -ec '
        exec env -i HOME=/home/fixture PATH=/usr/bin:/bin PYTHONPATH=/tmp/deps \
            NETCATTY_SCP_LAB=isolated python3 -u /tmp/peer.py >/tmp/server.log 2>&1'
    docker exec "$server" timeout 20 sh -c 'until test -f /tmp/ready; do sleep .05; done' || {
        docker exec "$server" cat /tmp/server.log
        exit 1
    }
else
docker exec -i "$server" sh -eu <<'SH'
mkdir -p /run/sshd
echo 'fixture:fixture-only' | chpasswd
ssh-keygen -q -t ed25519 -N '' -f /tmp/key
cat >/tmp/sshd.conf <<'CONF'
ListenAddress 127.0.0.1
Port 22222
HostKey /tmp/key
AllowUsers fixture
PasswordAuthentication yes
DisableForwarding yes
LogLevel DEBUG2
CONF
/usr/sbin/sshd -E /tmp/server.log -f /tmp/sshd.conf
SH
fi
status=0
docker exec -u nobody "$client" timeout 60 env -i HOME=/tmp PATH=/usr/bin:/bin \
    NETCATTY_SCP_LAB=isolated RUST_BACKTRACE=1 /probe/loader --library-path /probe \
    /probe/test --ignored --exact scp_reuses_shell_after_two_writes --nocapture || status=$?
if [[ ${2:-} ]]; then
    docker exec "$server" timeout 3 sh -c 'until test -f /tmp/closed; do sleep .05; done' || status=1
    docker exec "$server" sh -ec '
        cat /tmp/server.log
        for payload in /home/fixture/roundtrip/*.bin; do
            if test -f "$payload"; then sha256sum "$payload"; fi
        done
        test "$(grep -c " authenticated$" /tmp/server.log)" = 1
        grep -q "closed by client" /tmp/server.log
        ! grep -q "Traceback" /tmp/server.log
    ' || status=1
else
docker exec "$server" sh -ec '
    grep -Ei "Accepted password|Starting session|Close session|disconnect|Connection (closed|reset)|fatal|error:" /tmp/server.log
    test "$(grep -c "Accepted password" /tmp/server.log)" = 1
    grep -q "closed by client" /tmp/server.log
' || status=1
fi
exit "$status"
