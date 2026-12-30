//! POSIX script body for an authenticated SSH exec channel. No user data is
//! interpolated: command names and OSC editor identifiers are closed sets.
pub(crate) fn install_script(default_editor: &str) -> String {
    let optional = match default_editor {
        "vscode" => "code",
        "cursor" => "cursor",
        "windsurf" => "windsurf",
        _ => "",
    };
    INSTALLER.replace("@OPTIONAL@", optional)
}

// Render both templates in a private directory. The Electron template below
// is only a byte-for-byte reference for cmp, never installed or executed here.
// A marker alone would also match a locally edited helper.
const INSTALLER: &str = r###"set -eu
umask 077
PATH=/usr/bin:/bin
export PATH
unset CDPATH
case "${HOME:-}" in /*) ;; *) exit 1 ;; esac
[ "$HOME" != / ] || exit 1
cd -P "$HOME"
for dir in .netcatty bin; do
  [ ! -L "$dir" ] || exit 1
  [ -d "$dir" ] || mkdir "$dir" || { [ -d "$dir" ] && [ ! -L "$dir" ] || exit 1; }
  cd -P "./$dir"
done
command -v base64 >/dev/null || exit 1
stage=$(mktemp -d ./.install.XXXXXXXX)
cleanup() {
  rm -f "$stage/current" "$stage/electron" "$stage/reference" \
        "$stage/zed" "$stage/ncedit" "$stage/code" "$stage/cursor" "$stage/windsurf"
  rmdir "$stage"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
cat > "$stage/current" <<'NC_CURRENT'
#!/bin/sh
# Netcatty session-scoped external editor helper (OSC 7337)
if [ "${NETCATTY_EXTERNAL_EDITOR:-}" != 1 ]; then
  printf 'netcatty: %s helper is only active inside a Netcatty terminal session\n' '@COMMAND@' >&2
  exit 1
fi
unset CDPATH
target=${1:-.}
case "$target" in *[[:cntrl:]]*) exit 1 ;; /*) ;; *) target="./$target" ;; esac
kind=auto
if [ -d "$target" ]; then
  kind=dir
  dir="$target"
  leaf=
else
  if [ -e "$target" ]; then kind=file; fi
  dir=${target%/*}
  leaf=${target##*/}
  [ -n "$leaf" ] || exit 1
fi
# Keep a sentinel after pwd to detect unrepresentable trailing newlines.
physical=$(cd -P "${dir:-/}" 2>/dev/null && pwd -P && printf .) || {
  printf 'netcatty: cannot resolve path\n' >&2
  exit 1
}
path=${physical%??}
if [ -n "$leaf" ]; then path="${path%/}/$leaf"; fi
case "$path" in *[[:cntrl:]]*) exit 1 ;; esac
raw=$(printf '%s' "$path" | base64) || exit 1
encoded=$(printf '%s' "$raw" | tr -d '\r\n=' | tr '+/' '-_') || exit 1
case "$encoded" in ''|*[!A-Za-z0-9_-]*) exit 1 ;; esac
seq=$(printf '\033]7337;open-editor;v=1;editor=%s;kind=%s;path_b64=%s\007' '@EDITOR@' "$kind" "$encoded")
if [ -z "${TMUX:-}" ]; then
  printf '%s' "$seq"
  exit $?
fi
set --
if [ -n "${TMUX_PANE:-}" ]; then set -- -t "$TMUX_PANE"; fi
tty=$(tmux display-message "$@" -p '#{client_tty}' 2>/dev/null || :)
case "$tty" in
  /dev/pts/[0-9]*|/dev/tty*)
    if [ -c "$tty" ] && [ ! -L "$tty" ] && [ -w "$tty" ]; then
      printf '%s' "$seq" >> "$tty"
      exit $?
    fi ;;
esac
pt=$(tmux show -pv "$@" allow-passthrough 2>/dev/null || :)
restore() {
  case "$pt" in
    '') tmux set -pu "$@" allow-passthrough 2>/dev/null || : ;;
    *) tmux set -p "$@" allow-passthrough "$pt" 2>/dev/null || : ;;
  esac
}
case "$pt" in
  on|all) ;;
  *) if tmux set -p "$@" allow-passthrough on 2>/dev/null; then
       trap 'restore "$@"' EXIT
       trap 'exit 1' HUP INT TERM PIPE
     fi ;;
esac
printf '\033Ptmux;\033%s\033\\' "$seq"
NC_CURRENT
cat > "$stage/electron" <<'NC_ELECTRON'
#!/bin/sh
# Netcatty session-scoped external editor helper (OSC 7337)
if [ -z "${NETCATTY_EXTERNAL_EDITOR:-}" ]; then
  printf 'netcatty: %s helper is only active inside a Netcatty terminal session\n' '@COMMAND@' >&2
  exit 1
