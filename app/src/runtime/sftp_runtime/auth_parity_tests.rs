//! Linux loopback parity tests for `11c1-121` (SFTP auth paths: OpenSSH CA cert,
//! encrypted identity file + passphrase prompt/cancel, inline PEM key, real local
//! `ssh-agent`, password saved/prompt/cancel, and FIDO prompt/touch event routing).

use super::*;
use crate::chrome::sftp::{
    credentials::Answers,
    state::{SftpAction, SftpCredentialKind, SftpModalState, SftpWorkspaceState},
};
use netcatty_transport::types::{
    AuthPrompt, FidoPromptKind, FidoRecoveryReason, HostKeyPolicy, SshAuthMethod, SshKeyMaterial,
    TransportEvent,
};
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{Certificate, PublicKey};
use russh::{server, Channel, ChannelId};
use russh_sftp::protocol::{
    File, FileAttributes, Handle, Name, SftpHandle, SftpString, Status, StatusCode,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

const PARITY_HOME: &str = "/home/sftp-parity";
const PARITY_FILE: &str = "parity-check.txt";

#[derive(Default)]
struct LoopbackSftpHandler {
    listed_handles: HashMap<String, bool>,
}

impl russh_sftp::server::Handler for LoopbackSftpHandler {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, _path: SftpString) -> Result<Name, StatusCode> {
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o040755);
        Ok(Name {
            id,
            files: vec![File::new(PARITY_HOME, attrs)],
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        let handle = format!("dir:{}", String::from_utf8_lossy(path.as_bytes()));
        self.listed_handles.insert(handle.clone(), false);
        Ok(Handle {
            id,
            handle: handle.into(),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        let key = String::from_utf8_lossy(handle.as_bytes()).into_owned();
        match self.listed_handles.get_mut(&key) {
            Some(done) if !*done => {
                *done = true;
                let mut attrs = FileAttributes::empty();
                attrs.size = Some(42);
                attrs.permissions = Some(0o100644);
                Ok(Name {
                    id,
                    files: vec![File::new(PARITY_FILE, attrs)],
                })
            }
            _ => Err(StatusCode::Eof),
        }
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        let key = String::from_utf8_lossy(handle.as_bytes()).into_owned();
        self.listed_handles.remove(&key);
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        })
    }
}

#[derive(Clone)]
enum ServerAuthRule {
    CaCertificate(PublicKey),
    PublicKey(PublicKey),
    Password(String),
}

struct ServerMetrics {
    cert_accepted: AtomicBool,
    pubkey_accepted: AtomicBool,
    password_accepted: AtomicBool,
    sftp_sessions_opened: AtomicUsize,
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self {
            cert_accepted: AtomicBool::new(false),
            pubkey_accepted: AtomicBool::new(false),
            password_accepted: AtomicBool::new(false),
            sftp_sessions_opened: AtomicUsize::new(0),
        }
    }
}

struct LoopbackSftpPeer {
    rule: ServerAuthRule,
    metrics: Arc<ServerMetrics>,
    channels: HashMap<ChannelId, Channel<server::Msg>>,
}

impl server::Handler for LoopbackSftpPeer {
    type Error = russh::Error;

    async fn auth_openssh_certificate(
        &mut self,
        username: &str,
        cert: &Certificate,
    ) -> Result<server::Auth, Self::Error> {
        if let ServerAuthRule::CaCertificate(ca) = &self.rule {
            let ca_fp = ca.fingerprint(russh::keys::ssh_key::HashAlg::Sha256);
            let valid = cert.validate([&ca_fp]).is_ok()
                && cert.valid_principals().iter().any(|p| p == username);
            if valid {
                self.metrics.cert_accepted.store(true, Ordering::SeqCst);
                return Ok(server::Auth::Accept);
            }
        }
        Ok(server::Auth::reject())
    }

    async fn auth_publickey(
        &mut self,
        _user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        if let ServerAuthRule::PublicKey(expected) = &self.rule {
            if key.public_key.key_data() == expected.key_data() {
                self.metrics.pubkey_accepted.store(true, Ordering::SeqCst);
                return Ok(server::Auth::Accept);
            }
        }
        Ok(server::Auth::reject())
    }

