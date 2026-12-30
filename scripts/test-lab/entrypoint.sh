#!/bin/bash
set -euo pipefail

# Install mounted authorized keys if present
if [ -f /etc/netcatty-test-keys/authorized_keys ]; then
  cp /etc/netcatty-test-keys/authorized_keys /home/testuser/.ssh/authorized_keys
  chown testuser:testuser /home/testuser/.ssh/authorized_keys
  chmod 600 /home/testuser/.ssh/authorized_keys
fi

# Start localhost-only HTTP echo server (for SSH port-forwarding tests)
python3 /usr/local/bin/http_echo.py &

# Start Telnet test stub on 2323
python3 /usr/local/bin/telnet_stub.py &

# Pre-seed a tmux session for testuser
su - testuser -c 'tmux has-session -t demo-session 2>/dev/null || tmux new-session -d -s demo-session "bash"'

# Run sshd in foreground
exec /usr/sbin/sshd -D -e
