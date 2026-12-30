#!/usr/bin/env bash
# Isolated loopback SSH target for the test lab: a private sshd, dedicated throwaway
# accounts with homes and keys under /tmp, and a fixed ~/.bash_history fixture so the
# SSH history panel has a known number of rows.
#
#   scripts/test-lab/ssh-target.sh start|stop|status|hold <user>|release <user> [fixture-file]|restore <user>|tmux <user>
#
# Environment:
#   NETCATTY_TESTLAB_SSH_ROOT   root for config, keys and homes   (default /tmp/netcatty-testlab-ssh)
#   NETCATTY_TESTLAB_SSH_PORT   loopback port                     (default 23069)
#   NETCATTY_TESTLAB_SSH_USERS  space separated accounts          (default "netcattylab1 netcattylab2 netcattylab3")
#   NETCATTY_TESTLAB_SSH_LOAD   1 = also run a synthetic CPU/disk load (default 0)
#   NETCATTY_TESTLAB_SSH_EMPTY_USERS  accounts with an empty history (default "netcattylab2");
#                               every other account gets the five line fixture
#   NETCATTY_TESTLAB_SSH_FIFO_USERS   accounts whose ~/.bash_history starts as a FIFO (default
#                               none). Prefer `ssh-target.sh hold <user>` on a connected session
#                               instead: both apps read history with `tail -n` over an exec
#                               channel, and a FIFO with no writer holds that read open, which
#                               also stalls the connection when it is already there at connect
#                               time. `release <user>` writes the fixture into the FIFO.
#
#   NETCATTY_TESTLAB_SSH_TMUX_USERS   accounts that get a detached tmux session at `start`
#                               (default none, so existing runs are unchanged). The session has
#                               two windows, `shell` and `logs`; `tmux <user>` (re)creates it on
#                               a running target. `stop` kills the recorded server pid and
#                               removes /tmp/tmux-<uid>.
#   NETCATTY_TESTLAB_SSH_TMUX_SESSION  session name                    (default netcatty-lab)
#
# The first account gets a five line history, every other account an empty history, so the
# same target serves the rows state and the empty state. Nothing outside $ROOT and the
# listed accounts is touched; `stop` removes both.
set -uo pipefail

ROOT=${NETCATTY_TESTLAB_SSH_ROOT:-/tmp/netcatty-testlab-ssh}
PORT=${NETCATTY_TESTLAB_SSH_PORT:-23069}
USERS=${NETCATTY_TESTLAB_SSH_USERS:-"netcattylab1 netcattylab2 netcattylab3"}
EMPTY_USERS=${NETCATTY_TESTLAB_SSH_EMPTY_USERS:-"netcattylab2"}
FIFO_USERS=${NETCATTY_TESTLAB_SSH_FIFO_USERS:-""}
LOAD=${NETCATTY_TESTLAB_SSH_LOAD:-0}
TMUX_USERS=${NETCATTY_TESTLAB_SSH_TMUX_USERS:-""}
TMUX_SESSION=${NETCATTY_TESTLAB_SSH_TMUX_SESSION:-netcatty-lab}
MARK=$ROOT/done.txt

create_tmux_fixture() {
  u=$1
  if ! id -u "$u" >/dev/null 2>&1; then echo "no such account: $u" >&2; return 1; fi
  if ! command -v tmux >/dev/null 2>&1; then
    echo "tmux is not installed on this host; skipping the tmux fixture for $u" >&2
    return 1
  fi
  out=$(ssh -i "$ROOT/client_key" -p "$PORT" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
        -o BatchMode=yes -o LogLevel=ERROR "$u@127.0.0.1" \
        "tmux kill-session -t '$TMUX_SESSION' 2>/dev/null; tmux new-session -d -s '$TMUX_SESSION' -n shell && tmux new-window -t '$TMUX_SESSION' -n logs && printf 'pid=%s\n' \"\$(tmux display-message -p '#{pid}')\" && tmux list-windows -t '$TMUX_SESSION' -F 'window=#{window_index}:#{window_name}'" 2>&1)
  pid=$(printf '%s\n' "$out" | sed -n 's/^pid=\([0-9]\{1,\}\)$/\1/p' | head -1)
  if [ -z "$pid" ]; then
    echo "tmux fixture failed for $u: $out" >&2
    return 1
  fi
  printf '%s\n' "$pid" > "$ROOT/tmux-$u.pid"
  echo "tmux fixture for $u: session $TMUX_SESSION, server pid $pid"
  printf '%s\n' "$out" | grep '^window=' || true
  return 0
}

