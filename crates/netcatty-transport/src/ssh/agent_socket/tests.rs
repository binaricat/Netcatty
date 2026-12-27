use super::*;
#[test]
fn expands_ssh_socket_host_tokens_without_treating_the_path_as_a_command() {
    assert_eq!(
        endpoint(Some("'/tmp/%n/%k/%r-%p-%%'"), "example", 2222, "user").unwrap(),
        PathBuf::from("/tmp/example/example/user-2222-%")
    );
    assert!(endpoint(Some("'NONE'"), "host", 22, "user").is_none());
    assert_eq!(
        endpoint(Some("/tmp/%C"), "host", 22, "user")
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .len(),
        40
    );
}

#[cfg(unix)]
#[tokio::test]
async fn quoted_env_socket_reaches_the_agent_for_all_identity_agent_spellings() {
    const CHILD: &str = "NETCATTY_AGENT_SOCKET_FIXTURE";
    let Some(path) = std::env::var_os(CHILD) else {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("SSH Agent.sock");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("quoted_env_socket_reaches_the_agent_for_all_identity_agent_spellings")
            .env(CHILD, &path)
            .env("HOME", dir.path())
            .env("KEY_ROOT", "$HOME")
            .env("KEY_SUFFIX", "key ")
            .env("FIXTURE_SOCKET", "  $HOME/SSH Agent.sock  ")
            .env("BLANK_SOCKET", "   ")
            .env_remove("SSH_AUTH_SOCKET")
            .env("SSH_AUTH_SOCK", format!("  \"{}\"  ", path.display()))
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    let path = PathBuf::from(path);
    assert_eq!(
        identity_path(std::path::Path::new("${KEY_ROOT}/%r-$KEY_SUFFIX"), "host", 22, "me"),
        Some(path.parent().unwrap().join("me-key "))
    );
    assert_eq!(
        endpoint(Some("$FIXTURE_SOCKET"), "host", 22, "me"),
        Some(PathBuf::from("$HOME/SSH Agent.sock"))
    );
    assert!(endpoint(Some("$BLANK_SOCKET"), "host", 22, "me").is_none());
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    for name in [
        Some("SSH_AUTH_SOCK"),
        Some("$SSH_AUTH_SOCK"),
        Some("${SSH_AUTH_SOCK}"),
        Some("${FIXTURE_SOCKET}"),
        #[cfg(target_os = "macos")]
        None,
    ] {
        let probe = resolve(name, "host", 22, "me", false);
        let reply = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 5];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, [0, 0, 0, 1, 11]);
            stream
                .write_all(&[0, 0, 0, 5, 12, 0, 0, 0, 1])
                .await
                .unwrap();
        };
        let (resolved, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            tokio::join!(probe, reply)
        })
        .await
        .unwrap();
        assert_eq!(resolved.as_ref(), Some(&path));
    }
    assert!(env_agent_socket(" 'None' ".into()).is_none());
    assert!(env_agent_socket(" \"\" ".into()).is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn unix_agent_rejects_truncated_lists_and_accepts_complete_fragments() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("agent");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        for complete in [false, true] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 5];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, [0, 0, 0, 1, 11]);
            stream
                .write_all(&[0, 0, 0, 7, 12, 0, 0, 0, 1])
                .await
                .unwrap();
            if complete {
                tokio::task::yield_now().await;
                stream.write_all(&[0, 0]).await.unwrap();
            }
        }
    });
    assert!(!is_available(socket.to_str(), "host", 22, "me", false).await);
    assert_eq!(
        resolve(socket.to_str(), "host", 22, "me", true).await,
        Some(socket)
    );
    server.await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn unix_agent_timeout_closes_the_probe_and_rejects_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("silent");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        stream.read_to_end(&mut request).await.unwrap();
        assert_eq!(request, [0, 0, 0, 1, 11]);
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        assert_eq!(
            resolve(socket.to_str(), "host", 22, "me", false).await,
            None
        );
        server.await.unwrap();
    })
    .await
    .unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn darwin_agent_never_retains_a_stale_inherited_socket_as_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let stale = dir.path().join("stale");
    let empty = dir.path().join("empty");
    let mut servers = Vec::new();
    for (path, reply) in [(&stale, &[0, 0, 0, 1, 99][..]), (&empty, &[0, 0, 0, 1, 5])] {
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        servers.push(tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 5];
            stream.read_exact(&mut request).await.unwrap();
            stream.write_all(reply).await.unwrap();
        }));
    }
    assert_eq!(
        discover_darwin(vec![stale, empty.clone()], None).await,
        Some(empty)
    );
    for server in servers {
        server.await.unwrap();
    }
}
#[tokio::test]
async fn agent_probe_waits_for_complete_identity_frames_and_rejects_stale_pipes() {
    for (response, expected) in [
        (&[0, 0, 0, 5, 12, 0, 0, 0, 3][..], Some(3)),
        (&[0, 0, 0, 1, 5], Some(0)),
        (&[0, 0, 0, 8, 12, 0, 0, 0, 1, 1, 2, 3], Some(1)),
        (&[0, 0, 0, 8, 12, 0, 0, 0, 1, 1], None),
        (&[0, 0, 0, 2, 99, 0], None),
        (&[0, 0, 0, 1, 12], None),
        (&[1, 0, 0, 1, 5], None),
        (&[], None),
    ] {
        let (mut client, mut server) = tokio::io::duplex(2);
        let responder = async move {
            let mut request = [0; 5];
            server.read_exact(&mut request).await.unwrap();
            assert_eq!(request, [0, 0, 0, 1, 11]);
            let _ = server.write_all(response).await;
        };
        let (answer, ()) = tokio::join!(identity_count(&mut client, 16 * 1024 * 1024), responder);
        assert_eq!(answer.ok(), expected);
    }
    let (mut client, _stalled) = tokio::io::duplex(16);
    assert!(tokio::time::timeout(
        std::time::Duration::from_millis(25),
        identity_count(&mut client, 16 * 1024 * 1024)
    )
    .await
    .is_err());
}

#[cfg(unix)]
#[test]
fn local_account_token_is_independent_of_the_launch_environment() {
    const CHILD: &str = "NETCATTY_LOCAL_ACCOUNT_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        for overridden in [false, true] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.arg("local_account_token_is_independent_of_the_launch_environment")
                .env(CHILD, "1")
                .env_remove("USER");
            if overridden {
                child.env("USER", "fixture-bogus-env");
            }
            assert!(child.status().unwrap().success());
        }
        return;
    }
    // Minimal containers may not have a passwd entry for the effective UID.
    let Some(account) = crate::local_account::passwd_name(rustix::process::geteuid().as_raw()) else {
        return;
    };
    let config = "/fixture/%u/%h-%r-%p/%%u";
    let key = identity_path(config.as_ref(), "dev.example", 2299, "remote").unwrap();
    assert!(key == PathBuf::from(format!("/fixture/{account}/dev.example-remote-2299/%u")));
    let socket = endpoint(Some("/fixture/agent-%u.sock"), "dev.example", 2299, "remote").unwrap();
    assert!(socket == PathBuf::from(format!("/fixture/agent-{account}.sock")));
    let user = std::env::var("USER").unwrap_or_default();
    let env = identity_path("/fixture/$USER/key".as_ref(), "dev.example", 2299, "remote").unwrap();
    assert!(env == PathBuf::from(format!("/fixture/{user}/key")));
}
