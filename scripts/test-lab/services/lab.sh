#!/bin/bash
# Reusable P1 service lab: RDP, VNC, WebDAV, S3-compatible storage, and an SSH
# jump target with port forwarding. Every service runs on 127.0.0.1 only with
# synthetic accounts; `stop` removes containers, networks, files and accounts.
#
#   scripts/test-lab/services/lab.sh start|stop|status|credentials
#
# Environment:
#   NETCATTY_TESTLAB_SERVICES_ROOT  private root (default /tmp/netcatty-services-$UID)
#   NETCATTY_TESTLAB_SERVICES_SET   services to start, space separated
#                                   (default "ssh rdp vnc webdav s3")
#   NETCATTY_TESTLAB_SERVICES_PYTHON venv python for WebDAV (default $ROOT/venv/bin/python)
#
# Ports (fixed so client fixtures can hard-code them):
#   22222 SSH jump (keys and password), 22223 SFTP-only chroot account
#   22224 SSH target reached through the jump, 22225 HTTP echo on the target
#   23389 RDP (TLS, no NLA), 23590 VNC
#   WebDAV 23610, S3 23620 (both plain HTTP, loopback only)
set -uo pipefail

ROOT=${NETCATTY_TESTLAB_SERVICES_ROOT:-/tmp/netcatty-services-$UID}
SET=${NETCATTY_TESTLAB_SERVICES_SET:-"ssh rdp vnc webdav s3"}
HERE=$(cd "$(dirname "$0")" && pwd)
SSH_PORT=22222 SFTP_PORT=22223 TARGET_PORT=22224 ECHO_PORT=22225
RDP_PORT=23389 VNC_PORT=23590 WEBDAV_PORT=23610 S3_PORT=23620
USERS="netcattylab1 netcattylab2"
SSH_IMAGE=netcatty-gpui-test-host:local
RDP_IMAGE=netcatty-rdp:1
VNC_IMAGE=netcatty-testlab-vnc:1
JUMP=netcatty-jump-$UID TARGET=netcatty-target-$UID RDP=netcatty-rdp-$UID
VNC=netcatty-vnc-$UID NET=netcatty-services-$UID

