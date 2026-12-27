//! ET runs a separate native OpenSSH process. Its login selector is per
//! host, while ET's own forwarding flags only describe the destination.
use crate::ssh::agent_socket;
use crate::types::{SshAuthMethod, SshConnectConfig, TransportError};

fn check_native(path: &str, windows: bool) -> Result<(), TransportError> {
    if path.contains(['\n', '\r', '\0']) {
        return Err(TransportError::Protocol("Invalid SSH agent socket".into()));
    }
    if windows && !netcatty_domain::protocol::is_windows_named_pipe_path(path) {
        return Err(TransportError::Unsupported(
            "Eternal Terminal requires a Windows named-pipe SSH agent. Pageant and Cygwin agents require the built-in SSH client.".into(),
        ));
    }
    Ok(())
}

pub(super) async fn prepare(
    ssh: &SshConnectConfig,
    destination: bool,
    args: &mut Vec<String>,
) -> Result<Option<String>, TransportError> {
    let login = ssh.use_ssh_agent && ssh.auth_method != SshAuthMethod::Password;
    let forward = destination && ssh.agent_forwarding;
    if !login && !forward {
        return Ok(None);
    }
    let configured = ssh.identity_agent.as_deref();
    // IdentityAgent none disables login but may coexist with explicitly
    // requested forwarding of the default agent.
    let login = login && !netcatty_domain::ssh_auth::is_agent_none(configured);
    if !login && !forward {
        return Ok(None);
    }
    let Some(path) =
        agent_socket::resolve(configured, &ssh.hostname, ssh.port, &ssh.username, forward).await
    else {
        return Ok(None);
    };
    let socket = path
        .to_str()
        .ok_or_else(|| TransportError::Protocol("Invalid SSH agent socket path".into()))?;
    check_native(socket, cfg!(windows))?;
    if forward {
        args.extend(["-f".into(), "--ssh-socket".into(), socket.to_owned()]);
    }
    Ok(login.then(|| socket.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_windows_only_accepts_local_pipes() {
        assert!(check_native(r"\\.\pipe\openssh-ssh-agent", true).is_ok());
        for agent in [
            r"\\remote\pipe\agent",
            "pageant",
            "/tmp/cygwin.sock",
            "unsafe\ntext",
        ] {
            assert!(check_native(agent, true).is_err());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn et_keeps_agents_scoped_to_each_host_and_only_forwards_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("fixture user.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let mock = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 5];
                stream.read_exact(&mut request).await.unwrap();
                assert_eq!(request, [0, 0, 0, 1, 11]);
                stream.write_all(&[0, 0, 0, 1, 5]).await.unwrap();
            }
        });
        let mut ssh = SshConnectConfig {
            username: "user".into(),
            use_ssh_agent: true,
            auth_method: SshAuthMethod::Auto,
            identity_agent: Some(dir.path().join("fixture %r.sock").display().to_string()),
            ..Default::default()
        };
        let mut args = Vec::new();
        assert_eq!(
            prepare(&ssh, true, &mut args).await.unwrap().as_deref(),
            socket.to_str()
        );
        ssh.agent_forwarding = true;
        assert_eq!(
            prepare(&ssh, false, &mut args).await.unwrap().as_deref(),
            socket.to_str()
        );
        assert!(args.is_empty());
        ssh.auth_method = SshAuthMethod::Password;
        assert_eq!(prepare(&ssh, true, &mut args).await.unwrap(), None);
        assert_eq!(args, ["-f", "--ssh-socket", socket.to_str().unwrap()]);
        mock.await.unwrap();
        args.clear();
        ssh.identity_agent = Some(dir.path().join("missing").display().to_string());
        assert_eq!(prepare(&ssh, true, &mut args).await.unwrap(), None);
        assert!(args.is_empty());
    }
}
