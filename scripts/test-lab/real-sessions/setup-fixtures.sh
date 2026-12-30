#!/bin/sh
# Local real-session fixtures for session_log_real.py (SSH, Telnet, serial, Mosh, ET).
# Runs as root on a Linux host. Secrets and keys live under $Q_ROOT, never in the repository.
#   Q_ROOT=~/.capy/work/qis21 sudo -E sh scripts/test-lab/real-sessions/setup-fixtures.sh
set -eu
ROOT="${Q_ROOT:-$HOME/.capy/work/qis21}"
ET_REV=7cade127104985d67906f041677f1ace3fd5e419
ET_DEB_SHA256=b64b72c986f2148060cac8ebcc9661ae000b6221afd5af2faba3639a9df6cdad
mkdir -p "$ROOT/keys" "$ROOT/sshd" "$ROOT/logs" "$ROOT/serial" "$ROOT/home/.ssh" "$ROOT/et"
chmod 700 "$ROOT" "$ROOT/keys"

id nctlab >/dev/null 2>&1 || useradd -m -s /bin/bash nctlab
if [ ! -f "$ROOT/keys/nctlab.password" ]; then
  head -c 18 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 20 > "$ROOT/keys/nctlab.password"
  chmod 600 "$ROOT/keys/nctlab.password"
fi
echo "nctlab:$(cat "$ROOT/keys/nctlab.password")" | chpasswd
[ -f "$ROOT/keys/id_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -C qis21-test -f "$ROOT/keys/id_ed25519"
install -d -m 700 -o nctlab -g nctlab /home/nctlab/.ssh
install -m 600 -o nctlab -g nctlab "$ROOT/keys/id_ed25519.pub" /home/nctlab/.ssh/authorized_keys
[ -f "$ROOT/sshd/ssh_host_ed25519_key" ] || ssh-keygen -q -t ed25519 -N '' -f "$ROOT/sshd/ssh_host_ed25519_key"
cat > "$ROOT/sshd/sshd_config" <<EOF
Port 2222
ListenAddress 127.0.0.1
HostKey $ROOT/sshd/ssh_host_ed25519_key
PidFile $ROOT/sshd/sshd.pid
AuthorizedKeysFile .ssh/authorized_keys
PasswordAuthentication yes
KbdInteractiveAuthentication yes
PubkeyAuthentication yes
UsePAM yes
Subsystem sftp /usr/lib/openssh/sftp-server
AllowTcpForwarding yes
LogLevel VERBOSE
EOF
mkdir -p /run/sshd
/usr/sbin/sshd -t -f "$ROOT/sshd/sshd_config"
ss -ltn | grep -q ':2222 ' || /usr/sbin/sshd -f "$ROOT/sshd/sshd_config" -E "$ROOT/logs/sshd.log"

# telnetd (inetutils) behind socat, so each TCP connection gets a fresh login.
if ! ss -ltn | grep -q ':2323 '; then
  command -v telnetd >/dev/null 2>&1 || apt-get install -y -q inetutils-telnetd socat
  setsid socat TCP-LISTEN:2323,bind=127.0.0.1,reuseaddr,fork EXEC:"/usr/sbin/telnetd -n -h",nofork \
    >> "$ROOT/logs/telnetd-socat.log" 2>&1 < /dev/null &
fi

# Serial: socat creates a pty pair; ttyA is the app's device, ttyB has a respawning getty.
if [ ! -L "$ROOT/serial/ttyA" ]; then
  setsid socat -d -d pty,raw,echo=0,link="$ROOT/serial/ttyA" pty,raw,echo=0,link="$ROOT/serial/ttyB" \
    > "$ROOT/logs/socat-serial.log" 2>&1 < /dev/null &
  sleep 1
fi
B=$(readlink -f "$ROOT/serial/ttyB")
case "$B" in
  /dev/pts/*)
    pkill -f "agetty --noclear -L 115200 ${B#/dev/}" 2>/dev/null || true
    setsid sh -c "while true; do agetty --noclear -L 115200 ${B#/dev/} vt100; sleep 0.5; done" \
      > "$ROOT/logs/agetty-respawn.log" 2>&1 < /dev/null &
    ;;
esac

# EternalTerminal 6.2.11 from the pinned Debian package (same checksum as scripts/test-lab/Dockerfile.et-debian).
if [ ! -x /usr/local/bin/etserver ]; then
  cd "$ROOT/et"
  curl -fsSLO "https://raw.githubusercontent.com/MisterTea/debian-et/$ET_REV/debian-source/pool/main/e/et/et_6.2.11-bookworm2_amd64.deb"
  echo "$ET_DEB_SHA256  et_6.2.11-bookworm2_amd64.deb" | sha256sum -c -
  dpkg-deb -x et_6.2.11-bookworm2_amd64.deb root
  for b in et etserver etterminal; do install -m 755 "root/usr/bin/$b" "/usr/local/bin/$b"; done
fi
if ! ss -ltn | grep -q ':2022 '; then
  setsid /usr/local/bin/etserver --port 2022 --bindip 127.0.0.1 --logdir "$ROOT/logs/et" \
    --pidfile "$ROOT/et/etserver.pid" --daemon > "$ROOT/logs/etserver-start.log" 2>&1 < /dev/null &
fi

# Client-side ssh settings for the app's ET and Mosh bootstrap (HOME is overridden to $ROOT/home by the harness).
cat > "$ROOT/home/.ssh/config" <<EOF
Host 127.0.0.1
  Port 2222
  IdentityFile $ROOT/keys/id_ed25519
  StrictHostKeyChecking no
  UserKnownHostsFile /dev/null
EOF
chmod 600 "$ROOT/home/.ssh/config"
echo FIXTURES_READY