stop_target() {
  if [ -f "$ROOT/sshd.pid" ]; then
    p=$(cat "$ROOT/sshd.pid" 2>/dev/null || true)
    [ -n "${p:-}" ] && kill "$p" 2>/dev/null || true
  fi
  if [ -f "$ROOT/load.pid" ]; then
    while read -r p; do [ -n "${p:-}" ] && kill "$p" 2>/dev/null || true; done < "$ROOT/load.pid"
  fi
  for f in "$ROOT"/tmux-*.pid; do
    [ -f "$f" ] || continue
    u=$(basename "$f" .pid); u=${u#tmux-}
    p=$(cat "$f" 2>/dev/null || true)
    if [ -n "${p:-}" ] && [ "$(ps -o user= -p "$p" 2>/dev/null | tr -d ' ')" = "$u" ] \
       && ps -o args= -p "$p" 2>/dev/null | grep -q tmux; then
      kill "$p" 2>/dev/null || true
    fi
  done
  sleep 1
  for u in $USERS; do
    if id -u "$u" >/dev/null 2>&1; then
      uid=$(id -u "$u")
      runuser -u "$u" -- tmux kill-server >/dev/null 2>&1 || true
      if [ "$uid" -gt 0 ]; then rm -rf "/tmp/tmux-$uid" 2>/dev/null || true; fi
      userdel -r "$u" >/dev/null 2>&1 || true
    fi
  done
  rm -rf "$ROOT"
  echo "stopped; removed $ROOT and accounts: $USERS"
}

case "${1:-}" in
  restore)
    u=${2:?user}
    hist="$ROOT/homes/$u/.bash_history"
    [ -p "$hist" ] || { echo "history for $u is not a FIFO; nothing to restore"; exit 0; }
    rm -f "$hist"
    if [ -f "$hist.held" ]; then
      mv "$hist.held" "$hist"
      chown "$u:$u" "$hist"
      chmod 600 "$hist"
      echo "restored $u from $hist.held"
    else
      : > "$hist"
      chown "$u:$u" "$hist"
      chmod 600 "$hist"
      echo "restored $u with an empty history"
    fi
    exit 0
    ;;
  hold)
    u=${2:?user}
    hist="$ROOT/homes/$u/.bash_history"
    [ -e "$hist" ] || { echo "no history file for $u at $hist" >&2; exit 1; }
    if [ -p "$hist" ]; then echo "already a FIFO: $hist"; exit 0; fi
    mv "$hist" "$hist.held"
    mkfifo "$hist"
    chown "$u:$u" "$hist"
    chmod 600 "$hist"
    echo "held $u (previous history at $hist.held)"
    exit 0
    ;;
  release)
    u=${2:?user}
    fifo="$ROOT/homes/$u/.bash_history"
    [ -p "$fifo" ] || { echo "no FIFO history for $u at $fifo" >&2; exit 1; }
    if [ -n "${3:-}" ]; then
      timeout 180 sh -c 'cat "$1" > "$2"' sh "$3" "$fifo"
    else
      timeout 180 sh -c 'printf "%s\n" whoami "echo netcatty-lab-one" uptime "df -h /" "ls -la /var/log" > "$1"' sh "$fifo"
    fi
    echo "released $u"
    exit 0
    ;;
  stop)
    stop_target
    exit 0
    ;;
  status)
    ss -ltnp 2>/dev/null | grep ":$PORT" || echo "not listening on $PORT"
    exit 0
    ;;
  tmux)
    u=${2:?user}
    [ -f "$ROOT/client_key" ] || { echo "no target at $ROOT; run start first" >&2; exit 1; }
    create_tmux_fixture "$u"
    exit $?
    ;;
  start) ;;
  *)
    echo "usage: $0 start|stop|status|hold <user>|release <user> [fixture-file]|restore <user>|tmux <user>" >&2
    exit 2
    ;;
