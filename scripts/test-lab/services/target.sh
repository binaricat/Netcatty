#!/bin/sh
# Runs inside the SSH jump and target containers. Creates the synthetic accounts,
# installs the shared host key and the mounted lab keys, and starts sshd.
set -eu
LAB=${LAB_DIR:-/lab}
PORT=${LAB_PORT:-22}
: "${LAB_USERS:?}" "${LAB_PASSWORD:?}"
cp "$LAB/ssh_host_ed25519_key" /etc/ssh/ssh_host_ed25519_key
chmod 600 /etc/ssh/ssh_host_ed25519_key
mkdir -p /run/sshd
for u in $LAB_USERS; do
    if ! id "$u" >/dev/null 2>&1; then
        if command -v useradd >/dev/null; then
            useradd -m -s /bin/bash "$u"
        else
            adduser -D -s /bin/bash "$u"
        fi
    fi
    printf '%s:%s\n' "$u" "$LAB_PASSWORD" | chpasswd
    home=$(getent passwd "$u" | cut -d: -f6)
    mkdir -p "$home/.ssh"
    cp "$LAB/id_ed25519.pub" "$home/.ssh/authorized_keys"
    chown -R "$u" "$home/.ssh"
    chmod 700 "$home/.ssh"
    chmod 600 "$home/.ssh/authorized_keys"
done
first=$(echo $LAB_USERS | cut -d' ' -f1)
home=$(getent passwd "$first" | cut -d: -f6)
if command -v tmux >/dev/null; then
    tmux -S "$home/.tmux-lab" new-session -d -s demo "bash" 2>/dev/null || true
    chown "$first" "$home/.tmux-lab" 2>/dev/null || true
fi
if [ -n "${LAB_ECHO_PORT:-}" ] && ! (echo >/dev/tcp/127.0.0.1/"$LAB_ECHO_PORT") 2>/dev/null; then
    LAB_ECHO_PORT="$LAB_ECHO_PORT" LAB_TARGET="$(hostname)" setsid python3 "$LAB/echo.py" >/tmp/echo.log 2>&1 &
fi
if [ -f /etc/ssh/sshd_config ]; then
    sed -i "s/^#*Port .*/Port $PORT/" /etc/ssh/sshd_config
fi
exec /usr/sbin/sshd -D -e -p "$PORT"
