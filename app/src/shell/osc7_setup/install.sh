set -eu
marker="# >>> Netcatty OSC 7 cwd tracking >>>"
SELF=$$
expected_cwd="${NETCATTY_OSC7_EXPECTED_CWD:-}"
forced_shell="${NETCATTY_OSC7_FORCE_SHELL:-}"

find_login_shell() {
  _shell=$(ps -e -o pid=,ppid=,tty=,comm= 2>/dev/null | awk -v pp="$1" -v self="$SELF" '
    $1 != self && $2 == pp && $4 ~ /^-?(ba|z|fi|k|da|a)?sh$/ {
      if ($3 != "?") { print $1; found=1; exit }
      if (any == "") any=$1
    }
    END { if (!found && any != "") print any }
  ')
  [ -n "$_shell" ] && { echo "$_shell"; return; }
  [ -r "/proc/$SELF/environ" ] || return
  _conn=$(tr '\0' '\n' < "/proc/$SELF/environ" 2>/dev/null | sed -n 's/^SSH_CONNECTION=//p' | head -n1)
  [ -z "$_conn" ] && return
  _any=""
  for _d in /proc/[0-9]*; do
    _pid=$(basename "$_d")
    [ "$_pid" = "$SELF" ] && continue
    [ -r "$_d/environ" ] || continue
    _conn2=$(tr '\0' '\n' < "$_d/environ" 2>/dev/null | sed -n 's/^SSH_CONNECTION=//p' | head -n1)
    [ "$_conn2" = "$_conn" ] || continue
    _comm=$(cat "$_d/comm" 2>/dev/null)
    case "$_comm" in
      sh|bash|zsh|fish|ksh|dash|ash) ;;
      *) continue ;;
    esac
    _tty=$(ps -p "$_pid" -o tty= 2>/dev/null | tr -d '[:space:]')
    if [ "$_tty" != "?" ] && [ -n "$_tty" ]; then
      echo "$_pid"
      return
    fi
    [ -z "$_any" ] && _any="$_pid"
  done
  [ -n "$_any" ] && echo "$_any"
}

find_active_shell() {
  ps -e -o pid=,ppid=,stat=,comm= 2>/dev/null | awk -v start="$1" '
    { pp[$1]=$2; st[$1]=$3; cm[$1]=$4; ord[NR]=$1 }
    function isshell(c) { return c ~ /^-?(ba|z|fi|k|da|a)?sh$/ }
    function depth(p,   d) { d=0; while (p != "" && d < 64) { if (p == start) return d; p=pp[p]; d++ } return -1 }
    END {
      best=-1; bp="";
      for (i=1; i<=NR; i++) {
        p=ord[i];
        if (!isshell(cm[p])) continue;
        if (index(st[p], "+") == 0) continue;
        d=depth(p); if (d < 0) continue;
        if (d > best) { best=d; bp=p }
      }
      print (bp != "" ? bp : start)
    }
  '
}

read_proc_env_value() {
  [ -r "$1" ] || return 1
  tr '\0' '\n' < "$1" 2>/dev/null | sed -n "s/^$2=//p" | head -n1
}

active_shell_pid=""
login_shell_pid=""
if [ -z "$forced_shell" ] && [ -d /proc ]; then
  login_shell_pid=$(find_login_shell "$PPID" || true)
  if [ -n "$login_shell_pid" ]; then
    active_shell_pid=$(find_active_shell "$login_shell_pid" || true)
    [ -n "$active_shell_pid" ] || active_shell_pid="$login_shell_pid"
  fi
fi