fi
_nc_editor='@EDITOR@'
_nc_target="${1:-.}"
_nc_kind="auto"
_nc_abs=""
if [ -d "$_nc_target" ]; then
  _nc_kind="dir"
  _nc_abs=$(cd "$_nc_target" 2>/dev/null && pwd -P) || _nc_abs=""
else
  [ -e "$_nc_target" ] && _nc_kind="file"
  _nc_dir=$(dirname -- "$_nc_target")
  _nc_base=$(basename -- "$_nc_target")
  _nc_abs_dir=$(cd "$_nc_dir" 2>/dev/null && pwd -P) || _nc_abs_dir=""
  if [ -n "$_nc_abs_dir" ]; then
    if [ "$_nc_abs_dir" = "/" ]; then
      _nc_abs="/$_nc_base"
    else
      _nc_abs="$_nc_abs_dir/$_nc_base"
    fi
  fi
fi
if [ -z "$_nc_abs" ]; then
  printf 'netcatty: cannot resolve path: %s\n' "$_nc_target" >&2
  exit 1
fi
_nc_b64=$(printf '%s' "$_nc_abs" | base64 | tr -d '\r\n' | tr '+/' '-_' | tr -d '=')
_nc_seq=$(printf '\033]7337;open-editor;v=1;editor=%s;kind=%s;path_b64=%s\007' "$_nc_editor" "$_nc_kind" "$_nc_b64")
if [ -n "${TMUX:-}" ]; then
  if [ -n "${TMUX_PANE:-}" ]; then
    _nc_tty=$(tmux display-message -t "$TMUX_PANE" -p '#{client_tty}' 2>/dev/null || true)
  else
    _nc_tty=$(tmux display-message -p '#{client_tty}' 2>/dev/null || true)
  fi
  if [ -n "$_nc_tty" ] && [ -w "$_nc_tty" ]; then
    printf '%s' "$_nc_seq" > "$_nc_tty"
  else
    if [ -n "${TMUX_PANE:-}" ]; then
      _nc_pt=$(tmux show -pv -t "$TMUX_PANE" allow-passthrough 2>/dev/null || true)
      if [ "$_nc_pt" != "on" ] && [ "$_nc_pt" != "all" ]; then
        tmux set -p -t "$TMUX_PANE" allow-passthrough on 2>/dev/null || true
      fi
      printf '\033Ptmux;\033%s\033\\' "$_nc_seq"
      if [ -z "$_nc_pt" ]; then
        tmux set -pu -t "$TMUX_PANE" allow-passthrough 2>/dev/null || true
      elif [ "$_nc_pt" != "on" ] && [ "$_nc_pt" != "all" ]; then
        tmux set -p -t "$TMUX_PANE" allow-passthrough "$_nc_pt" 2>/dev/null || true
      fi
    else
      _nc_pt=$(tmux show -pv allow-passthrough 2>/dev/null || true)
      if [ "$_nc_pt" != "on" ] && [ "$_nc_pt" != "all" ]; then
        tmux set -p allow-passthrough on 2>/dev/null || true
      fi
      printf '\033Ptmux;\033%s\033\\' "$_nc_seq"
      if [ -z "$_nc_pt" ]; then
        tmux set -pu allow-passthrough 2>/dev/null || true
      elif [ "$_nc_pt" != "on" ] && [ "$_nc_pt" != "all" ]; then
        tmux set -p allow-passthrough "$_nc_pt" 2>/dev/null || true
      fi
    fi
  fi
else
  printf '%s' "$_nc_seq"
fi
NC_ELECTRON
render() {
  sed -e "s/@COMMAND@/$name/g" -e "s/@EDITOR@/$editor/g" "$stage/$1" > "$stage/$2"
}
updated=0
# Verify the entire requested set before publishing any new name.
for name in zed @OPTIONAL@ ncedit; do
  case "$name" in code) editor=vscode ;; ncedit) editor=default ;; *) editor=$name ;; esac
  [ ! -L "$name" ] || exit 1
  render current "$name"
  if [ -e "$name" ]; then
    [ -f "$name" ] && [ -x "$name" ] || exit 1
    if ! cmp -s "$stage/$name" "$name"; then
      render electron reference
      cmp -s "$stage/reference" "$name" || exit 1
    fi
    rm "$stage/$name"
  fi
done
for name in zed @OPTIONAL@ ncedit; do
  [ -f "$stage/$name" ] || continue
  chmod 755 "$stage/$name"
  # Link into this directory with the staged basename. No -f, no writing
  # through an existing entry, and no partial wrapper visible in PATH.
  if ln "$stage/$name" . 2>/dev/null; then
    updated=1
  else
    [ ! -L "$name" ] && [ -f "$name" ] && [ -x "$name" ] && cmp -s "$stage/$name" "$name" || exit 1
  fi
done
case "${SHELL:-sh}" in fish|*/fish) shell=fish ;; *) shell=posix ;; esac
printf '__NETCATTY_EXT_EDITOR_SHELL__=%s\n' "$shell"
if [ "$updated" = 1 ]; then printf '__NETCATTY_EXT_EDITOR_UPDATED__=1\n'; fi
"###;

