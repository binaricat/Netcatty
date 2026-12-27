#!/usr/bin/env bash
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
case ${1:-} in
    check|start|test) ;;
    permissions) [[ -n ${2:-} ]] || { echo 'permissions requires libtest' >&2; exit 2; } ;;
    *) echo 'usage: lab.sh check|start|test [libtest [build-root]] | permissions libtest [build-root]' >&2; exit 2 ;;
esac
for tool in unshare mount ip sshd ssh-keygen sftp zip unzip cmp getent; do
    command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; exit 1; }
done
[[ $EUID == 0 && -d /run/sshd ]] || { echo 'need root and /run/sshd' >&2; exit 1; }
bin=''
root=$(realpath "${3:-$(dirname "$0")/../../..}")
if [[ -n ${2:-} ]]; then
    bin=$(realpath "$2")
    [[ -x $bin && -d $root/app && -d $root/evidence && ! -L $root/evidence ]] || exit 2
fi

lab() {
    set -euo pipefail
    ip link set lo up
    [[ -z $(ip route) ]]
    mount -t tmpfs -o mode=755 tmpfs /run/sshd
    cd /run/sshd
    export HOME=$PWD/client TMPDIR=$PWD/client
    mkdir -m700 client
    mkdir -p jail/files evidence/test-lab
    if [[ -n $2 ]]; then mount --bind evidence "$3/evidence"; fi
    getent passwd root sshd >users
    echo 'testuser:*:51515:51515::/files:/bin/sh' >>users
    mount --bind users /etc/passwd
    key=$PWD/evidence/test-lab/id_ed25519
    for file in server "$key"; do ssh-keygen -q -t ed25519 -C lab -N '' -f "$file"; done
    echo "[127.0.0.1]:22222 $(cat server.pub)" >known
    cat >config <<EOF
ListenAddress 127.0.0.1
Port 22222
HostKey $PWD/server
PidFile $PWD/pid
AuthorizedKeysFile $key.pub
AllowUsers testuser
AuthenticationMethods publickey
DisableForwarding yes
ChrootDirectory $PWD/jail
ForceCommand internal-sftp
Subsystem sftp internal-sftp
EOF
    /usr/sbin/sshd -D -e -f "$PWD/config" &
    server=$!
    trap 'kill "$server" 2>/dev/null || :; wait "$server" || :' EXIT
    transfer() {
        sftp -q -F /dev/null -oIdentitiesOnly=yes -oStrictHostKeyChecking=yes \
            -oUserKnownHostsFile=/run/sshd/known -oGlobalKnownHostsFile=/dev/null \
            -i "$key" -P 22222 -b - testuser@127.0.0.1
    }
    ready() {
        transfer <<<pwd | grep -F 'Remote working directory: /files'
    }
    reset() {
        rm -rf jail/files client/work
        mkdir jail/files client/work
        chown 51515:51515 jail/files
    }
    regression() {
        reset
        (
            cd client/work
            mkdir inner
            head -c 65539 /dev/urandom >inner/data.bin
            printf 'hello\r\n' >'inner/space name.txt'
            zip -qr inner.zip inner
            transfer <<<'put inner.zip
ls inner.zip
get inner.zip received.zip'
            cmp inner.zip received.zip
            unzip -q received.zip -d out
            cmp inner/data.bin out/inner/data.bin
            cmp 'inner/space name.txt' 'out/inner/space name.txt'
            echo 'ZIP roundtrip OK'
        )
        if [[ -n $1 ]]; then
            for name in local_archive_conflicts_and_relative_paths_roundtrip real_sftp_replacement; do
                "$1" --include-ignored "$name" | tee client/result
                grep -q '^test result: ok. 1 passed;' client/result
            done
        fi
    }
    reset
    for i in {1..50}; do [[ -s pid ]] && break; sleep .1; done
    ready
    if [[ $1 == permissions ]]; then
        # The test creates /tmp/netcatty-chmod-* inside the SFTP jail.
        mkdir jail/tmp
        chown 51515:51515 jail/tmp
        mount -t tmpfs -o mode=1777 tmpfs /tmp
        export XDG_RUNTIME_DIR=$HOME/run XDG_CONFIG_HOME=$HOME/config XDG_CACHE_HOME=$HOME/cache XDG_DATA_HOME=$HOME/data
        mkdir -m700 "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
        local name=shell::sftp_chmod::tests::permission_dialog_reads_actual_mode_retries_denial_and_keeps_its_tab
        dbus-run-session -- xvfb-run -a bash -ec '
            printf synthetic | gnome-keyring-daemon --unlock --components=secrets >/dev/null
            exec "$1" --exact "$2" --test-threads=1
        ' _ "$2" "$name" | tee client/result
        grep -Fxq "test $name ... ok" client/result
        return
    fi
    if [[ $1 == test ]]; then regression "$2"; return; fi
    if [[ $1 == start ]]; then
        echo 'ready | test | reset | stop'
        while read -r action; do
            case $action in
                ready) ready ;;
                test) regression "$2" ;;
                reset) reset; ready ;;
                stop) break ;;
                *) echo 'ready | test | reset | stop' ;;
            esac
        done
    fi
}
exec env -i PATH="$PATH" unshare -mnpf --kill-child --mount-proc --propagation private \
    bash -c "$(declare -f lab); lab \"\$@\"" lab "$1" "$bin" "$root"