# After su / sudo su the foreground shell belongs to another user. This exec
# channel runs as the login user, so it can neither verify nor configure that
# shell (ptrace-scoped /proc access). Report the target shell so the caller
# can retype the setup inside the terminal, where it runs as that user (#1942).
if [ -n "$active_shell_pid" ]; then
  active_uid=$(sed -n "s/^Uid:[[:space:]]*\([0-9]*\).*/\1/p" "/proc/$active_shell_pid/status" 2>/dev/null | head -n1 || true)
  self_uid=$(id -u 2>/dev/null || true)
  if [ -n "$active_uid" ] && [ -n "$self_uid" ] && [ "$active_uid" != "$self_uid" ]; then
    other_shell=$(cat "/proc/$active_shell_pid/comm" 2>/dev/null | sed "s/^-//" | tr -d "[:space:]" || true)
    printf '%s%s\n' '__NETCATTY_OSC7_SETUP_OTHER_USER_SHELL__=' "${other_shell:-unknown}"
    printf "Netcatty OSC 7 setup: the active terminal shell belongs to another user\n" >&2
    exit 5
  fi
fi

if [ -d /proc ] && [ -n "$expected_cwd" ]; then
  if [ -z "$active_shell_pid" ]; then
    printf "Netcatty OSC 7 setup: could not identify the active terminal shell\n" >&2
    exit 4
  fi
  active_cwd=$(readlink "/proc/$active_shell_pid/cwd" 2>/dev/null || true)
  if [ "$active_cwd" != "$expected_cwd" ]; then
    printf "Netcatty OSC 7 setup: active terminal shell did not match the current tab\n" >&2
    exit 4
  fi
fi

active_comm=""
active_home=""
active_shell_env=""
active_zdotdir=""
active_xdg_config_home=""
if [ -n "$active_shell_pid" ]; then
  active_comm=$(cat "/proc/$active_shell_pid/comm" 2>/dev/null | sed "s/^-//" | tr -d "[:space:]")
  active_env_file="/proc/$active_shell_pid/environ"
  if [ -r "$active_env_file" ]; then
    active_home=$(read_proc_env_value "$active_env_file" HOME || true)
    active_shell_env=$(read_proc_env_value "$active_env_file" SHELL || true)
    active_zdotdir=$(read_proc_env_value "$active_env_file" ZDOTDIR || true)
    active_xdg_config_home=$(read_proc_env_value "$active_env_file" XDG_CONFIG_HOME || true)
  elif [ "$active_shell_pid" != "$login_shell_pid" ]; then
    printf "Netcatty OSC 7 setup: cannot silently configure an active shell owned by another user\n" >&2
    exit 3
  fi
fi

parent_shell=$(ps -p "$PPID" -o comm= 2>/dev/null | sed "s/^-//" | tr -d "[:space:]")
login_shell=$(basename "${active_shell_env:-${SHELL:-sh}}" | sed "s/^-//")
shell_name="$login_shell"
case "$parent_shell" in
  bash|zsh|fish) shell_name="$parent_shell" ;;
esac
case "$active_comm" in
  bash|zsh|fish) shell_name="$active_comm" ;;
esac
case "$forced_shell" in
  bash|zsh|fish) shell_name="$forced_shell" ;;
esac

home_dir="${active_home:-$HOME}"
zdotdir="${active_zdotdir:-${NETCATTY_ZDOTDIR:-${ZDOTDIR:-$home_dir}}}"
xdg_config_home="${active_xdg_config_home:-${NETCATTY_XDG_CONFIG_HOME:-${XDG_CONFIG_HOME:-$home_dir/.config}}}"

case "$shell_name" in
  bash) config="$home_dir/.bashrc" ;;
  zsh) config="$zdotdir/.zshrc" ;;
  fish) config="$xdg_config_home/fish/config.fish" ;;
  *)
    printf "Netcatty OSC 7 setup: unsupported shell %s\n" "$shell_name" >&2
    printf "Supported shells: bash, zsh, fish\n" >&2
    exit 2
    ;;
esac