    async fn auth_password(
        &mut self,
        _user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        if let ServerAuthRule::Password(expected) = &self.rule {
            if password == expected {
                self.metrics.password_accepted.store(true, Ordering::SeqCst);
                return Ok(server::Auth::Accept);
            }
        }
        Ok(server::Auth::reject())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            return session.channel_failure(id);
        }
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        self.metrics.sftp_sessions_opened.fetch_add(1, Ordering::SeqCst);
        tokio::spawn(async move {
            russh_sftp::server::run(channel.into_stream(), LoopbackSftpHandler::default()).await;
        });
        Ok(())
    }

    async fn channel_close(
        &mut self,
        id: ChannelId,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.remove(&id);
        Ok(())
    }
}

struct LoopbackSftpServer {
    port: u16,
    metrics: Arc<ServerMetrics>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for LoopbackSftpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn start_loopback_sftp_server(rule: ServerAuthRule, seed: u8) -> LoopbackSftpServer {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind loopback sftp listener");
    let port = listener.local_addr().unwrap().port();
    let mut srv_cfg = server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
    srv_cfg.auth_rejection_time = Duration::ZERO;
    srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
    srv_cfg.keys.push(Ed25519Keypair::from_seed(&[seed; 32]).into());
    let srv_cfg = Arc::new(srv_cfg);
    let metrics = Arc::new(ServerMetrics::default());
    let task_metrics = Arc::clone(&metrics);
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cfg = Arc::clone(&srv_cfg);
            let peer = LoopbackSftpPeer {
                rule: rule.clone(),
                metrics: Arc::clone(&task_metrics),
                channels: HashMap::new(),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(cfg, stream, peer).await;
            });
        }
    });
    LoopbackSftpServer {
        port,
        metrics,
        task,
    }
}

fn run_ok(cmd: &mut Command, context: &str) {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("failed to run {context}: {e}"));
    assert!(
        out.status.success(),
        "{context} failed ({:?}): stdout={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

fn ssh_keygen_ed25519(path: &Path, passphrase: &str) {
    let mut cmd = Command::new("ssh-keygen");
    cmd.arg("-q")
        .arg("-t")
        .arg("ed25519")
        .arg("-N")
        .arg(passphrase)
        .arg("-f")
        .arg(path);
    run_ok(&mut cmd, "ssh-keygen ed25519");
}

fn read_openssh_pubkey(pub_path: &Path) -> PublicKey {
    let text = std::fs::read_to_string(pub_path).expect("read public key file");
    PublicKey::from_openssh(text.trim()).expect("parse OpenSSH public key")
}

async fn recv_credentials_event(
    events: &async_channel::Receiver<SftpRuntimeEvent>,
) -> SftpRuntimeEvent {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let event = tokio::time::timeout(remaining, events.recv())
            .await
            .expect("timed out waiting for SftpRuntimeEvent::Credentials")
            .expect("runtime events channel closed");
        if matches!(event, SftpRuntimeEvent::Credentials { .. }) {
            return event;
        }
    }
}

struct IsolatedSshAgent {
    _dir: tempfile::TempDir,
    sock_path: PathBuf,
    child: Child,
}

impl IsolatedSshAgent {
    fn start() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("nc-ag-")
            .tempdir()
            .expect("create short tempdir for ssh-agent socket");
        let sock_path = dir.path().join("a.sock");
        let child = Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&sock_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn isolated ssh-agent -D");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !sock_path.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "isolated ssh-agent did not create socket {}",
                sock_path.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Self {
            _dir: dir,
            sock_path,
            child,
        }
    }

    fn add_key(&self, key_path: &Path) {
        let mut cmd = Command::new("ssh-add");
        cmd.arg(key_path)
            .env("SSH_AUTH_SOCK", &self.sock_path)
            .env_remove("SSH_ASKPASS")
            .env_remove("DISPLAY");
        run_ok(&mut cmd, "ssh-add into isolated ssh-agent");
    }

    fn socket_str(&self) -> String {
        self.sock_path.to_string_lossy().into_owned()
    }
}

