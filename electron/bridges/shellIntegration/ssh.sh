# Run by the SSH exec request, before any input is delivered to the PTY.
# Keep the user's login shell and normal startup files.
case "${SHELL##*/}" in
  zsh)
    # Zsh lacks --init-command. Restore ZDOTDIR before sourcing the user's
    # .zshenv so all remaining login files are found by zsh itself.
    dir=$(mktemp -d "${TMPDIR:-/tmp}/netcatty-zsh.XXXXXXXX") || exec "$SHELL" -il
    if cat > "$dir/.zshenv" <<'ZSH'
command rm -f -- "$ZDOTDIR/.zshenv"
command rmdir -- "$ZDOTDIR"
if [[ -n $NETCATTY_HAD_ZDOTDIR ]]; then
  export ZDOTDIR=$NETCATTY_OLD_ZDOTDIR
else
  unset ZDOTDIR
fi
unset NETCATTY_HAD_ZDOTDIR NETCATTY_OLD_ZDOTDIR
if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
  source "${ZDOTDIR-$HOME}/.zshenv"
fi

__netcatty_preexec() { builtin printf '\033]133;C\a' }
__netcatty_line_init() {
  add-zle-hook-widget -d line-init __netcatty_line_init
  if [[ $CONTEXT == start && -z $BUFFER ]]; then
    builtin printf '\033]133;B\a'
  fi
  return 0
}
__netcatty_precmd() {
  local rc=$?
  # Powerlevel10k owns transient prompts and asynchronous redraws.
  if (( $+functions[p10k] )); then
    typeset -g POWERLEVEL9K_TERM_SHELL_INTEGRATION=true
    precmd_functions=(${precmd_functions:#__netcatty_precmd})
    preexec_functions=(${preexec_functions:#__netcatty_preexec})
    return 0
  fi
  builtin printf '\033]133;D;%d\a' "$rc"
  if [[ ${precmd_functions[-1]} != __netcatty_precmd ]]; then
    # Hooks added by .zshrc may replace PROMPT. Move behind them for
    # subsequent prompts. Zsh already took a snapshot for this iteration,
    # so mark the first input boundary when ZLE finishes drawing it.
    precmd_functions=("${(@)precmd_functions:#__netcatty_precmd}" __netcatty_precmd)
    if [[ -o zle && $PROMPT != *']133;A'* ]] &&
       autoload -Uz add-zle-hook-widget &&
       add-zle-hook-widget line-init __netcatty_line_init 2>/dev/null; then
      builtin printf '\033]133;A\a'
      return 0
    fi
  fi
  if [[ $PROMPT != *']133;A'* ]]; then
    PROMPT=$'%{\033]133;A\a%}'"$PROMPT"$'%{\033]133;B\a%}'
  fi
  return 0
}
precmd_functions+=(__netcatty_precmd)
preexec_functions+=(__netcatty_preexec)
ZSH
    then
      export NETCATTY_HAD_ZDOTDIR="${ZDOTDIR+yes}" NETCATTY_OLD_ZDOTDIR="${ZDOTDIR-}"
      export ZDOTDIR="$dir"
    else
      rm -f "$dir/.zshenv"
      rmdir "$dir"
    fi
    ;;
  bash)
    # Leave an existing setup alone. A profile may also replace this hook
    # during login, in which case ordinary prompt detection remains active.
    if [ -z "${PROMPT_COMMAND-}" ]; then
      PROMPT_COMMAND=$(cat <<'BASH'
__netcatty_status=$?
export -n PROMPT_COMMAND
builtin printf '\033]133;D;%d\a' "$__netcatty_status"
unset __netcatty_status
if [[ $PS1 != *']133;A'* ]]; then
  PS1='\[\033]133;A\a\]'"$PS1"'\[\033]133;B\a\]'
fi
if [[ ${PS0-} != *']133;C'* ]]; then
  PS0='\033]133;C\a'"${PS0-}"
fi
BASH
)
      export PROMPT_COMMAND
    fi
    ;;
  fish)
    init=$(cat <<'FISH'
# Fish 4.3+ emits the input boundary itself with mark-prompt enabled.
if status test-feature mark-prompt 2>/dev/null; and string match -rq '^(4\.([3-9]|[1-9][0-9]+)|[5-9])\.' -- $version
    return
end
function __netcatty_preexec --on-event fish_preexec
    printf '\033]133;C\a'
end
function __netcatty_postexec --on-event fish_postexec --on-event fish_cancel
    printf '\033]133;D\a'
end
functions --copy fish_prompt __netcatty_prompt
function fish_prompt
    set -l previous $status
    printf '\033]133;A\a'
    __netcatty_restore_status $previous
    __netcatty_prompt
    printf '\033]133;B\a'
end
function __netcatty_restore_status
    return $argv[1]
end
FISH
)
    exec "$SHELL" -il -C "$init"
    ;;
esac
exec "${SHELL:-/bin/sh}" -il
