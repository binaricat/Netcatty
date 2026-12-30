#!/bin/sh
# Runs inside the SSH jump container: a second sshd on LAB_SFTP_PORT whose only
# account is chrooted and restricted to SFTP, mirroring scripts/test-lab/ssh/lab.sh.
set -eu
LAB=${LAB_DIR:-/lab}
PORT=${LAB_SFTP_PORT:-2223}
u=sftponly
if ! id "$u" >/dev/null 2>&1; then
    if command -v useradd >/dev/null; then useradd -M -d /files -s /usr/sbin/nologin "$u"
    else adduser -D -H -h /files -s /sbin/nologin "$u"; fi
fi
printf '%s:%s\n' "$u" "$(cat "$LAB/password")" | chpasswd
mkdir -p /files/inbox /var/run/sshd
printf 'upload ok\n' > /files/inbox/seed.txt
chown -R "$u" /files
cat > /etc/ssh/sshd_sftp_only <<EOF
Port $PORT
ListenAddress 0.0.0.0
HostKey /etc/ssh/ssh_host_ed25519_key
PasswordAuthentication yes
PubkeyAuthentication no
KbdInteractiveAuthentication no
AllowUsers $u
ChrootDirectory /files
ForceCommand internal-sftp
AllowTcpForwarding no
Subsystem sftp internal-sftp
PidFile /run/sshd-sftp.pid
LogLevel INFO
EOF
exec /usr/sbin/sshd -D -e -f /etc/ssh/sshd_sftp_only
