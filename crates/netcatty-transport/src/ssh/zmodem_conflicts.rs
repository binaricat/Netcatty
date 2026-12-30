//! Remote ZMODEM receive conflict probing, pre-overwrite cleanup, and permission
//! restoration helpers (`electron/bridges/sshBridge/sessionOps.cjs`).

use std::collections::HashMap;

use crate::types::TransportError;

pub const ZMODEM_COMMIT_TOKEN: &str = "NETCATTY_ZMODEM_COMMIT";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZmodemConflictProbe {
    pub dir: String,
    pub existing: Vec<String>,
    pub modes: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZmodemModeRestore {
    pub path: String,
    pub mode: String,
}

pub fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn is_valid_octal_mode(mode: &str) -> bool {
    matches!(mode.len(), 3 | 4) && mode.bytes().all(|b| matches!(b, b'0'..=b'7'))
}

pub fn can_run_zmodem_conflict_ops(banner: &str, single_channel_ssh: bool) -> bool {
    !single_channel_ssh && super::directory_probe_supported(banner)
}

fn validate_single_line_arg(arg: &str, label: &str) -> Result<(), TransportError> {
    if arg.is_empty() || arg.contains(['\0', '\r', '\n']) {
        return Err(TransportError::Protocol(format!(
            "{label} must be a non-empty single-line string"
        )));
    }
    Ok(())
}

const PROBE_CONFLICTS_SCRIPT: &str = r#"SELF=$$
find_login_shell() {
  _shell=$(ps -e -o pid= -o ppid= -o tty= -o comm= 2>/dev/null | awk -v pp="$1" -v self="$SELF" '
    function isshell(c) { sub(/^.*\//, "", c); sub(/^-/, "", c); return c ~ /^(ba|z|fi|k|da|a|c|tc)?sh$/ }
    $1 != self && $2 == pp && isshell($4) {
      if ($3 !~ /^\?+$/) { print $1; found=1; exit }
      if (any == "") any=$1
    }
    END { if (!found && any != "") print any }
  ')
  [ -n "$_shell" ] && { echo "$_shell"; return; }
  _conn=$(tr '\0' '\n' < /proc/$SELF/environ 2>/dev/null | sed -n 's/^SSH_CONNECTION=//p' | head -n1)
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
      sh|bash|zsh|fish|ksh|dash|ash|csh|tcsh) ;;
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
find_fg_leaf() {
  ps -e -o pid= -o ppid= -o stat= -o comm= 2>/dev/null | awk -v start="$1" '
    { pp[$1]=$2; st[$1]=$3; ord[NR]=$1 }
    function depth(p,  d){ d=0; while(p!="" && d<64){ if(p==start) return d; p=pp[p]; d++ } return -1 }
    END { best=-1; bp=""; for(i=1;i<=NR;i++){ p=ord[i];
      if(index(st[p],"+")==0) continue; d=depth(p); if(d<0) continue;
      if(d>best){best=d; bp=p} } print bp }'
}
login=${NETCATTY_LOGIN_PID:-$(find_login_shell "$PPID")}
[ -n "$login" ] || exit 0
leaf=$(find_fg_leaf "$login")
[ -n "$leaf" ] || leaf="$login"
dir=$(readlink "/proc/$leaf/cwd" 2>/dev/null)
if [ -z "$dir" ] && command -v lsof >/dev/null 2>&1; then
  dir=$(LC_ALL=C lsof -a -p "$leaf" -d cwd -Fnt 2>/dev/null | awk '
    /^f/ { is_dir=0 }
    /^t/ { is_dir=($0 == "tDIR" || $0 == "tVDIR") }
    /^n/ && is_dir { print substr($0, 2); exit }
  ')
fi
[ -n "$dir" ] || exit 0
printf 'DIR\t%s\n' "$dir"
cd "$dir" 2>/dev/null || exit 0
for n in "$@"; do
  [ -e "$n" ] || continue
  m=$(stat -c %a -- "$n" 2>/dev/null || stat -f %Lp -- "$n" 2>/dev/null)
  printf 'EXIST\t%s\t%s\n' "$n" "$m"
done"#;

pub fn build_probe_conflicts_command(
    login_pid: Option<u32>,
    names: &[String],
) -> Result<String, TransportError> {
    if names.is_empty() {
        return Err(TransportError::Protocol(
            "probe_zmodem_receive_conflicts requires at least one file name".into(),
        ));
    }
    let mut quoted_names = Vec::with_capacity(names.len());
    for name in names {
        validate_single_line_arg(name, "file name")?;
        quoted_names.push(shell_single_quote(name));
    }
    let prefix = login_pid
        .map(|pid| format!("NETCATTY_LOGIN_PID={pid} "))
        .unwrap_or_default();
    Ok(format!(
        "{prefix}exec sh -c {} sh {}",
        shell_single_quote(PROBE_CONFLICTS_SCRIPT),
        quoted_names.join(" ")
    ))
}

pub fn parse_conflict_probe_output(stdout: &str) -> Option<ZmodemConflictProbe> {
    let mut dir: Option<String> = None;
    let mut existing = Vec::new();
    let mut modes = HashMap::new();

    for line in stdout.lines() {
        if let Some(val) = line.strip_prefix("DIR\t") {
            if !val.is_empty() && val.starts_with('/') && !val.chars().any(char::is_control) {
                dir = Some(val.to_owned());
            }
        } else if let Some(rest) = line.strip_prefix("EXIST\t") {
            let (val, mode) = match rest.rsplit_once('\t') {
                Some((val, mode)) => (val, Some(mode)),
                None => (rest, None),
            };
            if !val.is_empty() {
                existing.push(val.to_owned());
                if let Some(mode) = mode.filter(|m| is_valid_octal_mode(m)) {
                    modes.insert(val.to_owned(), mode.to_owned());
                }
            }
        }
    }

    dir.map(|dir| ZmodemConflictProbe {
        dir,
        existing,
        modes,
    })
}

pub fn build_remove_files_command(paths: &[String]) -> Result<(String, Vec<u8>), TransportError> {
    if paths.is_empty() {
        return Err(TransportError::Protocol(
            "remove_remote_files requires at least one path".into(),
        ));
    }
    let mut argv = Vec::with_capacity(paths.len());
    for path in paths {
        validate_single_line_arg(path, "remote path")?;
        argv.push(shell_single_quote(path));
    }
    let inner = format!(
        "IFS= read -r token || exit 125; \
         [ \"$token\" = {} ] || exit 125; \
         rm -f -- \"$@\"",
        shell_single_quote(ZMODEM_COMMIT_TOKEN)
    );
    let command = format!(
        "exec sh -c {} sh {}",
        shell_single_quote(&inner),
        argv.join(" ")
    );
    let stdin = format!("{ZMODEM_COMMIT_TOKEN}\n").into_bytes();
    Ok((command, stdin))
}

pub fn build_restore_modes_command(
    entries: &[ZmodemModeRestore],
) -> Result<Option<(String, Vec<u8>)>, TransportError> {
    let mut args = Vec::with_capacity(entries.len() * 2);
    for entry in entries {
        if entry.path.is_empty() || !is_valid_octal_mode(&entry.mode) {
            continue;
        }
        validate_single_line_arg(&entry.path, "remote path")?;
        args.push(shell_single_quote(&entry.mode));
        args.push(shell_single_quote(&entry.path));
    }
    if args.is_empty() {
        return Ok(None);
    }
    let inner = format!(
        "IFS= read -r token || exit 125; \
         [ \"$token\" = {} ] || exit 125; \
         while [ \"$#\" -ge 2 ]; do chmod \"$1\" \"$2\" 2>/dev/null; shift 2; done",
        shell_single_quote(ZMODEM_COMMIT_TOKEN)
    );
    let command = format!(
        "exec sh -c {} sh {}",
        shell_single_quote(&inner),
        args.join(" ")
    );
    let stdin = format!("{ZMODEM_COMMIT_TOKEN}\n").into_bytes();
    Ok(Some((command, stdin)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_single_quote_escapes_embedded_quotes_and_metacharacters() {
        assert_eq!(shell_single_quote("simple.txt"), "'simple.txt'");
        assert_eq!(shell_single_quote("a'b"), "'a'\\''b'");
        assert_eq!(shell_single_quote("$(rm -rf /)"), "'$(rm -rf /)'");
        assert_eq!(shell_single_quote("a b; `id`"), "'a b; `id`'");
    }

    #[test]
    fn parse_conflict_probe_output_validates_dir_and_octal_modes() {
        let parsed = parse_conflict_probe_output(
            "DIR\t/home/alice/work space\n\
             EXIST\ta.sh\t755\n\
             EXIST\tb.txt\t0644\n\
             EXIST\tsuid.bin\t4755\n\
             EXIST\tbad_mode.txt\t888\n\
             EXIST\tshort_mode.txt\t77\n\
             EXIST\tno_mode.txt\t\n\
             EXIST\twith\ttab.txt\t600\n",
        )
        .expect("probe should parse when DIR is present");

        assert_eq!(parsed.dir, "/home/alice/work space");
        assert_eq!(
            parsed.existing,
            vec![
                "a.sh",
                "b.txt",
                "suid.bin",
                "bad_mode.txt",
                "short_mode.txt",
                "no_mode.txt",
                "with\ttab.txt",
            ]
        );
        assert_eq!(parsed.modes.get("a.sh").map(String::as_str), Some("755"));
        assert_eq!(parsed.modes.get("b.txt").map(String::as_str), Some("0644"));
        assert_eq!(
            parsed.modes.get("suid.bin").map(String::as_str),
            Some("4755")
        );
        assert_eq!(
            parsed.modes.get("with\ttab.txt").map(String::as_str),
            Some("600")
        );
        assert!(!parsed.modes.contains_key("bad_mode.txt"));
        assert!(!parsed.modes.contains_key("short_mode.txt"));
        assert!(!parsed.modes.contains_key("no_mode.txt"));

        assert!(parse_conflict_probe_output("EXIST\ta.sh\t755\n").is_none());
        assert!(parse_conflict_probe_output("DIR\trelative/path\n").is_none());
        assert!(parse_conflict_probe_output("").is_none());
    }

    #[test]
    fn mode_validation_and_command_builders_reject_invalid_inputs() {
        for valid in ["000", "644", "755", "0755", "4755", "2750", "1777"] {
            assert!(is_valid_octal_mode(valid), "{valid} should be valid");
        }
        for invalid in ["", "77", "00755", "888", "758", "rwxr-xr-x", "644;id"] {
            assert!(!is_valid_octal_mode(invalid), "{invalid} should be invalid");
        }

        assert!(build_probe_conflicts_command(None, &[]).is_err());
        assert!(build_probe_conflicts_command(None, &["bad\nname".into()]).is_err());
        assert!(build_remove_files_command(&["/tmp/bad\0path".into()]).is_err());

        let entries = vec![
            ZmodemModeRestore {
                path: "/tmp/skip_invalid".into(),
                mode: "999".into(),
            },
            ZmodemModeRestore {
                path: "/tmp/skip_injection".into(),
                mode: "644;id".into(),
            },
        ];
        assert_eq!(build_restore_modes_command(&entries).unwrap(), None);
    }

    #[test]
    fn single_channel_guard_blocks_extra_channels() {
        assert!(can_run_zmodem_conflict_ops("SSH-2.0-OpenSSH_9.9", false));
        assert!(!can_run_zmodem_conflict_ops("SSH-2.0-OpenSSH_9.9", true));
        assert!(!can_run_zmodem_conflict_ops("SSH-2.0-bhostssh", false));
        assert!(!can_run_zmodem_conflict_ops("SSH-2.0-russh_0.45", false));
        assert!(!can_run_zmodem_conflict_ops("SSH-2.0-term-sshd", false));
        assert!(!can_run_zmodem_conflict_ops("", false));
        assert!(!can_run_zmodem_conflict_ops("SSH-2.0-Cisco-1.25", false));
    }

    #[cfg(unix)]
    #[test]
    fn remove_and_restore_commands_require_commit_token_and_handle_special_filenames() {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let dir = tempfile::tempdir().unwrap();
        let weird_a = dir.path().join("file 'quoted' $HOME.txt");
        let weird_b = dir.path().join("-leading-dash.sh");
        std::fs::write(&weird_a, b"a").unwrap();
        std::fs::write(&weird_b, b"b").unwrap();
        std::fs::set_permissions(&weird_b, std::fs::Permissions::from_mode(0o600)).unwrap();

        // 1. Restore modes: wrong/empty commit token must leave mode unchanged and exit 125.
        let restore_entries = vec![ZmodemModeRestore {
            path: weird_b.to_string_lossy().into_owned(),
            mode: "755".into(),
        }];
        let (restore_cmd, restore_stdin) = build_restore_modes_command(&restore_entries)
            .unwrap()
            .unwrap();
        let denied = Command::new("/bin/sh")
            .args(["-c", &restore_cmd])
            .stdin(Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(denied.status.code(), Some(125));
        assert_eq!(
            std::fs::metadata(&weird_b).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let mut child = Command::new("/bin/sh")
            .args(["-c", &restore_cmd])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.as_mut().unwrap().write_all(&restore_stdin).unwrap();
        let ok = child.wait_with_output().unwrap();
        assert!(ok.status.success());
        assert_eq!(
            std::fs::metadata(&weird_b).unwrap().permissions().mode() & 0o777,
            0o755
        );

        // 2. Remove files: wrong token must exit 125 and leave files intact; commit token deletes.
        let remove_paths = vec![
            weird_a.to_string_lossy().into_owned(),
            weird_b.to_string_lossy().into_owned(),
        ];
        let (rm_cmd, rm_stdin) = build_remove_files_command(&remove_paths).unwrap();
        let mut wrong = Command::new("/bin/sh")
            .args(["-c", &rm_cmd])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        wrong
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"WRONG_TOKEN\n")
            .unwrap();
        let wrong_out = wrong.wait_with_output().unwrap();
        assert_eq!(wrong_out.status.code(), Some(125));
        assert!(weird_a.exists() && weird_b.exists());

        let mut committed = Command::new("/bin/sh")
            .args(["-c", &rm_cmd])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        committed
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&rm_stdin)
            .unwrap();
        let committed_out = committed.wait_with_output().unwrap();
        assert!(committed_out.status.success());
        assert!(!weird_a.exists() && !weird_b.exists());
    }
}