log() { printf '[services] %s\n' "$*"; }
die() { printf '[services] %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

docker_rm() {
    local id
    id=$(docker ps -aq --no-trunc --filter "name=^/$1$")
    [[ -n $id ]] && docker rm -f "$id" >/dev/null
}
docker_net_rm() {
    docker network ls --filter "name=^$1$" --format '{{.Name}}' | grep -qx "$1" &&
        docker network rm "$1" >/dev/null
}

stop() {
    local d
    for d in "$JUMP" "$TARGET" "$RDP" "$VNC"; do docker_rm "$d"; done
    docker_net_rm "$NET"
    if [[ -d $ROOT ]]; then
        for pidfile in "$ROOT"/*.pid; do
            [[ -f $pidfile ]] || continue
            pid=$(cat "$pidfile")
            [[ $pid =~ ^[0-9]+$ ]] || continue
            if [[ $(readlink -f "/proc/$pid/cwd" 2>/dev/null) == "$ROOT" ]]; then
                kill "$pid" 2>/dev/null
                for _ in $(seq 1 50); do
                    kill -0 "$pid" 2>/dev/null || break
                    sleep .05
                done
                kill -9 "$pid" 2>/dev/null
            fi
        done
        # The WebDAV/S3 helpers inherit $ROOT as cwd; after the directory is gone
        # their cwd shows as "(deleted)", so also match that and the recorded args.
        for pid in $(pgrep -f "$ROOT/(s3/rclone|venv/bin/python)" 2>/dev/null); do
            [[ $pid == "$$" ]] && continue
            kill "$pid" 2>/dev/null
            for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep .05; done
            kill -9 "$pid" 2>/dev/null
        done
        rm -rf "$ROOT"
    fi
    log "stopped"
}

wait_port() {
    for _ in $(seq 1 100); do
        (echo >/dev/tcp/127.0.0.1/"$1") 2>/dev/null && return 0
        sleep .1
    done
    return 1
}

ensure_image() {
    docker image inspect "$1" >/dev/null 2>&1 && return 0
    case $1 in
        "$SSH_IMAGE") docker build -q -t "$SSH_IMAGE" "$HERE/.." >/dev/null ;;
        "$RDP_IMAGE") docker build -q -t "$RDP_IMAGE" "$HERE/../rdp" >/dev/null ;;
        *) return 1 ;;
    esac
}

start_ssh() {
    ensure_image "$SSH_IMAGE" || die "SSH image $SSH_IMAGE missing and cannot build"
    ensure_image "$RDP_IMAGE" >/dev/null 2>&1 || true
    mkdir -p "$ROOT/ssh"
    chmod 700 "$ROOT/ssh"
    [[ -f $ROOT/ssh/id_ed25519 ]] || ssh-keygen -q -t ed25519 -N '' -C netcatty-services-key -f "$ROOT/ssh/id_ed25519"
    [[ -f $ROOT/ssh/id_ed25519_pass ]] || ssh-keygen -q -t ed25519 -N key-passphrase-123 \
        -C netcatty-services-pass -f "$ROOT/ssh/id_ed25519_pass"
    chmod 600 "$ROOT"/ssh/id_ed25519*
    # Same host key in both containers so the jump/target pair is stable within a run.
    [[ -f $ROOT/ssh/ssh_host_ed25519_key ]] || ssh-keygen -q -t ed25519 -N '' -f "$ROOT/ssh/ssh_host_ed25519_key"
    rm -f "$ROOT/ssh/ssh_host_ed25519_key.pub"
    ssh-keygen -q -y -f "$ROOT/ssh/ssh_host_ed25519_key" > "$ROOT/ssh/ssh_host_ed25519_key.pub"
    cp "$HERE/target.sh" "$HERE/sftp-only.sh" "$HERE/echo.py" "$ROOT/ssh/"
    local pw
    pw=$(openssl rand -hex 12)
    printf '%s\n' "$pw" > "$ROOT/ssh/password"
    chmod 600 "$ROOT/ssh/password"

    docker run -d --network "$NET" --name "$JUMP" --hostname netcatty-jump --init \
        --memory 512m --cpus 1 --pids-limit 256 --log-driver none \
        -p 127.0.0.1:$SSH_PORT:22 -p 127.0.0.1:$SFTP_PORT:2223 \
        -e LAB_PASSWORD="$pw" -e LAB_USERS="$USERS" -e LAB_TARGET="$TARGET" -e LAB_PORT=22 \
        -e LAB_TARGET_PORT=$TARGET_PORT -e LAB_SFTP_PORT=2223 \
        -v "$ROOT/ssh:/lab:ro" "$SSH_IMAGE" >/dev/null
    docker run -d --network "$NET" --name "$TARGET" --hostname netcatty-target --init --entrypoint sleep \
        --memory 512m --cpus 1 --pids-limit 256 --log-driver none \
        -e LAB_PORT=22 -e LAB_ECHO_PORT=$ECHO_PORT -e LAB_USERS="$USERS" -e LAB_PASSWORD="$pw" \
        -v "$ROOT/ssh:/lab:ro" "$SSH_IMAGE" infinity >/dev/null
    docker exec -d "$TARGET" sh -eu /lab/target.sh
    docker exec -d "$JUMP" sh -eu /lab/target.sh
    docker exec -d "$JUMP" sh -eu /lab/sftp-only.sh
    wait_port $SSH_PORT || die "SSH jump did not listen"
    wait_port $SFTP_PORT || die "SFTP account did not listen"
    for _ in $(seq 1 50); do
        docker exec "$TARGET" sh -c 'exec 3<>/dev/tcp/127.0.0.1/'"$ECHO_PORT" 2>/dev/null && break
        sleep .1
    done || die "echo service did not listen inside $TARGET"
    log "ssh: jump 127.0.0.1:$SSH_PORT, sftp-only 127.0.0.1:$SFTP_PORT, target $TARGET:$TARGET_PORT, echo $TARGET:$ECHO_PORT"
}

start_rdp() {
    ensure_image "$RDP_IMAGE" || die "RDP image $RDP_IMAGE missing; build scripts/test-lab/rdp"
    docker run -d --network "$NET" --name "$RDP" --init --memory 512m --cpus 1 \
        --pids-limit 128 --tmpfs /run --log-driver none -p 127.0.0.1:$RDP_PORT:3389 "$RDP_IMAGE" >/dev/null
    mkdir -p "$ROOT/rdp" && chmod 700 "$ROOT/rdp"
    for _ in $(seq 1 60); do
        python3 - "$RDP_PORT" <<'PY' && break
import socket, ssl, sys
with socket.create_connection(('127.0.0.1', int(sys.argv[1])), timeout=2) as s:
    s.sendall(bytes.fromhex('030000130ee000000000000100080001000000'))
    if s.recv(19, socket.MSG_WAITALL)[11:12] != b'\x02':
        raise SystemExit(1)
    with ssl._create_unverified_context().wrap_socket(s) as tls:
        tls.recv(1)
PY
        sleep .3
    done || die "RDP did not answer TLS"
    docker cp "$RDP:/run/password" "$ROOT/rdp/password" >/dev/null 2>&1 || true
    chmod 600 "$ROOT/rdp/password" 2>/dev/null || true
    log "rdp: 127.0.0.1:$RDP_PORT (user lab, TLS)"
}

start_vnc() {
    docker build -q -t "$VNC_IMAGE" "$HERE/vnc" >/dev/null || die "VNC image build failed"
    mkdir -p "$ROOT/vnc" && chmod 700 "$ROOT/vnc"
    local pw
    pw=$(openssl rand -hex 10)
    printf '%s\n' "$pw" > "$ROOT/vnc/password"
    chmod 600 "$ROOT/vnc/password"
    docker run -d --network "$NET" --name "$VNC" --init --memory 512m --cpus 1 \
        --pids-limit 128 --log-driver none -e LAB_VNC_PASSWORD="$pw" \
        -p 127.0.0.1:$VNC_PORT:5900 "$VNC_IMAGE" >/dev/null
    for _ in $(seq 1 60); do
        [[ $(docker inspect -f '{{.State.Status}}' "$VNC") == running ]] || break
        (echo >/dev/tcp/127.0.0.1/$VNC_PORT) 2>/dev/null && break
        sleep .3
    done
    [[ $(docker inspect -f '{{.State.Status}}' "$VNC") == running ]] || die "VNC exited: $(docker logs "$VNC" 2>&1 | tail -3)"
    log "vnc: 127.0.0.1:$VNC_PORT (password in $ROOT/vnc/password)"
}

ensure_python() {
    local py=${NETCATTY_TESTLAB_SERVICES_PYTHON:-$ROOT/venv/bin/python}
    if [[ ! -x $py ]]; then
        python3 -m venv "$ROOT/venv" >/dev/null || die "python3-venv missing"
        "$ROOT/venv/bin/pip" install -q --disable-pip-version-check \
            wsgidav==4.3.3 cheroot==11.1.2 >/dev/null || die "WebDAV dependency install failed"
        py=$ROOT/venv/bin/python
    fi
    "$py" -c 'import wsgidav, cheroot' 2>/dev/null || die "WebDAV dependencies missing in $py"
    printf '%s\n' "$py"
}

start_webdav() {
    local py user pw
    py=$(ensure_python) || exit 1
    user=labwebdav
    pw=$(openssl rand -hex 12)
    mkdir -p "$ROOT/webdav/root" "$ROOT/webdav/log" && chmod 700 "$ROOT/webdav"
    (cd "$ROOT" && "$py" - "$WEBDAV_PORT" "$user" "$pw" >webdav/out.log 2>&1 & echo $! >webdav.pid) <<'PY'
import sys
from cheroot import wsgi
from wsgidav.wsgidav_app import WsgiDAVApp
port, user, password = int(sys.argv[1]), sys.argv[2], sys.argv[3]
app = WsgiDAVApp({
    'host': '127.0.0.1', 'port': port, 'provider_mapping': {'/dav': 'webdav/root'},
    'simple_dc': {'user_mapping': {'*': {user: {'password': password}}}},
    'verbose': 1, 'logging': {'enable_loggers': []}, 'http_authenticator': {'accept_basic': True, 'accept_digest': False},
})
server = wsgi.Server(('127.0.0.1', port), app)
server.start()
PY
    wait_port $WEBDAV_PORT || die "WebDAV did not listen"
    printf '%s\n' "$pw" > "$ROOT/webdav/password"
    printf 'http://127.0.0.1:%s/dav\n%s\n%s\n' "$WEBDAV_PORT" "$user" "$pw" > "$ROOT/webdav/connections.txt"
    chmod 600 "$ROOT/webdav/connections.txt"
    log "webdav: http://127.0.0.1:$WEBDAV_PORT/dav (user $user)"
}

start_s3() {
    local rclone="$ROOT/s3/rclone"
    mkdir -p "$ROOT/s3/data" && chmod 700 "$ROOT/s3"
    if [[ ! -x $rclone ]]; then
        local zip="$ROOT/s3/rclone.zip" want
        curl -fsSL -o "$zip" https://downloads.rclone.org/v1.73.2/rclone-v1.73.2-linux-amd64.zip ||
            die "rclone download failed (S3 lab needs network once)"
        want=00a1d8cb85552b7b07bb0416559b2e78fcf9c6926662a52682d81b5f20c90535
        [[ $(sha256sum "$zip" | cut -d' ' -f1) == "$want" ]] || die "rclone checksum mismatch"
        python3 -m zipfile -e "$zip" "$ROOT/s3" && mv "$ROOT/s3/rclone-v1.73.2-linux-amd64/rclone" "$rclone" &&
            chmod 700 "$rclone" && rm -rf "$ROOT/s3/rclone.zip" "$ROOT/s3/rclone-v1.73.2-linux-amd64"
    fi
    local user pw
    user=labs3
    pw=$(openssl rand -hex 16)
    (cd "$ROOT" && RCLONE_CONFIG_S3LAB_TYPE=s3 RCLONE_CONFIG_S3LAB_PROVIDER=Other \
        RCLONE_CONFIG_S3LAB_ACCESS_KEY_ID="$user" RCLONE_CONFIG_S3LAB_SECRET_ACCESS_KEY="$pw" \
        "$rclone" serve s3 --addr "127.0.0.1:$S3_PORT" --auth-key "$user,$pw" \
        "$ROOT/s3/data" >s3/out.log 2>&1 & echo $! >s3.pid)
    wait_port $S3_PORT || die "S3 did not listen"
    printf 'http://127.0.0.1:%s\n%s\n%s\nbucket labbucket (create with: rclone mkdir)\n' "$S3_PORT" "$user" "$pw" > "$ROOT/s3/connections.txt"
    chmod 600 "$ROOT/s3/connections.txt"
    log "s3: http://127.0.0.1:$S3_PORT (user $user, forcePathStyle)"
}

credentials() {
    [[ -d $ROOT ]] || die "not started"
    echo "ssh  key:     $ROOT/ssh/id_ed25519 (passphrase key: id_ed25519_pass, passphrase key-passphrase-123)"
    echo "ssh  users:   $USERS on 127.0.0.1:$SSH_PORT; password in $ROOT/ssh/password"
    echo "ssh  sftp:    netcattylab1 on 127.0.0.1:$SFTP_PORT (chroot /files, sftp only)"
    echo "ssh  target:  $TARGET:$TARGET_PORT via jump, echo on $ECHO_PORT"
    [[ -f $ROOT/webdav/connections.txt ]] && sed 's/^/webdav /' "$ROOT/webdav/connections.txt"
    [[ -f $ROOT/s3/connections.txt ]] && sed 's/^/s3 /' "$ROOT/s3/connections.txt"
    [[ -f $ROOT/vnc/password ]] && echo "vnc  password: $ROOT/vnc/password (127.0.0.1:$VNC_PORT)"
    if [[ -n $(docker ps -q --filter "name=^/$RDP$") ]]; then
        echo "rdp  user lab, 127.0.0.1:$RDP_PORT, TLS; read the password with:"
        echo "     docker exec $RDP cat /run/password"
    fi
}

status() {
    local d
    for d in "$JUMP" "$TARGET" "$RDP" "$VNC"; do
        printf '%-28s %s\n' "$d" "$(docker ps --format '{{.Status}}' --filter "name=^/$d$" || true)"
    done
    for pidfile in "$ROOT"/*.pid; do
        [[ -f $pidfile ]] || continue
        printf '%-28s %s\n' "$(basename "$pidfile" .pid)" "$(kill -0 "$(cat "$pidfile")" 2>/dev/null && echo running || echo stopped)"
    done
    [[ -d $ROOT ]] && du -sh "$ROOT" | sed 's/^/root /'
}

case ${1:-} in
    start)
        if [[ -d $ROOT ]] || [[ -n $(docker ps -aq --filter "name=^/${JUMP}$" --filter "name=^/${RDP}$" --filter "name=^/${VNC}$" --filter "name=^/${TARGET}$") ]]; then
            die "$ROOT or $JUMP already exists; run stop first"
        fi
        umask 077
        mkdir -p "$ROOT" && chmod 700 "$ROOT"
        printf 'netcatty services lab %s\n' "$(date -u +%FT%TZ)" > "$ROOT/.lab"
        docker network create --label netcatty.lab=services -o com.docker.network.bridge.enable_icc=false "$NET" >/dev/null ||
            die "cannot create network $NET"
        trap 'stop' ERR
        for s in $SET; do "start_$s" || die "start_$s failed"; done
        trap - ERR
        status
        ;;
    stop) stop ;;
    status) status ;;
    credentials) credentials ;;
    *) echo 'usage: lab.sh start|stop|status|credentials' >&2; exit 2 ;;
esac
