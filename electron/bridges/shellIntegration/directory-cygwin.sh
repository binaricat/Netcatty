set +m
export LC_ALL=C.UTF-8
proc=/proc/$1
operation=$2
builtin printf -v target '%b' "$3"
IFS= builtin read -r -d '' cwd < <(/usr/bin/readlink -z -- "$proc/cwd") || exit 3
started=$(/usr/bin/stat -c %Y -- "$proc") || exit 3
builtin printf '%s\0%s\0' "$started" "$cwd"
case "$operation" in
  list)
    [[ "$target" == "$cwd" ]] || exit 3
    [[ -d "$target" ]] || exit 4
    [[ -r "$target" && -x "$target" ]] || exit 5
    shopt -s dotglob nullglob
    count=0
    for entry in "${target%/}"/*; do
      [[ -d "$entry" ]] || continue
      (( ++count <= 4096 )) || exit 4
      builtin printf '%s\0' "${entry##*/}"
    done
    ;;
  realpath)
    [[ -d "$target" ]] || exit 4
    /usr/bin/realpath -ez -- "$target" || exit 4
    ;;
esac
IFS= builtin read -r -d '' current < <(/usr/bin/readlink -z -- "$proc/cwd") || exit 3
[[ "$current" == "$cwd" && $(/usr/bin/stat -c %Y -- "$proc") == "$started" ]] || exit 3