esac

mkdir -p "$ROOT"
stop_target >/dev/null 2>&1 || true
mkdir -p "$ROOT/etc" "$ROOT/homes"
chmod 755 "$ROOT"

for u in $USERS; do
  useradd -m -d "$ROOT/homes/$u" -s /bin/bash "$u" || { echo "useradd failed for $u"; exit 1; }
  # useradd leaves the account password-locked ("!"), which sshd refuses even for key auth.
  usermod -p '*' "$u" || { echo "usermod failed for $u"; exit 1; }
  mkdir -p "$ROOT/homes/$u/.ssh"
done
ssh-keygen -t ed25519 -f "$ROOT/client_key" -N '' -q
ssh-keygen -t ed25519 -f "$ROOT/etc/host_key" -N '' -q
for u in $USERS; do
  cp "$ROOT/client_key.pub" "$ROOT/homes/$u/.ssh/authorized_keys"
  chown -R "$u:$u" "$ROOT/homes/$u"
  chmod 700 "$ROOT/homes/$u/.ssh"
  chmod 600 "$ROOT/homes/$u/.ssh/authorized_keys"
done

in_list() { case " $1 " in *" $2 "*) return 0 ;; *) return 1 ;; esac; }

for u in $USERS; do
  if in_list "$FIFO_USERS" "$u"; then
    rm -f "$ROOT/homes/$u/.bash_history"
    mkfifo "$ROOT/homes/$u/.bash_history"
  elif in_list "$EMPTY_USERS" "$u"; then
    : > "$ROOT/homes/$u/.bash_history"
  else
    printf 'whoami\necho netcatty-lab-one\nuptime\ndf -h /\nls -la /var/log\n' > "$ROOT/homes/$u/.bash_history"
  fi
  chown "$u:$u" "$ROOT/homes/$u/.bash_history"
  chmod 600 "$ROOT/homes/$u/.bash_history"
done

cat > "$ROOT/etc/sshd_config" <<EOF
Port $PORT
ListenAddress 127.0.0.1
HostKey $ROOT/etc/host_key
PidFile $ROOT/sshd.pid
PermitRootLogin no
PasswordAuthentication no
PubkeyAuthentication yes
AuthorizedKeysFile $ROOT/homes/%u/.ssh/authorized_keys
StrictModes no
UsePAM no
PrintMotd no
Subsystem sftp internal-sftp
LogLevel VERBOSE
EOF

/usr/sbin/sshd -f "$ROOT/etc/sshd_config" -E "$ROOT/sshd.log"
sleep 1

if [ "$LOAD" = 1 ]; then
  : > "$ROOT/load.pid"
  for i in 1 2; do
    ( while :; do :; done ) &
    echo $! >> "$ROOT/load.pid"
  done
  first_user=$(echo $USERS | awk '{print $1}')
  ( while :; do dd if=/dev/zero of="$ROOT/homes/$first_user/load.bin" bs=1M count=32 conv=fsync >/dev/null 2>&1; sleep 1; done ) &
  echo $! >> "$ROOT/load.pid"
fi

echo "--- listen check"
ss -ltnp 2>/dev/null | grep ":$PORT" || echo "NOT LISTENING"
echo "--- ssh check"
first_user=$(echo $USERS | awk '{print $1}')
ssh -i "$ROOT/client_key" -p "$PORT" -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o BatchMode=yes "$first_user@127.0.0.1" 'echo SSH_OK; wc -l < ~/.bash_history' 2>&1 | tail -3

for u in $TMUX_USERS; do
  create_tmux_fixture "$u" || echo "tmux fixture skipped for $u" >&2
done

echo "root=$ROOT port=$PORT users=$USERS empty_users=$EMPTY_USERS fifo_users=$FIFO_USERS tmux_users=$TMUX_USERS tmux_session=$TMUX_SESSION client_key=$ROOT/client_key pid=$(cat "$ROOT/sshd.pid" 2>/dev/null) $(date -u +%FT%TZ)" > "$MARK"
cat "$MARK"
