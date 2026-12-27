use super::*;
use crate::ssh::{InMemoryHostKeyStore, SshClientConnection};
use crate::{HostKeyPolicy, SshAuthMethod};
use russh::server;
use std::sync::Arc;

#[tokio::test]
async fn ssh_diagnostics_negotiates_on_loopback_and_filters_untrusted_text() {
    struct Fixture;
    impl server::Handler for Fixture {
        type Error = russh::Error;
        async fn auth_password(&mut self, _: &str, pw: &str) -> Result<server::Auth, Self::Error> {
            assert_eq!(pw, "secret-password");
            Ok(server::Auth::Accept)
        }
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut config = server::Config::default();
        config
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[33; 32]).into());
        let (socket, _) = listener.accept().await.unwrap();
        server::run_stream(Arc::new(config), socket, Fixture)
            .await
            .unwrap()
            .await
    });
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "secret-user".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("secret-password".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        use_ssh_agent: false,
        session_id: "secret-label".into(),
        ..Default::default()
    };
    let (tx, rx) = async_channel::bounded(64);
    let (session, mut lines) = Session::channel(&cfg, false);
    let connection = session
        .scope(SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::new()),
            tx,
        ))
        .await
        .unwrap();
    while let Ok(ev) = rx.try_recv() {
        session.event(&ev);
    }
    session.event(&TransportEvent::Output("secret-terminal".into()));
    session.event(&TransportEvent::Error("secret-server".into()));
    session.event(&TransportEvent::Exited(SessionExit::RemoteSignal(
        "secret-signal".into(),
    )));
    session.failed(&TransportError::Auth("secret-detail".into()));
    session.closed(false, false);
    let mut text = String::new();
    while let Ok(line) = lines.try_recv() {
        text.push_str(&line)
    }
    for marker in [
        "127.0.0.1",
        "handshake",
        "kex",
        "cipher",
        "auth-attempt",
        "authentication failed",
        "remote signal",
        "connection closed",
    ] {
        assert!(text.contains(marker), "{marker} not found in {text}");
    }
    assert!(!text.contains("secret"));
    drop(connection);
    server.abort();
}

#[tokio::test]
async fn ssh_diagnostics_isolates_simultaneous_sessions() {
    let cfg = SshConnectConfig {
        hostname: "user:secret@host".into(),
        ..Default::default()
    };
    let (log, mut lines) = Session::channel(&cfg, false);
    let off = Session::default();
    let check = || async {
        tokio::task::yield_now().await;
        Handshake::current(1).disconnected(true);
    };
    tokio::join!(off.scope(check()), log.scope(check()));
    let mut text = String::new();
    while let Ok(line) = lines.try_recv() {
        text.push_str(&line)
    }
    assert_eq!(text.matches("transport disconnected").count(), 1);
    assert!(!text.contains("secret"));
}

#[test]
fn ssh_diagnostics_appends_privately_and_rejects_redirected_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    assert_eq!(size(&file), 0);
    append(&file, b"first\n").unwrap();
    append(&file, b"second\n").unwrap();
    assert_eq!(size(&file), 13);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let link = dir.path().join("link");
        symlink(&file, &link).unwrap();
        assert!(append(&link, b"x").is_err());
        std::fs::hard_link(&file, dir.path().join("hard")).unwrap();
        assert!(append(&file, b"x").is_err());
        assert_eq!(size(&file), 13);
    }
}
