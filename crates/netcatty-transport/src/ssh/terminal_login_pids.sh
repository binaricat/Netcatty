# Return the terminal login shells on this authenticated SSH connection. A PTY is
# required: commands opened on auxiliary channels have no terminal.
if [ -r "/proc/$$/environ" ]; then
  for proc in /proc/[0-9]*; do
    [ -r "$proc/environ" ] || continue
    tty=$(readlink "$proc/fd/0" 2>/dev/null) || continue
    case "$tty" in /dev/pts/*|/dev/tty*) ;; *) continue ;; esac
    pgroup=$(awk '{sub(/^.*\) /,""); print $4}' "$proc/stat" 2>/dev/null)
    pid=${proc##*/}
    [ "$pgroup" = "$pid" ] || continue
    peer=$(tr '\000' '\n' < "$proc/environ" 2>/dev/null | sed -n 's/^SSH_CONNECTION=//p' | head -n 1)
    [ -n "$peer" ] && [ "$peer" = "$SSH_CONNECTION" ] && printf '%s\n' "$pid"
  done
else
  ps -e -o pid= -o ppid= -o tty= -o comm= | awk -v p="$PPID" '$2 == p && $3 !~ /^\?+$/ {print $1}'
fi