#[cfg(all(test, unix))]
mod tests {
    use super::install_script;
    use std::{
        fs,
        os::unix::fs::{symlink, MetadataExt},
        path::Path,
        process::{Command, Output},
    };

    fn run(home: &Path, cmd: &str) -> Command {
        let mut command = Command::new(cmd);
        command
            .current_dir(home)
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/bin:/usr/bin");
        command
    }

    fn install(home: &Path, id: &str) -> Output {
        run(home, "/bin/sh")
            .env("SHELL", "/usr/bin/fish")
            .args(["-c", &install_script(id)])
            .output()
            .unwrap()
    }

    #[test]
    fn setup_is_idempotent_preserves_startup_files_and_uses_closed_names() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let bin = home.join(".netcatty/bin");
        let rc = home.join(".bashrc");
        fs::write(&rc, ". \"$HOME/.netcatty/external-editor.sh\"\n").unwrap();
        assert_eq!(
            install(home, "vscode").stdout,
            b"__NETCATTY_EXT_EDITOR_SHELL__=fish\n__NETCATTY_EXT_EDITOR_UPDATED__=1\n"
        );
        let before = fs::metadata(bin.join("code")).unwrap();
        assert_eq!(
            install(home, "vscode").stdout,
            b"__NETCATTY_EXT_EDITOR_SHELL__=fish\n"
        );
        assert_eq!(before.ino(), fs::metadata(bin.join("code")).unwrap().ino());
        assert_eq!(
            install_script("';touch injected;#"),
            install_script("custom")
        );
        for id in ["cursor", "windsurf", "custom"] {
            assert!(install(home, id).status.success());
        }
        assert_eq!(fs::read_dir(&bin).unwrap().count(), 5);
        assert_eq!(
            fs::read_to_string(rc).unwrap(),
            ". \"$HOME/.netcatty/external-editor.sh\"\n"
        );
    }

    #[test]
    fn setup_aborts_before_partial_publish_on_local_edits_or_links() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let bin = home.join(".netcatty/bin");
        fs::create_dir_all(&bin).unwrap();
        let code = bin.join("code");
        let original =
            b"#!/bin/sh\n# Netcatty session-scoped external editor helper (OSC 7337)\nexit 42\n";
        fs::write(&code, original).unwrap();
        let mut mode = fs::metadata(&code).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
        fs::set_permissions(&code, mode).unwrap();
        assert!(!install(home, "vscode").status.success());
        assert_eq!(fs::read(&code).unwrap(), original);
        assert_eq!(fs::read_dir(&bin).unwrap().count(), 1);
        fs::remove_file(&code).unwrap();
        symlink(home.join("missing"), &code).unwrap();
        assert!(!install(home, "vscode").status.success());
        assert!(!home.join("missing").exists());
        fs::remove_file(&code).unwrap();
        fs::remove_dir(&bin).unwrap();
        symlink(home, &bin).unwrap();
        assert!(!install(home, "vscode").status.success());
        assert!(!home.join("zed").exists());
    }

    #[test]
    fn session_gate_path_kind_and_tmux_passthrough() {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        assert!(install(&home, "vscode").status.success());
        let inactive = run(&home, ".netcatty/bin/zed").output().unwrap();
        assert!(!inactive.status.success() && inactive.stdout.is_empty());
        let file = "-中文 ' $(touch injected)";
        fs::write(home.join(file), "ok").unwrap();
        let active = |binary| {
            let mut cmd = run(&home, binary);
            cmd.env("NETCATTY_EXTERNAL_EDITOR", "1");
            cmd
        };
        for (binary, editor, arg, kind) in [
            (".netcatty/bin/zed", "zed", ".", "dir"),
            (".netcatty/bin/code", "vscode", file, "file"),
            (".netcatty/bin/ncedit", "default", "new file", "auto"),
        ] {
            let path = if arg == "." {
                home.clone()
            } else {
                home.join(arg)
            };
            let encoded = URL_SAFE_NO_PAD.encode(path.as_os_str().as_encoded_bytes());
            let expected = format!(
                "\x1b]7337;open-editor;v=1;editor={editor};kind={kind};path_b64={encoded}\x07"
            );
            let request = active(binary).args([arg, "ignored"]).output().unwrap();
            assert_eq!(request.stdout, expected.as_bytes());
            let tmux = active(binary)
                .arg(arg)
                .env("TMUX", home.join("missing"))
                .output()
                .unwrap();
            assert_eq!(
                tmux.stdout,
                format!("\x1bPtmux;\x1b{expected}\x1b\\").as_bytes()
            );
        }
        assert!(!home.join("injected").exists());
        for target in ["missing/leaf", "bad\npath"] {
            let failed = active(".netcatty/bin/zed").arg(target).output().unwrap();
            assert!(!failed.status.success() && failed.stdout.is_empty());
        }
    }
}