__netcatty_osc7_url_path() {
  printf "%s" "$1" | LC_ALL=C awk 'BEGIN {
  for (i = 0; i < 256; i++) {
    c = sprintf("%c", i)
    ord[c] = i
  }
}
{
  if (NR > 1) encode("\n")
  for (i = 1; i <= length($0); i++) {
    encode(substr($0, i, 1))
  }
}
function encode(c, o) {
  o = ord[c]
  if ((o >= 48 && o <= 57) || (o >= 65 && o <= 90) || (o >= 97 && o <= 122) || c == "/" || c == "-" || c == "." || c == "_" || c == "~") {
    printf "%s", c
  } else {
    printf "%%%02X", o
  }
}'
}

mkdir -p "$(dirname "$config")"
touch "$config"
# Snippet v2: guarded prompt entry + unexport PROMPT_COMMAND so su without
# login does not inherit a bare osc7_cwd call into another user's shell.
snippet_version_marker="netcatty-osc7-version: 2"
end_marker="# <<< Netcatty OSC 7 cwd tracking <<<"
# Returns 0 when every start marker is closed by a matching end marker.
# Markers must be whole lines (optional indent) so an echo of the marker text
# does not count as a block boundary.
netcatty_osc7_markers_balanced() {
  awk -v start="$marker" -v end="$end_marker" '
    function trim(s) {
      sub(/^[ \t]+/, "", s)
      sub(/[ \t]+$/, "", s)
      return s
    }
    {
      t = trim($0)
      if (t == start) {
        if (skip) incomplete = 1
        else skip = 1
        next
      }
      if (t == end) {
        if (!skip) incomplete = 1
        else skip = 0
        next
      }
    }
    END {
      if (skip) incomplete = 1
      exit incomplete ? 1 : 0
    }
  ' "$1"
}

# Returns 0 when at least one contiguous start..end region contains the v2
# version marker line. Older malformed markers outside that region are ignored
# so recovery appends stay idempotent.
netcatty_osc7_has_complete_v2_block() {
  awk -v start="$marker" -v end="$end_marker" -v ver_line="# $snippet_version_marker" '
    function trim(s) {
      sub(/^[ \t]+/, "", s)
      sub(/[ \t]+$/, "", s)
      return s
    }
    {
      t = trim($0)
      if (t == start) {
        skip = 1
        has_ver = 0
        next
      }
      if (skip && t == ver_line) has_ver = 1
      if (t == end) {
        if (skip && has_ver) found = 1
        skip = 0
        has_ver = 0
        next
      }
    }
    END { exit found ? 0 : 1 }
  ' "$1"
}

