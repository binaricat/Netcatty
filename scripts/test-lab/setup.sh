#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
LAB_DIR="$ROOT_DIR/evidence/test-lab"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
IMAGE_NAME="netcatty-gpui-test-host:local"
CONTAINER_NAME="netcatty-gpui-test-host"
SSH_PORT=22222
TELNET_PORT=22223

mkdir -p "$LAB_DIR"

# Generate ephemeral test keys if not already present
if [ ! -f "$LAB_DIR/id_ed25519" ]; then
  ssh-keygen -t ed25519 -N "" -C "netcatty-gpui-test-ed25519" -f "$LAB_DIR/id_ed25519" >/dev/null
  chmod 600 "$LAB_DIR/id_ed25519"
fi

if [ ! -f "$LAB_DIR/id_ed25519_pass" ]; then
  ssh-keygen -t ed25519 -N "key-passphrase-123" -C "netcatty-gpui-test-ed25519-pass" -f "$LAB_DIR/id_ed25519_pass" >/dev/null
  chmod 600 "$LAB_DIR/id_ed25519_pass"
fi

if [ ! -f "$LAB_DIR/id_rsa" ]; then
  ssh-keygen -t rsa -b 2048 -N "" -C "netcatty-gpui-test-rsa" -f "$LAB_DIR/id_rsa" >/dev/null
  chmod 600 "$LAB_DIR/id_rsa"
fi

cat "$LAB_DIR/id_ed25519.pub" "$LAB_DIR/id_ed25519_pass.pub" "$LAB_DIR/id_rsa.pub" > "$LAB_DIR/authorized_keys"
chmod 644 "$LAB_DIR/authorized_keys"

echo "[test-lab] Building Docker image $IMAGE_NAME..."
docker build -t "$IMAGE_NAME" "$SCRIPT_DIR"

if docker ps -a --format '{{.Names}}' | grep -qx "$CONTAINER_NAME"; then
  echo "[test-lab] Recreating existing container $CONTAINER_NAME..."
  docker rm -f "$CONTAINER_NAME" >/dev/null
fi

echo "[test-lab] Starting container $CONTAINER_NAME (SSH 127.0.0.1:$SSH_PORT, Telnet 127.0.0.1:$TELNET_PORT)..."
docker run -d \
  --name "$CONTAINER_NAME" \
  --hostname "netcatty-test-host" \
  -p "127.0.0.1:${SSH_PORT}:22" \
  -p "127.0.0.1:${TELNET_PORT}:2323" \
  -v "$LAB_DIR/authorized_keys:/etc/netcatty-test-keys/authorized_keys:ro" \
  --restart unless-stopped \
  "$IMAGE_NAME" >/dev/null

# Wait for sshd to accept connections
for _ in $(seq 1 30); do
  if nc -z 127.0.0.1 "$SSH_PORT" 2>/dev/null; then
    break
  fi
  sleep 0.2
done

echo "[test-lab] Verifying SSH key auth, SFTP, tmux, port forward, and Telnet..."
ssh -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes \
  -i "$LAB_DIR/id_ed25519" -p "$SSH_PORT" testuser@127.0.0.1 \
  'echo "SSH_OK $(hostname) $(whoami)" && ls -la ~/sftp-fixtures && tmux ls && curl -s http://127.0.0.1:8080/health'

echo "[test-lab] Verifying SFTP..."
printf "ls sftp-fixtures\n" | sftp -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes \
  -i "$LAB_DIR/id_ed25519" -P "$SSH_PORT" testuser@127.0.0.1

echo "[test-lab] Verifying Telnet stub..."
python3 - <<PY
import socket
s = socket.create_connection(("127.0.0.1", $TELNET_PORT), timeout=3)
banner = s.recv(1024).decode()
s.sendall(b"uname\r\n")
resp = s.recv(1024).decode()
s.sendall(b"quit\r\n")
s.close()
assert "netcatty-gpui-test-host" in resp, f"unexpected telnet resp: {resp}"
print("TELNET_OK:", resp.strip())
PY

echo "[test-lab] All checks passed!"