impl Drop for IsolatedSshAgent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
async fn sftp_openssh_ca_certificate_auth_opens_session_and_lists_dir() {
    let dir = tempfile::tempdir().unwrap();
    let ca_key = dir.path().join("ca");
    let user_key = dir.path().join("user_id");
    ssh_keygen_ed25519(&ca_key, "");
    ssh_keygen_ed25519(&user_key, "");

    let mut sign = Command::new("ssh-keygen");
    sign.arg("-q")
        .arg("-s")
        .arg(&ca_key)
        .arg("-I")
        .arg("sftp-parity-cert")
        .arg("-n")
        .arg("sftpuser")
        .arg("-V")
        .arg("-5m:+5m")
        .arg(dir.path().join("user_id.pub"));
    run_ok(&mut sign, "ssh-keygen sign OpenSSH user cert");

    let ca_pub = read_openssh_pubkey(&dir.path().join("ca.pub"));
    let cert_openssh = std::fs::read_to_string(dir.path().join("user_id-cert.pub"))
        .expect("read generated OpenSSH cert");

    let server = start_loopback_sftp_server(ServerAuthRule::CaCertificate(ca_pub), 41).await;
    let controller = Arc::new(LiveSftpController::new(Arc::new(
        InMemoryHostKeyStore::new(),
    )));

    let cfg = SshConnectConfig {
        session_id: "sftp-parity-cert".into(),
        hostname: "127.0.0.1".into(),
        port: server.port,
        username: "sftpuser".into(),
        auth_method: SshAuthMethod::Certificate,
        keys: vec![SshKeyMaterial {
            key_id: Some("cert-key".into()),
            label: "CA-signed ed25519".into(),
            private_key_pem: None,
            private_key_path: Some(user_key),
            certificate_openssh: Some(cert_openssh),
            passphrase: None,
        }],
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };

    let home = tokio::time::timeout(
        Duration::from_secs(10),
        controller.connect_ssh_host(SftpPaneSide::Right, "host:cert-parity", &cfg, SftpEncoding::Utf8),
    )
    .await
    .expect("cert SFTP connect timeout")
    .expect("cert SFTP connect failed");

    assert_eq!(home, PARITY_HOME);
    assert!(server.metrics.cert_accepted.load(Ordering::SeqCst));
    assert_eq!(server.metrics.sftp_sessions_opened.load(Ordering::SeqCst), 1);

    let entries = controller
        .list_dir("host:cert-parity", &home)
        .await
        .expect("list_dir over cert-authed SFTP");
    assert!(entries.iter().any(|e| e.name == PARITY_FILE));
    let _ = controller.disconnect_session("host:cert-parity").await;
}