# Resolve config to a real path so upgrades rewrite the final target of a
# symlink chain without replacing intermediate links.
netcatty_osc7_resolve_path() {
  _path="$1"
  if command -v realpath >/dev/null 2>&1; then
    _resolved=$(realpath "$_path" 2>/dev/null || true)
    if [ -n "$_resolved" ]; then
      printf '%s\n' "$_resolved"
      return 0
    fi
  fi
  _depth=0
  while [ -L "$_path" ] && [ "$_depth" -lt 32 ]; do
    _link=$(readlink "$_path" 2>/dev/null || true)
    [ -n "$_link" ] || break
    case "$_link" in
      /*) _path="$_link" ;;
      *) _path="$(dirname "$_path")/$_link" ;;
    esac
    _depth=$((_depth + 1))
  done
  printf '%s\n' "$_path"
}

# Best-effort portable mode bits for chmod after atomic replace.
netcatty_osc7_file_mode() {
  if stat -c '%a' "$1" >/dev/null 2>&1; then
    stat -c '%a' "$1"
  elif stat -f '%OLp' "$1" >/dev/null 2>&1; then
    stat -f '%OLp' "$1"
  fi
}

# Best-effort portable owner:group for chown after atomic replace.
netcatty_osc7_file_owner() {
  if stat -c '%u:%g' "$1" >/dev/null 2>&1; then
    stat -c '%u:%g' "$1"
  elif stat -f '%u:%g' "$1" >/dev/null 2>&1; then
    stat -f '%u:%g' "$1"
  fi
}

# Append the v2 snippet to the given file path ($1).
netcatty_osc7_append_v2() {
  __netcatty_osc7_dest="$1"
  case "$shell_name" in
    bash)
      cat >> "$__netcatty_osc7_dest" <<'NETCATTY_OSC7_BASH'

# >>> Netcatty OSC 7 cwd tracking >>>
# netcatty-osc7-version: 2
__netcatty_osc7_url_path() {
  printf "%s" "$1" | LC_ALL=C awk 'BEGIN {
  for (i = 0; i < 256; i++) {
    c = sprintf("%c", i)
    ord[c] = i
  }
}
{
  if (NR > 1) encode("\n")
  for (i = 1; i <= length($0); i++) {
    encode(substr($0, i, 1))
  }
}
function encode(c, o) {
  o = ord[c]
  if ((o >= 48 && o <= 57) || (o >= 65 && o <= 90) || (o >= 97 && o <= 122) || c == "/" || c == "-" || c == "." || c == "_" || c == "~") {
    printf "%s", c
  } else {
    printf "%%%02X", o
  }
}'
}
osc7_cwd() {
  printf '\033]7;file://%s%s\a' "${HOSTNAME:-localhost}" "$(__netcatty_osc7_url_path "$PWD")"
}
# Safe prompt hook: no-op when helpers are missing (PROMPT_COMMAND string may
# be inherited across su without this rc file).
__netcatty_osc7_prompt() {
  if declare -F osc7_cwd >/dev/null 2>&1; then
    osc7_cwd
  fi
}
# Install/dedupe the guarded prompt hook for both scalar and array PROMPT_COMMAND.
__netcatty_osc7_hook='declare -F __netcatty_osc7_prompt >/dev/null 2>&1 && __netcatty_osc7_prompt'
# Match declare -a / -ax / -ar etc. (array flag may appear with other flags).
if declare -p PROMPT_COMMAND 2>/dev/null | grep -Eq 'declare -[A-Za-z]*a'; then
  __netcatty_osc7_new=()
  __netcatty_osc7_has_hook=0
  for __netcatty_osc7_el in "${PROMPT_COMMAND[@]}"; do
    case "${__netcatty_osc7_el}" in
      osc7_cwd|__netcatty_osc7_prompt) continue ;;
      *'declare -F __netcatty_osc7_prompt'*)
        if [ "${__netcatty_osc7_has_hook}" -eq 0 ]; then
          __netcatty_osc7_new+=("${__netcatty_osc7_hook}")
          __netcatty_osc7_has_hook=1
        fi
        ;;
      *) __netcatty_osc7_new+=("${__netcatty_osc7_el}") ;;
    esac
  done
  if [ "${__netcatty_osc7_has_hook}" -eq 0 ]; then
    __netcatty_osc7_new+=("${__netcatty_osc7_hook}")
  fi
  PROMPT_COMMAND=("${__netcatty_osc7_new[@]}")
  unset __netcatty_osc7_new __netcatty_osc7_has_hook __netcatty_osc7_el 2>/dev/null || true
else
  if [ -n "${PROMPT_COMMAND+x}" ]; then
    __netcatty_osc7_pc=""
    __netcatty_osc7_sep=""
    while IFS= read -r __netcatty_osc7_line || [ -n "${__netcatty_osc7_line}" ]; do
      case "${__netcatty_osc7_line}" in
        osc7_cwd|__netcatty_osc7_prompt) continue ;;
        *'declare -F __netcatty_osc7_prompt'*) continue ;;
        *)
          __netcatty_osc7_pc="${__netcatty_osc7_pc}${__netcatty_osc7_sep}${__netcatty_osc7_line}"
          __netcatty_osc7_sep="
"
          ;;
      esac
    done <<EOF
${PROMPT_COMMAND-}
EOF
    if [ -n "${__netcatty_osc7_pc}" ]; then
      PROMPT_COMMAND="${__netcatty_osc7_pc}
${__netcatty_osc7_hook}"
    else
      PROMPT_COMMAND="${__netcatty_osc7_hook}"
    fi
    unset __netcatty_osc7_pc __netcatty_osc7_sep __netcatty_osc7_line 2>/dev/null || true
  else
    PROMPT_COMMAND="${__netcatty_osc7_hook}"
  fi
fi
unset __netcatty_osc7_hook 2>/dev/null || true
# Do not force-unexport PROMPT_COMMAND: the guarded hook is safe if inherited
# across non-login su (declare -F fails quietly), and users may intentionally
# export PROMPT_COMMAND for child shells.
# <<< Netcatty OSC 7 cwd tracking <<<
NETCATTY_OSC7_BASH
      ;;
    zsh)
      cat >> "$__netcatty_osc7_dest" <<'NETCATTY_OSC7_ZSH'

# >>> Netcatty OSC 7 cwd tracking >>>
# netcatty-osc7-version: 2
__netcatty_osc7_url_path() {
  printf "%s" "$1" | LC_ALL=C awk 'BEGIN {
  for (i = 0; i < 256; i++) {
    c = sprintf("%c", i)
    ord[c] = i
  }
}
{
  if (NR > 1) encode("\n")
  for (i = 1; i <= length($0); i++) {
    encode(substr($0, i, 1))
  }
}
function encode(c, o) {
  o = ord[c]
  if ((o >= 48 && o <= 57) || (o >= 65 && o <= 90) || (o >= 97 && o <= 122) || c == "/" || c == "-" || c == "." || c == "_" || c == "~") {
    printf "%s", c
  } else {
    printf "%%%02X", o
  }
}'
}
osc7_cwd() {
  printf '\033]7;file://%s%s\a' "${HOST:-${HOSTNAME:-localhost}}" "$(__netcatty_osc7_url_path "$PWD")"
}
__netcatty_osc7_prompt() {
  if typeset -f osc7_cwd >/dev/null 2>&1; then
    osc7_cwd
  fi
}
if (( ${+precmd_functions} )); then
  precmd_functions=(${precmd_functions:#osc7_cwd})
  case " ${precmd_functions[*]} " in
    *" __netcatty_osc7_prompt "*) ;;
    *) precmd_functions+=(__netcatty_osc7_prompt) ;;
  esac
else
  precmd_functions=(__netcatty_osc7_prompt)
fi
# <<< Netcatty OSC 7 cwd tracking <<<
NETCATTY_OSC7_ZSH
      ;;
    fish)
      cat >> "$__netcatty_osc7_dest" <<'NETCATTY_OSC7_FISH'

# >>> Netcatty OSC 7 cwd tracking >>>
# netcatty-osc7-version: 2
function __netcatty_osc7_url_path
    printf "%s" "$argv[1]" | LC_ALL=C awk 'BEGIN {
  for (i = 0; i < 256; i++) {
    c = sprintf("%c", i)
    ord[c] = i
  }
}
{
  if (NR > 1) encode("\n")
  for (i = 1; i <= length($0); i++) {
    encode(substr($0, i, 1))
  }
}
function encode(c, o) {
  o = ord[c]
  if ((o >= 48 && o <= 57) || (o >= 65 && o <= 90) || (o >= 97 && o <= 122) || c == "/" || c == "-" || c == "." || c == "_" || c == "~") {
    printf "%s", c
  } else {
    printf "%%%02X", o
  }
}'
end
function __netcatty_osc7_cwd --on-event fish_prompt
    printf '\033]7;file://%s%s\a' (hostname 2>/dev/null; or printf localhost) (__netcatty_osc7_url_path "$PWD")
end
# <<< Netcatty OSC 7 cwd tracking <<<
NETCATTY_OSC7_FISH
      ;;
  esac
}

need_write=1
# Whole-line marker presence only (not substring matches inside echo etc.).
if awk -v start="$marker" '
  function trim(s) { sub(/^[ \t]+/, "", s); sub(/[ \t]+$/, "", s); return s }
  trim($0) == start { found = 1; exit }
  END { exit found ? 0 : 1 }
' "$config"; then
  if netcatty_osc7_has_complete_v2_block "$config"; then
    # At least one complete v2 block exists (even if older junk markers remain).
    need_write=0
  elif netcatty_osc7_markers_balanced "$config"; then
    # Complete balanced block without v2 (legacy). Replace the marked region
    # in place (not strip-then-append-at-EOF) so surrounding control flow such
    # as if/then/fi wrappers stay valid. Build the full file in a temp, then
    # atomically replace so read-only modes cannot lose the block without the
    # replacement.
    __netcatty_osc7_target=$(netcatty_osc7_resolve_path "$config")
    __netcatty_osc7_dir=$(dirname "$__netcatty_osc7_target")
    __netcatty_osc7_mode=$(netcatty_osc7_file_mode "$__netcatty_osc7_target" || true)
    __netcatty_osc7_owner=$(netcatty_osc7_file_owner "$__netcatty_osc7_target" || true)
    # Prefer same-dir atomic replace. If the directory is not writable
    # (managed homes), fall back to append without aborting setup.
    __netcatty_osc7_tmp=$(mktemp "$__netcatty_osc7_dir/.netcatty-osc7.XXXXXX" 2>/dev/null || true)
    __netcatty_osc7_snip=$(mktemp "$__netcatty_osc7_dir/.netcatty-osc7-snip.XXXXXX" 2>/dev/null || true)
    if [ -z "${__netcatty_osc7_tmp:-}" ] || [ -z "${__netcatty_osc7_snip:-}" ]; then
      rm -f "$__netcatty_osc7_tmp" "$__netcatty_osc7_snip" 2>/dev/null || true
      need_write=1
    else
    : > "$__netcatty_osc7_snip"
    netcatty_osc7_append_v2 "$__netcatty_osc7_snip"
    if awk -v start="$marker" -v end="$end_marker" -v snip="$__netcatty_osc7_snip" '
      function trim(s) {
        sub(/^[ \t]+/, "", s)
        sub(/[ \t]+$/, "", s)
        return s
      }
      {
        t = trim($0)
        if (t == start) {
          while ((getline line < snip) > 0) print line
          close(snip)
          skip = 1
          next
        }
        if (t == end) {
          skip = 0
          next
        }
        if (!skip) print
      }
    ' "$config" > "$__netcatty_osc7_tmp"
    then
      rm -f "$__netcatty_osc7_snip"
      if [ -n "${__netcatty_osc7_mode:-}" ]; then
        chmod "$__netcatty_osc7_mode" "$__netcatty_osc7_tmp" 2>/dev/null || true
      fi
      if [ -n "${__netcatty_osc7_owner:-}" ]; then
        # If we cannot restore ownership, leave the original file untouched.
        if ! chown "$__netcatty_osc7_owner" "$__netcatty_osc7_tmp" 2>/dev/null; then
          rm -f "$__netcatty_osc7_tmp"
          need_write=1
        else
          mv -f "$__netcatty_osc7_tmp" "$__netcatty_osc7_target"
          need_write=0
        fi
      else
        mv -f "$__netcatty_osc7_tmp" "$__netcatty_osc7_target"
        need_write=0
      fi
    else
      rm -f "$__netcatty_osc7_tmp" "$__netcatty_osc7_snip"
      need_write=1
    fi
    fi
  else
    # Incomplete or unbalanced markers and no complete v2 yet.
    # Never rewrite/truncate: append a complete v2 block only.
    need_write=1
  fi
fi

if [ "$need_write" = 1 ]; then
  netcatty_osc7_append_v2 "$config"
fi

if [ -z "$forced_shell" ]; then
  printf '%s%s\n' '__NETCATTY_OSC7_SETUP_SHELL__=' "$shell_name"
  printf '%s%s\n' '__NETCATTY_OSC7_SETUP_CONFIG__=' "$config"
fi
host=$(hostname 2>/dev/null || printf localhost)
printf '\033]7;file://%s%s\a' "$host" "$(__netcatty_osc7_url_path "$PWD")"