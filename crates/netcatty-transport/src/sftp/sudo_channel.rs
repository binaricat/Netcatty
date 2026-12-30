use crate::{scp_protocol::shell_quote_posix, ssh::SshClientConnection, TransportError};
use russh::{client::Msg, Channel, ChannelMsg};
use std::time::Duration;
use zeroize::Zeroizing;

// Run discovery inside the existing sudo shell: its fixed search path includes
// the current NixOS system profile, not the login user's arbitrary PATH.
// All probe output stays away from the SFTP byte stream. Treat the configured
// Subsystem path as data, never evaluate it as shell syntax.
const DISCOVER_SERVER: &str = r#"
ready=$1
root=${2-}
PATH="$root/run/current-system/sw/bin:$root/usr/local/sbin:$root/usr/local/bin:$root/usr/sbin:$root/usr/bin:$root/sbin:$root/bin"
export PATH
start_server() {
    case "$1" in /*) ;; *) return ;; esac
    if test -f "$1" && test -x "$1"; then
        printf '%s' "$ready" >&2
        exec "$1"
    fi
}
for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/local/libexec/sftp-server /usr/local/lib/sftp-server /run/current-system/sw/libexec/sftp-server; do
    start_server "$root$p"
done
start_server "$(command -v sftp-server 2>/dev/null)"

# Parse the executable only (ignore the optional subsystem arguments and
# internal-sftp). This also accepts whitespace and quoted absolute paths.
configured_paths() {
    awk '{
        line=$0
        sub(/^[[:space:]]+/, "", line)
        if (tolower(line) !~ /^subsystem([[:space:]]*=[[:space:]]*|[[:space:]]+)sftp[[:space:]]+/) next
        sub(/^[^[:space:]=]+[[:space:]]*=?[[:space:]]*[^[:space:]]+[[:space:]]+/, "", line)
        q=substr(line,1,1)
        if (q==sprintf("%c",34) || q==sprintf("%c",39)) {
            rest=substr(line,2)
            end=index(rest,q)
            if (!end) next
            path=substr(rest,1,end-1)
        } else {
            split(line,fields,/[[:space:]]+/)
            path=fields[1]
        }
        if (substr(path,1,1)=="/") print path
    }'
}
try_paths() {
    # Avoid word splitting on spaces and pathname expansion. Do not pipe the
    # exec into a subshell: on success this shell is the SFTP server.
    old_ifs=$IFS
    IFS='
'
    set -f
    for p in $1; do start_server "$p"; done
    set +f
    IFS=$old_ifs
}
sshd=$(command -v sshd 2>/dev/null)
case "$sshd" in
    /*)
        # Effective sshd configuration handles Include directives.
        effective=$("$sshd" -T 2>/dev/null) && try_paths "$(printf '%s\n' "$effective" | configured_paths)"
        ;;
esac
# Fall back if sshd -T cannot run (e.g. no host key/runtime directory).
for config in "$root/etc/ssh/sshd_config" "$root/etc/ssh/sshd_config.d/"*.conf; do
    if test -f "$config" && test -r "$config"; then
        try_paths "$(configured_paths < "$config")"
    fi
done
case "$sshd" in
    /*)
        resolved=$(readlink -f "$sshd" 2>/dev/null) || resolved=$sshd
        parent=${resolved%/*}
        parent=${parent%/*}
        for suffix in libexec/sftp-server libexec/openssh/sftp-server lib/openssh/sftp-server lib/ssh/sftp-server; do
            start_server "$parent/$suffix"
        done
        ;;
esac
exit 127
"#;

fn sudo_command(prompt: &str, ready: &str) -> Result<String, TransportError> {
    // Both markers are emitted on stderr. stdout stays reserved for binary SFTP packets.
    Ok(format!(
        "sudo -S -p {} -- sh -c {} _ {}",
        shell_quote_posix(prompt)?,
        shell_quote_posix(DISCOVER_SERVER)?,
        shell_quote_posix(ready)?
    ))
}

pub(super) async fn open(
    connection: &SshClientConnection,
    mut password: Option<Zeroizing<String>>,
) -> Result<Channel<Msg>, TransportError> {
    let id = uuid::Uuid::new_v4().simple();
    let prompt = format!("NetcattyPassword-{id}:");
    let ready = format!("NetcattySftp-{id}:");
    let command = sudo_command(&prompt, &ready)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let timeout_error = || TransportError::Timeout("SFTP sudo did not start within 20 seconds".into());
    let mut ch = tokio::time::timeout_at(deadline, connection.open_session_channel())
        .await
        .map_err(|_| timeout_error())??;
    let handshake = tokio::time::timeout_at(deadline, async {
        ch.exec(true, command.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        let mut stderr = Vec::new();
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::ExtendedData { ext: 1, data } => {
                    stderr.extend_from_slice(&data);
                    if stderr.windows(ready.len()).any(|s| s == ready.as_bytes()) {
                        return Ok(());
                    }
                    if stderr.windows(prompt.len()).any(|s| s == prompt.as_bytes()) {
                        let mut secret = password.take().ok_or_else(|| {
                            TransportError::Auth(
                                "SFTP sudo authentication required or rejected".into(),
                            )
                        })?;
                        if secret.contains(['\0', '\r', '\n']) {
                            return Err(TransportError::Auth(
                                "SFTP sudo password cannot be submitted".into(),
                            ));
                        }
                        secret.push('\n');
                        ch.data(secret.as_bytes())
                            .await
                            .map_err(|e| TransportError::Io(e.to_string()))?;
                        stderr.clear();
                    } else if stderr.len() > 16384 {
                        return Err(TransportError::Io(
                            "SFTP sudo responded without starting the file server".into(),
                        ));
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    return Err(TransportError::Io(format!(
                        "SFTP sudo exited with status {exit_status}"
                    )))
                }
                ChannelMsg::Failure => {
                    return Err(TransportError::Io("SFTP sudo exec was rejected".into()))
                }
                ChannelMsg::Close | ChannelMsg::Eof => break,
                _ => {}
            }
        }
        Err(TransportError::Io(
            "SFTP sudo closed before the file server started".into(),
        ))
    })
    .await
    .unwrap_or_else(|_| Err(timeout_error()));
    match handshake {
        Ok(()) => Ok(ch),
        Err(error) => {
            // Dropping a bare russh Channel does not close it. In particular,
            // sudo can keep waiting for stdin and hold a timestamp lock, so a
            // subsequent correct password on the same SSH session never prompts.
            // Close only this failed channel; never disconnect another SFTP or
            // terminal sharing the authenticated connection.
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                let _ = ch.eof().await;
                let _ = ch.close().await;
            }).await;
            Err(error)
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
        path::{Path, PathBuf},
        process::{Command, Output},
    };

    struct HostFixture {
        root: tempfile::TempDir,
    }

    impl HostFixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let fixture = Self { root };
            fs::create_dir_all(fixture.path("usr/bin")).unwrap();
            for name in ["awk", "readlink"] {
                let tool = ["/usr/bin", "/bin"]
                    .into_iter()
                    .map(|dir| Path::new(dir).join(name))
                    .find(|path| path.is_file())
                    .unwrap();
                symlink(tool, fixture.path(&format!("usr/bin/{name}"))).unwrap();
            }
            fixture
        }

        fn path(&self, path: &str) -> PathBuf {
            self.root.path().join(path)
        }

        fn write(&self, path: &str, content: &str) -> PathBuf {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn executable(&self, path: &str, content: &str) -> PathBuf {
            let path = self.write(path, content);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        fn run(&self) -> Output {
            Command::new("/bin/sh")
                .args(["-c", DISCOVER_SERVER, "_", "ready:"])
                .arg(self.root.path())
                .output()
                .unwrap()
        }

        fn assert_server(&self, expected: &[u8]) {
            let output = self.run();
            assert!(output.status.success(), "{:?}", output);
            assert_eq!(output.stdout, expected);
            assert_eq!(output.stderr, b"ready:");
        }
    }

    #[test]
    fn fhs_priority_nixos_profile_and_fixed_path() {
        let host = HostFixture::new();
        host.executable("run/current-system/sw/bin/sftp-server", "#!/bin/sh\nprintf PATH");
        let nix = host.executable("run/current-system/sw/libexec/sftp-server", "#!/bin/sh\nprintf NIX");
        let fhs = host.executable("usr/libexec/sftp-server", "#!/bin/sh\nprintf FHS");
        host.assert_server(b"FHS");
        fs::remove_file(fhs).unwrap();
        host.assert_server(b"NIX");
        fs::remove_file(nix).unwrap();
        host.assert_server(b"PATH");
    }

    #[test]
    fn effective_and_fallback_configuration_treat_paths_as_data() {
        let host = HostFixture::new();
        let server = host.executable("nix/store/space and $(false)/libexec/sftp-server", "#!/bin/sh\nprintf CONFIG");
        let line = format!("Subsystem sftp \"{}\" -l INFO\n", server.display());
        let configuration = host.write(
            "etc/ssh/sshd_config.d/subsystem.conf",
            &format!("# Subsystem sftp /fake\nSubsystem sftp internal-sftp\n{line}"),
        );
        host.assert_server(b"CONFIG");
        fs::remove_file(configuration).unwrap();
        host.executable(
            "usr/sbin/sshd",
            &format!("#!/bin/sh\nprintf '%s' {}\n", shell_quote_posix(&line).unwrap()),
        );
        host.assert_server(b"CONFIG");
    }

    #[test]
    fn resolved_sshd_sibling_and_missing_server() {
        let host = HostFixture::new();
        let sshd = host.executable("nix/store/abc-openssh/bin/sshd", "#!/bin/sh\nexit 1");
        fs::create_dir_all(host.path("run/current-system/sw/bin")).unwrap();
        symlink(sshd, host.path("run/current-system/sw/bin/sshd")).unwrap();
        let server = host.executable("nix/store/abc-openssh/libexec/sftp-server", "#!/bin/sh\nprintf SIBLING");
        // readlink -f is available on Linux and current macOS.
        host.assert_server(b"SIBLING");
        fs::remove_file(server).unwrap();
        let output = host.run();
        assert_eq!(output.status.code(), Some(127));
        assert!(output.stdout.is_empty());
        assert!(output.stderr.is_empty());
    }
}