#[tokio::test]
async fn sftp_encrypted_identity_file_passphrase_cancel_aborts_and_valid_passphrase_opens_session() {
    let dir = tempfile::tempdir().unwrap();
    let locked_key = dir.path().join("locked_id");
    ssh_keygen_ed25519(&locked_key, "correct-sftp-pass");
    let pubkey = read_openssh_pubkey(&dir.path().join("locked_id.pub"));

    // 1. Cancel on interactive passphrase prompt aborts without opening an SFTP session.
    {
        let server = start_loopback_sftp_server(ServerAuthRule::PublicKey(pubkey.clone()), 42).await;
        let controller = Arc::new(LiveSftpController::new(Arc::new(
            InMemoryHostKeyStore::new(),
        )));
        let events = controller.runtime_events();
        let cfg = SshConnectConfig {
            session_id: "sftp-parity-passphrase-cancel".into(),
            hostname: "127.0.0.1".into(),
            port: server.port,
            username: "sftpuser".into(),
            auth_method: SshAuthMethod::Key,
            keys: vec![SshKeyMaterial {
                key_id: None,
                label: "locked-identity".into(),
                private_key_pem: None,
                private_key_path: Some(locked_key.clone()),
                certificate_openssh: None,
                passphrase: None,
            }],
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let c = Arc::clone(&controller);
        let connect = tokio::spawn(async move {
            c.connect_ssh_host(
                SftpPaneSide::Right,
                "host:passphrase-cancel",
                &cfg,
                SftpEncoding::Utf8,
            )
            .await
        });

        let mut workspace = SftpWorkspaceState::default();
        let ev = recv_credentials_event(&events).await;
        LiveSftpController::apply_runtime_event(&mut workspace, ev);
        assert!(matches!(
            workspace.visible_modal(),
            Some(SftpModalState::Credentials {
                kind: SftpCredentialKind::Passphrase,
                ..
            })
        ));
        workspace.apply(SftpAction::CloseModal);

        let err = tokio::time::timeout(Duration::from_secs(10), connect)
            .await
            .expect("cancel join timeout")
            .expect("cancel task panicked")
            .expect_err("canceled passphrase must fail connection");
        assert!(matches!(err, TransportError::Cancelled), "got {err:?}");
        assert_eq!(server.metrics.sftp_sessions_opened.load(Ordering::SeqCst), 0);
        assert!(controller
            .list_dir("host:passphrase-cancel", PARITY_HOME)
            .await
            .is_err());
    }

    // 2. Providing the valid passphrase unlocks the identity file and opens SFTP.
    {
        let server = start_loopback_sftp_server(ServerAuthRule::PublicKey(pubkey), 43).await;
        let controller = Arc::new(LiveSftpController::new(Arc::new(
            InMemoryHostKeyStore::new(),
        )));
        let events = controller.runtime_events();
        let cfg = SshConnectConfig {
            session_id: "sftp-parity-passphrase-ok".into(),
            hostname: "127.0.0.1".into(),
            port: server.port,
            username: "sftpuser".into(),
            auth_method: SshAuthMethod::Key,
            keys: vec![SshKeyMaterial {
                key_id: None,
                label: "locked-identity".into(),
                private_key_pem: None,
                private_key_path: Some(locked_key),
                certificate_openssh: None,
                passphrase: None,
            }],
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let c = Arc::clone(&controller);
        let connect = tokio::spawn(async move {
            c.connect_ssh_host(
                SftpPaneSide::Right,
                "host:passphrase-ok",
                &cfg,
                SftpEncoding::Utf8,
            )
            .await
        });

        let mut workspace = SftpWorkspaceState::default();
        let ev = recv_credentials_event(&events).await;
        LiveSftpController::apply_runtime_event(&mut workspace, ev);
        let Some(SftpModalState::Credentials {
            request,
            kind: SftpCredentialKind::Passphrase,
            ..
        }) = workspace.visible_modal()
        else {
            panic!("expected passphrase credential modal");
        };
        let request = *request;
        workspace.apply(SftpAction::AnswerCredentials {
            request,
            values: Answers(Some(vec!["correct-sftp-pass".into()])),
        });

        let home = tokio::time::timeout(Duration::from_secs(10), connect)
            .await
            .expect("passphrase connect timeout")
            .expect("passphrase task panicked")
            .expect("passphrase SFTP connect failed");
        assert_eq!(home, PARITY_HOME);
        assert!(server.metrics.pubkey_accepted.load(Ordering::SeqCst));
        let entries = controller
            .list_dir("host:passphrase-ok", &home)
            .await
            .expect("list_dir after passphrase unlock");
        assert!(entries.iter().any(|e| e.name == PARITY_FILE));
        let _ = controller.disconnect_session("host:passphrase-ok").await;
    }
}

#[tokio::test]
async fn sftp_inline_pem_key_auth_opens_session_and_lists_dir() {
    let dir = tempfile::tempdir().unwrap();
    let inline_key = dir.path().join("inline_id");
    ssh_keygen_ed25519(&inline_key, "");
    let pubkey = read_openssh_pubkey(&dir.path().join("inline_id.pub"));
    let pem = std::fs::read_to_string(&inline_key).expect("read inline PEM");
    // Delete key file so authentication can only succeed via inline PEM material.
    std::fs::remove_file(&inline_key).unwrap();

    let server = start_loopback_sftp_server(ServerAuthRule::PublicKey(pubkey), 44).await;
    let controller = Arc::new(LiveSftpController::new(Arc::new(
        InMemoryHostKeyStore::new(),
    )));
    let cfg = SshConnectConfig {
        session_id: "sftp-parity-inline-pem".into(),
        hostname: "127.0.0.1".into(),
        port: server.port,
        username: "sftpuser".into(),
        auth_method: SshAuthMethod::Key,
        keys: vec![SshKeyMaterial {
            key_id: Some("inline-1".into()),
            label: "inline-pem".into(),
            private_key_pem: Some(pem),
            private_key_path: None,
            certificate_openssh: None,
            passphrase: None,
        }],
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };

    let home = tokio::time::timeout(
        Duration::from_secs(10),
        controller.connect_ssh_host(SftpPaneSide::Left, "host:inline-pem", &cfg, SftpEncoding::Utf8),
    )
    .await
    .expect("inline PEM connect timeout")
    .expect("inline PEM connect failed");

    assert_eq!(home, PARITY_HOME);
    assert!(server.metrics.pubkey_accepted.load(Ordering::SeqCst));
    let entries = controller
        .list_dir("host:inline-pem", &home)
        .await
        .expect("list_dir with inline PEM");
    assert!(entries.iter().any(|e| e.name == PARITY_FILE));
    let _ = controller.disconnect_session("host:inline-pem").await;
}

#[tokio::test]
async fn sftp_real_local_ssh_agent_auth_opens_session_and_lists_dir() {
    let agent = IsolatedSshAgent::start();
    let key_dir = tempfile::tempdir().unwrap();
    let agent_key = key_dir.path().join("agent_id");
    ssh_keygen_ed25519(&agent_key, "");
    let pubkey = read_openssh_pubkey(&key_dir.path().join("agent_id.pub"));
    agent.add_key(&agent_key);
    // Remove key from disk after adding to ssh-agent so only the agent holds it.
    std::fs::remove_file(&agent_key).unwrap();

    let server = start_loopback_sftp_server(ServerAuthRule::PublicKey(pubkey), 45).await;
    let controller = Arc::new(LiveSftpController::new(Arc::new(
        InMemoryHostKeyStore::new(),
    )));
    let cfg = SshConnectConfig {
        session_id: "sftp-parity-agent".into(),
        hostname: "127.0.0.1".into(),
        port: server.port,
        username: "sftpuser".into(),
        auth_method: SshAuthMethod::Auto,
        keys: Vec::new(),
        password: None,
        use_ssh_agent: true,
        identity_agent: Some(agent.socket_str()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };

    let home = tokio::time::timeout(
        Duration::from_secs(10),
        controller.connect_ssh_host(SftpPaneSide::Right, "host:agent-parity", &cfg, SftpEncoding::Utf8),
    )
    .await
    .expect("ssh-agent SFTP connect timeout")
    .expect("ssh-agent SFTP connect failed");

    assert_eq!(home, PARITY_HOME);
    assert!(server.metrics.pubkey_accepted.load(Ordering::SeqCst));
    let entries = controller
        .list_dir("host:agent-parity", &home)
        .await
        .expect("list_dir with ssh-agent auth");
    assert!(entries.iter().any(|e| e.name == PARITY_FILE));
    let _ = controller.disconnect_session("host:agent-parity").await;
}

#[tokio::test]
async fn sftp_password_auth_saved_prompt_and_cancel() {
    const SECRET: &str = "sftp-parity-secret";

    // 1. Saved password connects directly and lists directory.
    {
        let server = start_loopback_sftp_server(ServerAuthRule::Password(SECRET.into()), 46).await;
        let controller = Arc::new(LiveSftpController::new(Arc::new(
            InMemoryHostKeyStore::new(),
        )));
        let cfg = SshConnectConfig {
            session_id: "sftp-parity-pw-saved".into(),
            hostname: "127.0.0.1".into(),
            port: server.port,
            username: "sftpuser".into(),
            auth_method: SshAuthMethod::Password,
            password: Some(SECRET.into()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let home = tokio::time::timeout(
            Duration::from_secs(10),
            controller.connect_ssh_host(SftpPaneSide::Left, "host:pw-saved", &cfg, SftpEncoding::Utf8),
        )
        .await
        .expect("saved password timeout")
        .expect("saved password connect failed");
        assert_eq!(home, PARITY_HOME);
        assert!(server.metrics.password_accepted.load(Ordering::SeqCst));
        let entries = controller.list_dir("host:pw-saved", &home).await.unwrap();
        assert!(entries.iter().any(|e| e.name == PARITY_FILE));
        let _ = controller.disconnect_session("host:pw-saved").await;
    }

    // 2. Missing password triggers interactive prompt; valid answer opens SFTP.
    {
        let server = start_loopback_sftp_server(ServerAuthRule::Password(SECRET.into()), 47).await;
        let controller = Arc::new(LiveSftpController::new(Arc::new(
            InMemoryHostKeyStore::new(),
        )));
        let events = controller.runtime_events();
        let cfg = SshConnectConfig {
            session_id: "sftp-parity-pw-prompt".into(),
            hostname: "127.0.0.1".into(),
            port: server.port,
            username: "sftpuser".into(),
            auth_method: SshAuthMethod::Password,
            password: None,
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let c = Arc::clone(&controller);
        let connect = tokio::spawn(async move {
            c.connect_ssh_host(SftpPaneSide::Right, "host:pw-prompt", &cfg, SftpEncoding::Utf8)
                .await
        });

        let mut workspace = SftpWorkspaceState::default();
        let ev = recv_credentials_event(&events).await;
        LiveSftpController::apply_runtime_event(&mut workspace, ev);
        let Some(SftpModalState::Credentials {
            request,
            kind: SftpCredentialKind::Password,
            ..
        }) = workspace.visible_modal()
        else {
            panic!("expected password prompt modal");
        };
        let request = *request;
        workspace.apply(SftpAction::AnswerCredentials {
            request,
            values: Answers(Some(vec![SECRET.into()])),
        });

        let home = tokio::time::timeout(Duration::from_secs(10), connect)
            .await
            .expect("prompt password timeout")
            .expect("prompt password task panicked")
            .expect("prompt password connect failed");
        assert_eq!(home, PARITY_HOME);
        let entries = controller.list_dir("host:pw-prompt", &home).await.unwrap();
        assert!(entries.iter().any(|e| e.name == PARITY_FILE));
        let _ = controller.disconnect_session("host:pw-prompt").await;
    }

    // 3. Canceling the missing-password prompt aborts cleanly without opening SFTP.
    {
        let server = start_loopback_sftp_server(ServerAuthRule::Password(SECRET.into()), 48).await;
        let controller = Arc::new(LiveSftpController::new(Arc::new(
            InMemoryHostKeyStore::new(),
        )));
        let events = controller.runtime_events();
        let cfg = SshConnectConfig {
            session_id: "sftp-parity-pw-cancel".into(),
            hostname: "127.0.0.1".into(),
            port: server.port,
            username: "sftpuser".into(),
            auth_method: SshAuthMethod::Password,
            password: None,
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let c = Arc::clone(&controller);
        let connect = tokio::spawn(async move {
            c.connect_ssh_host(SftpPaneSide::Right, "host:pw-cancel", &cfg, SftpEncoding::Utf8)
                .await
        });

        let mut workspace = SftpWorkspaceState::default();
        let ev = recv_credentials_event(&events).await;
        LiveSftpController::apply_runtime_event(&mut workspace, ev);
        assert!(matches!(
            workspace.visible_modal(),
            Some(SftpModalState::Credentials {
                kind: SftpCredentialKind::Password,
                ..
            })
        ));
        workspace.apply(SftpAction::CloseModal);

        let err = tokio::time::timeout(Duration::from_secs(10), connect)
            .await
            .expect("cancel password timeout")
            .expect("cancel password task panicked")
            .expect_err("canceled password prompt must fail");
        assert!(matches!(err, TransportError::Cancelled), "got {err:?}");
        assert_eq!(server.metrics.sftp_sessions_opened.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn sftp_fido_prompt_routes_to_credentials_modal_and_fido_touch_emits_status_banner() {
    let mut workspace = SftpWorkspaceState::default();

    // 1. AuthPrompt::FidoPrompt routes to SftpRuntimeEvent::Credentials (never dropped into StatusBanner)
    //    and answering delivers the PIN over respond.
    let (respond_tx, respond_rx) = async_channel::bounded(1);
    let (transport_tx, transport_rx) = async_channel::bounded(4);
    let (runtime_tx, runtime_rx) = async_channel::bounded(4);
    transport_tx
        .try_send(TransportEvent::Prompt(AuthPrompt::FidoPrompt {
            request_id: "fido-req-1".into(),
            session_id: "sftp-fido".into(),
            kind: FidoPromptKind::Pin,
            title: Some("Security Key PIN".into()),
            message: Some("Enter PIN for ED25519-SK key".into()),
            key_name: Some("yubikey-sftp".into()),
            notification_only: false,
            reason: FidoRecoveryReason::Failed,
            allow_password_fallback: false,
            respond: respond_tx,
        }))
        .unwrap();
    drop(transport_tx);
    forward_connection_challenges(
        transport_rx,
        runtime_tx,
        SftpPaneSide::Right,
        "fido-host".into(),
        None,
        |_| {},
    )
    .await;

    let event = runtime_rx.try_recv().expect("expected forwarded FidoPrompt event");
    assert!(
        matches!(
            event,
            SftpRuntimeEvent::Credentials {
                prompt: AuthPrompt::FidoPrompt { .. },
                ..
            }
        ),
        "FidoPrompt must route to SftpRuntimeEvent::Credentials, got {event:?}"
    );
    LiveSftpController::apply_runtime_event(&mut workspace, event);
    let Some(SftpModalState::Credentials {
        request,
        title,
        instructions,
        fields,
        ..
    }) = workspace.visible_modal()
    else {
        panic!("expected visible credentials modal for FidoPrompt");
    };
    assert_eq!(title, "Security Key PIN");
    assert!(instructions.contains("yubikey-sftp"));
    assert_eq!(fields, &[("PIN".to_string(), false)]);
    let request = *request;
    workspace.apply(SftpAction::AnswerCredentials {
        request,
        values: Answers(Some(vec!["987654".into()])),
    });
    assert_eq!(respond_rx.try_recv().unwrap().as_deref(), Some("987654"));
    assert!(workspace.visible_modal().is_none());

    // 2. Canceling a forwarded FidoPrompt delivers None over respond.
    let (respond_tx, respond_rx) = async_channel::bounded(1);
    let (transport_tx, transport_rx) = async_channel::bounded(4);
    let (runtime_tx, runtime_rx) = async_channel::bounded(4);
    transport_tx
        .try_send(TransportEvent::Prompt(AuthPrompt::FidoPrompt {
            request_id: "fido-req-2".into(),
            session_id: "sftp-fido".into(),
            kind: FidoPromptKind::Pin,
            title: None,
            message: None,
            key_name: Some("yubikey-sftp".into()),
            notification_only: false,
            reason: FidoRecoveryReason::Failed,
            allow_password_fallback: false,
            respond: respond_tx,
        }))
        .unwrap();
    drop(transport_tx);
    forward_connection_challenges(
        transport_rx,
        runtime_tx,
        SftpPaneSide::Right,
        "fido-host".into(),
        None,
        |_| {},
    )
    .await;
    let event = runtime_rx.try_recv().unwrap();
    LiveSftpController::apply_runtime_event(&mut workspace, event);
    assert!(workspace.visible_modal().is_some());
    workspace.apply(SftpAction::CloseModal);
    assert_eq!(respond_rx.try_recv().unwrap(), None);
    assert!(workspace.visible_modal().is_none());

    // 3. AuthPrompt::FidoTouch stays a StatusBanner (no text input modal).
    let (cancel_tx, _cancel_rx) = async_channel::bounded(1);
    let (transport_tx, transport_rx) = async_channel::bounded(4);
    let (runtime_tx, runtime_rx) = async_channel::bounded(4);
    transport_tx
        .try_send(TransportEvent::Prompt(AuthPrompt::FidoTouch {
            request_id: "fido-touch-1".into(),
            session_id: "sftp-fido".into(),
            message: "Touch your security key (yubikey-sftp) to confirm.".into(),
            cancel: cancel_tx,
        }))
        .unwrap();
    drop(transport_tx);
    forward_connection_challenges(
        transport_rx,
        runtime_tx,
        SftpPaneSide::Right,
        "fido-host".into(),
        None,
        |_| {},
    )
    .await;
    let event = runtime_rx.try_recv().unwrap();
    assert!(
        matches!(event, SftpRuntimeEvent::StatusBanner(ref m) if m.contains("Touch your security key")),
        "FidoTouch must emit StatusBanner, got {event:?}"
    );
    LiveSftpController::apply_runtime_event(&mut workspace, event);
    assert!(workspace.visible_modal().is_none());
    assert_eq!(
        workspace.status_banner.as_deref(),
        Some("Touch your security key (yubikey-sftp) to confirm.")
    );
}
