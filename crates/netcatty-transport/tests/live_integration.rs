//! Live integration tests exercising real SSH, SFTP, Port Forwarding (-L / -D),
//! Telnet, Local PTY, System Manager, and VNC transports against the isolated
//! `netcatty-gpui-test-host` lab (`127.0.0.1:22222` / `22223`) and local OS.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;

#[cfg(windows)]
mod windows_pty;
#[cfg(not(windows))]
use netcatty_transport::{local_pty::LocalPtyTransport, types::LocalPtyConfig};
use netcatty_transport::port_forward::SshPortForwardService;
use netcatty_transport::sftp::{
    transfer_file_with_progress, LocalFsSession, RusshSftpSession, TransferController,
};
use netcatty_transport::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection, SshTransport};
use netcatty_transport::system_manager::DefaultSystemManagerService;
use netcatty_transport::telnet::TelnetTransport;
use netcatty_transport::traits::{
    PortForwardService, SftpSession, SystemManagerService, TerminalTransport,
};
use netcatty_transport::types::{
    AuthPrompt, HostKeyDecision, HostKeyPolicy, PortForwardKind, PortForwardRule,
    PortForwardStatus, SftpEntryKind, SftpFilenameEncoding, SshAuthMethod, SshConnectConfig,
    SshKeyMaterial, TelnetConfig, TransferDirection, TransferState, TransportEvent,
};

fn test_lab_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("evidence/test-lab")
}

// These cases share one disposable OpenSSH daemon. Its default MaxStartups starts
// dropping unauthenticated clients at ten; some cases open more than one connection.
static SSH_FIXTURE_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);

fn expected_fixture_distro() -> String {
    std::env::var("NETCATTY_TEST_SSH_DISTRO").unwrap_or_else(|_| "alpine".into())
}

fn base_ssh_config() -> SshConnectConfig {
    SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: 22222,
        username: "testuser".into(),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 15,
        keepalive_interval_secs: 15,
        keepalive_count_max: 3,
        ..Default::default()
    }
}

/// The lab OpenSSH daemon has plain host keys and no HostCertificate.
#[tokio::test]
async fn ssh_algorithms_certificate_only_never_authenticates_against_plain_host_keys() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "fixture".into(), private_key_pem: None,
        private_key_path: Some(test_lab_dir().join("id_ed25519")),
        certificate_openssh: None, passphrase: None,
    });
    for (name, should_connect) in [("ssh-ed25519-cert-v01@openssh.com",false),("ssh-ed25519",true)] {
        cfg.algorithms = Some(netcatty_transport::HostAlgorithmOverrides {
            server_host_key: Some(vec![name.into()]),
            cipher: Some(vec!["aes128-ctr".into()]),
            compress: Some(vec!["none".into()]),
            ..Default::default()
        });
        let (events,_rx) = async_channel::unbounded();
        let attempt = SshClientConnection::connect(&cfg, Arc::new(InMemoryHostKeyStore::new()), events).await;
        match (attempt,should_connect) {
            (Ok(conn), true) => conn.disconnect().await.unwrap(),
            (Err(err), false) => assert!(err.ssh_connection_message().contains("negotiation"),"{err}"),
            (Ok(conn), false) => { conn.disconnect().await.unwrap(); panic!("certificate-only unexpectedly accepted a plain host key"); },
            (Err(err), true) => panic!("expected plain Ed25519 host key to connect: {err}"),
        }
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tokio::test]
async fn ssh_split_channels_track_independent_foreground_directories() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let mut cfg=base_ssh_config();
    cfg.auth_method=SshAuthMethod::Password;
    cfg.password=Some("netcatty-test-pw".into());
    cfg.session_id="original".into();
    let first=SshTransport::connect(cfg.clone(),Arc::new(InMemoryHostKeyStore::new())).await.unwrap();
    let conn=first.connection();
    cfg.session_id="split".into();
    let (tx,rx)=async_channel::bounded(512);
    let second=SshTransport::open_on_connection(cfg,conn.clone(),tx,rx).await.unwrap();
    first.write(Bytes::from_static(b"cd -- /tmp\r")).await.unwrap();
    second.write(Bytes::from_static(b"cd -- /\r")).await.unwrap();
    tokio::time::timeout(Duration::from_secs(12),async {
        loop {
            let a=conn.terminal_cwd_for_session("original").await;
            let b=conn.terminal_cwd_for_session("split").await;
            if a.as_deref()==Some("/tmp") && b.as_deref()==Some("/") {break;}
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }).await.expect("two simultaneous SSH terminals retain their own directories");
    assert!(conn.terminal_cwd().await.is_none());
    first.close().await.unwrap();
    assert_eq!(second.exec_one_shot("printf online").await.unwrap().stdout,"online");
    second.close().await.unwrap();
}

#[tokio::test]
async fn compose_queries_foreground_ssh_shell_directory_on_the_same_connection() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Password;
    cfg.password = Some("netcatty-test-pw".into());

    let store = Arc::new(InMemoryHostKeyStore::new());
    let transport = SshTransport::connect(cfg, store)
        .await
        .expect("SSH password connect to 127.0.0.1:22222 should succeed");

    let conn = transport.connection();
    assert!(conn.allows_directory_probe());
    let rx = transport.events();
    transport.write(Bytes::from_static(b"cd /tmp && printf '%s%s\\n' netcatty- ready\r")).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Ok(event) = rx.recv().await {
            if let TransportEvent::Output(bytes) = event {
                if String::from_utf8_lossy(&bytes).contains("netcatty-ready") { break; }
            }
        }
    }).await.unwrap();
    assert_eq!(conn.terminal_cwd().await.as_deref(), Some("/tmp"));
    let sftp = RusshSftpSession::open(conn.clone(), SftpFilenameEncoding::Auto).await.unwrap();
    assert!(sftp.list("/tmp").await.is_ok());
    sftp.close().await.unwrap();
    transport.write(Bytes::from_static(b"sleep 10\r")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(conn.terminal_cwd().await.is_none());
    transport.interrupt().await.unwrap();
    transport.close().await.unwrap();
}

#[tokio::test]
async fn live_ssh_password_shell_exec_distro_stats_and_ctrl_c() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Password;
    cfg.password = Some("netcatty-test-pw".into());

    let store = Arc::new(InMemoryHostKeyStore::new());
    let transport = SshTransport::connect(cfg, store)
        .await
        .expect("SSH password connect to 127.0.0.1:22222 should succeed");

    // 1. Isolated aux exec_one_shot
    let exec = transport
        .exec_one_shot("printf 'HELLO_SSH_PW' && uname -s")
        .await
        .expect("exec_one_shot should succeed");
    assert_eq!(exec.exit_code, 0);
    assert!(exec.stdout.contains("HELLO_SSH_PW"));
    assert!(exec.stdout.contains("Linux"));

    // 2. Distro detection
    let distro = transport.probe_distro().await.expect("probe_distro");
    assert_eq!(distro, expected_fixture_distro());

    // 3. ServerStats collection
    let stats = transport
        .collect_server_stats(None)
        .await
        .expect("collect_server_stats");
    assert!(stats.mem_total_bytes > 0);
    assert!(stats.disk_total_bytes > 0);

    // 4. Interactive shell write + resize + Ctrl-C interrupt
    let rx = transport.events();
    transport.resize(100, 30).await.unwrap();
    transport
        .write(Bytes::from_static(b"echo NETCATTY_INTERACTIVE_OK\n"))
        .await
        .unwrap();

    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
            if let TransportEvent::Output(bytes) = ev {
                collected.push_str(&String::from_utf8_lossy(&bytes));
                if collected.contains("NETCATTY_INTERACTIVE_OK") {
                    break;
                }
            }
        }
    }
    assert!(
        collected.contains("NETCATTY_INTERACTIVE_OK"),
        "expected interactive shell output, got: {collected}"
    );

    // Priority Ctrl+C interrupt
    transport.interrupt().await.unwrap();
    transport.close().await.unwrap();
}

#[tokio::test]
async fn live_ssh_ed25519_rsa_and_encrypted_passphrase_key_auth() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let lab = test_lab_dir();
    let store = Arc::new(InMemoryHostKeyStore::new());

    // 1. Ed25519 unencrypted key + interactive HostKeyVerify AcceptAndSave flow
    let mut ed_cfg = base_ssh_config();
    ed_cfg.auth_method = SshAuthMethod::Key;
    ed_cfg.host_key_policy = HostKeyPolicy::Prompt;
    ed_cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519")),
        certificate_openssh: None,
        passphrase: None,
    });

    let (ev_tx, ev_rx) = async_channel::bounded(32);
    let responder = tokio::spawn(async move {
        while let Ok(ev) = ev_rx.recv().await {
            if let TransportEvent::Prompt(AuthPrompt::HostKeyVerify { respond, .. }) = ev {
                let _ = respond.send(HostKeyDecision::AcceptAndSave).await;
                break;
            }
        }
    });
    let ed_conn = SshClientConnection::connect(&ed_cfg, store.clone(), ev_tx)
        .await
        .expect("Ed25519 auth with host key prompt should succeed");
    let _ = responder.await;
    let out = ed_conn.exec_one_shot("whoami").await.unwrap();
    assert_eq!(out.stdout.trim(), "testuser");
    ed_conn.disconnect().await.unwrap();

    // 2. Second connection using the saved host key should NOT prompt again (Strict policy!)
    let mut rsa_cfg = base_ssh_config();
    rsa_cfg.auth_method = SshAuthMethod::Key;
    rsa_cfg.host_key_policy = HostKeyPolicy::Strict;
    rsa_cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-rsa".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_rsa")),
        certificate_openssh: None,
        passphrase: None,
    });
    let (ev_tx2, _ev_rx2) = async_channel::bounded(16);
    let rsa_conn = SshClientConnection::connect(&rsa_cfg, store.clone(), ev_tx2)
        .await
        .expect("RSA-2048 auth with saved host key should succeed");
    let out = rsa_conn.exec_one_shot("id -un").await.unwrap();
    assert_eq!(out.stdout.trim(), "testuser");
    rsa_conn.disconnect().await.unwrap();

    // Verify key was saved in store
    assert!(
        store.lookup("127.0.0.1", 22222, "ssh-ed25519").is_some()
            || store.lookup("127.0.0.1", 22222, "ecdsa-sha2-nistp256").is_some()
            || store.lookup("127.0.0.1", 22222, "rsa-sha2-512").is_some()
    );

    // 3. Encrypted Ed25519 key with interactive AuthPrompt::Passphrase
    let mut pass_cfg = base_ssh_config();
    pass_cfg.auth_method = SshAuthMethod::Key;
    pass_cfg.host_key_policy = HostKeyPolicy::AcceptAll;
    pass_cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519-pass".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519_pass")),
        certificate_openssh: None,
        passphrase: None, // Force interactive passphrase prompt!
    });
    let (ev_tx3, ev_rx3) = async_channel::bounded(16);
    let pass_responder = tokio::spawn(async move {
        while let Ok(ev) = ev_rx3.recv().await {
            if let TransportEvent::Prompt(AuthPrompt::Passphrase { respond, .. }) = ev {
                let _ = respond
                    .send(Some((zeroize::Zeroizing::new("key-passphrase-123".into()), false)))
                    .await;
                break;
            }
        }
    });
    let pass_conn = SshClientConnection::connect(&pass_cfg, store, ev_tx3)
        .await
        .expect("Encrypted Ed25519 passphrase prompt auth should succeed");
    let _ = pass_responder.await;
    let out = pass_conn.exec_one_shot("echo PASS_OK").await.unwrap();
    assert_eq!(out.stdout.trim(), "PASS_OK");
    pass_conn.disconnect().await.unwrap();
}

#[tokio::test]
async fn live_sftp_list_cjk_symlinks_upload_download_chmod_archive() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let lab = test_lab_dir();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519")),
        certificate_openssh: None,
        passphrase: None,
    });

    let (ev_tx, _ev_rx) = async_channel::bounded(16);
    let conn = Arc::new(
        SshClientConnection::connect(&cfg, Arc::new(InMemoryHostKeyStore::new()), ev_tx)
            .await
            .unwrap(),
    );
    let sftp = Arc::new(
        RusshSftpSession::open(conn.clone(), SftpFilenameEncoding::Auto)
            .await
            .expect("open SFTP subsystem"),
    );

    let home = sftp.home_dir().await.unwrap();
    assert_eq!(home, "/home/testuser");

    // 1. List fixtures: CJK + valid symlink + broken symlink
    let entries = sftp.list("/home/testuser/sftp-fixtures").await.unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"hello.txt"), "missing hello.txt: {names:?}");
    assert!(names.contains(&"测试文件.txt"), "missing CJK Chinese file: {names:?}");
    assert!(names.contains(&"日本語.md"), "missing CJK Japanese file: {names:?}");
    assert!(names.contains(&"sample-1mb.bin"), "missing sample-1mb.bin");

    let valid_link = entries
        .iter()
        .find(|e| e.name == "link-to-hello.txt")
        .expect("valid symlink present");
    assert_eq!(valid_link.kind, SftpEntryKind::Symlink);
    assert_eq!(valid_link.link_target, Some(SftpEntryKind::File));

    let broken_link = entries
        .iter()
        .find(|e| e.name == "broken-link")
        .expect("broken symlink must list without crashing");
    assert_eq!(broken_link.kind, SftpEntryKind::Symlink);
    assert_eq!(broken_link.link_target, None);

    // 2. Download 1 MiB binary and verify exact SHA-256 against remote sha256sum
    let tmp = tempfile::tempdir().unwrap();
    let local_fs = Arc::new(LocalFsSession::new(Some(tmp.path().to_path_buf())));
    let dl_path = tmp.path().join("downloaded-1mb.bin");
    let dl_res = transfer_file_with_progress(
        "dl-1mb".into(),
        TransferDirection::Download,
        sftp.clone(),
        local_fs.clone(),
        "/home/testuser/sftp-fixtures/sample-1mb.bin",
        dl_path.to_str().unwrap(),
        sftp.endpoint_fingerprint(),
        None,
        TransferController::new(),
        None,
    )
    .await
    .expect("1 MiB SFTP download should succeed");
    assert_eq!(dl_res.state, TransferState::Completed);

    let local_bytes = tokio::fs::read(&dl_path).await.unwrap();
    assert_eq!(local_bytes.len(), 1024 * 1024);
    let remote_sum = conn
        .exec_one_shot("sha256sum /home/testuser/sftp-fixtures/sample-1mb.bin | awk '{print $1}'")
        .await
        .unwrap();
    assert_eq!(hex_sha256(&local_bytes), remote_sum.stdout.trim());

    // 3. Upload -> stat -> chmod -> rename -> mkdir -> archive -> extract -> recursive delete
    let work_dir = format!("/tmp/netcatty-sftp-it-{}", uuid::Uuid::new_v4());
    sftp.mkdir(&work_dir).await.unwrap();
    let upload_src = tmp.path().join("upload-test.bin");
    let upload_data: Vec<u8> = (0..120_000).map(|i| (i % 251) as u8).collect();
    tokio::fs::write(&upload_src, &upload_data).await.unwrap();

    let remote_file = format!("{work_dir}/uploaded.bin");
    let ul_res = transfer_file_with_progress(
        "ul-120k".into(),
        TransferDirection::Upload,
        local_fs.clone(),
        sftp.clone(),
        upload_src.to_str().unwrap(),
        &remote_file,
        sftp.endpoint_fingerprint(),
        None,
        TransferController::new(),
        None,
    )
    .await
    .expect("pipelined <= 32 KiB upload should succeed");
    assert_eq!(ul_res.state, TransferState::Completed);
    assert_eq!(ul_res.bytes_transferred, upload_data.len() as u64);

    let st = sftp.stat(&remote_file).await.unwrap();
    assert_eq!(st.size, upload_data.len() as u64);

    // Verify exact content hash on server
    let ul_sum = conn
        .exec_one_shot(&format!("sha256sum {remote_file} | awk '{{print $1}}'"))
        .await
        .unwrap();
    assert_eq!(hex_sha256(&upload_data), ul_sum.stdout.trim());

    // chmod + rename + archive create/extract + recursive delete
    sftp.chmod(&remote_file, 0o755).await.unwrap();
    let st_chmod = sftp.stat(&remote_file).await.unwrap();
    assert_eq!(st_chmod.mode & 0o777, 0o755);

    let renamed = format!("{work_dir}/renamed.bin");
    sftp.rename(&remote_file, &renamed).await.unwrap();
    let archive_path = format!("{work_dir}/pack.tar.gz");
    let extract_dir = format!("{work_dir}/out");
    sftp.create_archive(&[renamed], &archive_path).await.unwrap();
    sftp.extract_archive(&archive_path, &extract_dir)
        .await
        .unwrap();

    sftp.delete(&work_dir, true).await.unwrap();
    assert!(sftp.stat(&work_dir).await.is_err());

    sftp.close().await.unwrap();
    conn.disconnect().await.unwrap();
}

#[tokio::test]
async fn live_port_forward_local_and_dynamic_socks5_to_internal_http() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let lab = test_lab_dir();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519")),
        certificate_openssh: None,
        passphrase: None,
    });

    let pf = SshPortForwardService::default();

    // 1. Local (-L) forward to internal-only 127.0.0.1:8080 inside container
    let local_rule = PortForwardRule {
        id: "rule-local-http".into(),
        label: "Test HTTP -L".into(),
        kind: PortForwardKind::Local,
        bind_address: "127.0.0.1".into(),
        local_port: 0, // ephemeral OS-assigned port
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(8080),
        auto_reconnect: false,
    };
    let state = pf.start(&local_rule, &cfg).await.expect("start -L tunnel");
    assert_eq!(state.status, PortForwardStatus::Active);
    let bound_port = state.bound_port.expect("ephemeral bound port");

    let body = reqwest::get(format!("http://127.0.0.1:{bound_port}/health"))
        .await
        .expect("HTTP GET through -L tunnel")
        .text()
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&body)
        .unwrap_or_else(|e| panic!("expected JSON echo body ({e}): {body}"));
    assert_eq!(json["service"], "netcatty-gpui-test-host");
    assert_eq!(json["ok"], true);

    pf.stop(&local_rule.id).await.unwrap();
    // Listener port must be immediately reusable after stop (#15 #3838)
    let rebound = tokio::net::TcpListener::bind(("127.0.0.1", bound_port)).await;
    assert!(rebound.is_ok(), "port should be reusable immediately after stop()");
    drop(rebound);

    // 2. Dynamic SOCKS5 (-D) forward to internal 127.0.0.1:8080
    let dyn_rule = PortForwardRule {
        id: "rule-socks5".into(),
        label: "Test SOCKS5 -D".into(),
        kind: PortForwardKind::Dynamic,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: None,
        remote_port: None,
        auto_reconnect: false,
    };
    let dstate = pf.start(&dyn_rule, &cfg).await.expect("start -D SOCKS5");
    let socks_port = dstate.bound_port.unwrap();

    // Speak RFC 1928 SOCKS5 to reach 127.0.0.1:8080 inside the container
    let mut sock = TcpStream::connect(("127.0.0.1", socks_port)).await.unwrap();
    sock.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut greet = [0u8; 2];
    sock.read_exact(&mut greet).await.unwrap();
    assert_eq!(greet, [0x05, 0x00]);

    let mut req = vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1];
    req.extend_from_slice(&8080u16.to_be_bytes());
    sock.write_all(&req).await.unwrap();
    let mut rep = [0u8; 10];
    sock.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[1], 0x00);

    sock.write_all(b"GET /socks HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut resp_bytes = Vec::new();
    sock.read_to_end(&mut resp_bytes).await.unwrap();
    let resp_str = String::from_utf8_lossy(&resp_bytes);
    assert!(
        resp_str.contains("netcatty-gpui-test-host"),
        "expected HTTP response over -D SOCKS5, got: {resp_str}"
    );

    pf.stop_all().await.unwrap();
}

#[tokio::test]
async fn live_telnet_echo_and_commands() {
    let cfg = TelnetConfig {
        hostname: "127.0.0.1".into(),
        port: 22223,
        cols: 100,
        rows: 30,
        ..Default::default()
    };
    let telnet = TelnetTransport::connect(cfg)
        .await
        .expect("Telnet connect to 127.0.0.1:22223 should succeed");
    let rx = telnet.events();

    telnet
        .write(Bytes::from_static(b"echo netcatty-telnet-works\r\n"))
        .await
        .unwrap();

    let mut output = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
            if let TransportEvent::Output(data) = ev {
                output.push_str(&String::from_utf8_lossy(&data));
                if output.contains("netcatty-telnet-works") {
                    break;
                }
            }
        }
    }
    assert!(
        output.contains("netcatty-telnet-works"),
        "expected telnet echo output, got: {output}"
    );
    telnet.close().await.unwrap();
}

#[tokio::test]
async fn live_local_pty_spawn_write_resize_and_cwd_probe() {
    #[cfg(windows)]
    let root = tempfile::tempdir().unwrap();
    #[cfg(windows)]
    let pty = windows_pty::launch(root.path()).await;
    #[cfg(not(windows))]
    let pty = LocalPtyTransport::spawn(LocalPtyConfig {
        program: Some("/bin/sh".into()),
        cols: 80,
        rows: 24,
        ..Default::default()
    })
    .expect("spawn local PTY");

    let rx = pty.events();
    pty.resize(120, 40).await.unwrap();
    #[cfg(windows)]
    pty.write("Write-Output ('LOCAL_' + 'PTY_ALIVE')\r".into())
        .await.unwrap();
    #[cfg(not(windows))]
    pty.write(Bytes::from_static(b"echo LOCAL_PTY_ALIVE\n"))
        .await
        .unwrap();

    let mut out = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(ev)) = tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
            if let TransportEvent::Output(bytes) = ev {
                out.push_str(&String::from_utf8_lossy(&bytes));
                if out.contains("LOCAL_PTY_ALIVE") {
                    break;
                }
            }
        }
    }
    assert!(
        out.contains("LOCAL_PTY_ALIVE"),
        "expected PTY output, got: {out}"
    );

    #[cfg(windows)]
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let Some(report) = pty.win32_cwd("live-local") {
                assert_eq!(std::path::Path::new(report.cwd()), root.path());
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await.expect("PowerShell directory report");
    #[cfg(not(windows))]
    let cwd_git = pty.probe_cwd_and_git().await;
    #[cfg(not(windows))]
    assert!(cwd_git.cwd.is_some());

    pty.interrupt().await.unwrap();
    pty.close().await.unwrap();
}

#[tokio::test]
async fn live_system_manager_probes_against_ssh_container() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let lab = test_lab_dir();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519")),
        certificate_openssh: None,
        passphrase: None,
    });

    let transport = Arc::new(
        SshTransport::connect(cfg, Arc::new(InMemoryHostKeyStore::new()))
            .await
            .unwrap(),
    );
    let sid = transport.session_id().to_string();

    let sys = DefaultSystemManagerService::new();
    sys.register_session(transport.clone());

    let caps = sys.probe_capabilities(&sid).await.unwrap();
    assert_eq!(caps.os, "linux");
    assert_eq!(caps.distro.as_deref(), Some(expected_fixture_distro().as_str()));
    assert!(caps.has_tmux);

    let procs = sys.list_processes(&sid).await.unwrap();
    assert!(!procs.is_empty(), "process list should not be empty");

    let tmux = sys.list_tmux(&sid).await.unwrap();
    assert!(
        tmux.iter().any(|t| t.name == "demo-session"),
        "expected pre-seeded tmux 'demo-session', got: {tmux:?}"
    );

    let ports = sys.list_listening_ports(&sid).await.unwrap();
    assert!(
        ports.iter().any(|p| p.port == 22 || p.port == 8080 || p.port == 2323),
        "expected listening ports inside test container, got: {ports:?}"
    );

    transport.close().await.unwrap();
    let _ = CancellationToken::new();
}

#[tokio::test]
async fn live_vnc_rfb_connect_auth_and_receive_rgba_frame() {
    use netcatty_transport::remote_desktop::VncSession;
    use netcatty_transport::traits::RemoteDesktopSession;
    use netcatty_transport::types::{RemoteDesktopEvent, VncConfig};

    let cfg = VncConfig {
        hostname: "127.0.0.1".into(),
        port: 15900,
        password: Some("netcatty".into()),
        shared: true,
        view_only: false,
        connect_timeout_secs: 10,
        ..VncConfig::default()
    };
    let vnc = VncSession::connect(cfg)
        .await
        .expect("VNC RFB connect + VncAuth to 127.0.0.1:15900 should succeed");
    let (mut w, mut h) = vnc.dimensions();
    assert!(w > 0 && h > 0);

    let rx = vnc.events();
    let mut fb = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut rects_received = 0usize;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(400), rx.recv()).await {
            Ok(Ok(RemoteDesktopEvent::Frame(frame))) => {
                if (frame.width,frame.height)!=(w,h) {
                    (w,h)=(frame.width,frame.height);
                    assert!(w>0 && h>0);
                    fb=vec![0;(w as usize)*(h as usize)*4];
                }
                if let Some((rx_x, rx_y, rw, rh)) = frame.dirty_rect {
                    for y in 0..rh {
                        let dy = rx_y + y;
                        if dy >= h {
                            break;
                        }
                        let copy_w = rw.min(w.saturating_sub(rx_x)) as usize;
                        let dst_off = ((dy as usize) * (w as usize) + (rx_x as usize)) * 4;
                        let src_off = (y as usize) * (rw as usize) * 4;
                        fb[dst_off..dst_off + copy_w * 4]
                            .copy_from_slice(&frame.pixels[src_off..src_off + copy_w * 4]);
                    }
                } else if frame.pixels.len() == fb.len() {
                    fb.copy_from_slice(&frame.pixels);
                }
                rects_received += 1;
                // Stop once we have non-black pixels from the live XFCE desktop
                if fb.chunks_exact(4).any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0) {
                    break;
                }
            }
            Ok(Ok(_)) => {}
            _ => {
                if rects_received > 0 {
                    break;
                }
            }
        }
    }

    assert!(
        rects_received > 0,
        "expected at least one decoded RGBA framebuffer update from TigerVNC"
    );
    let non_black_pixels = fb
        .chunks_exact(4)
        .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
        .count();
    assert!(
        non_black_pixels > 1000,
        "expected live XFCE desktop pixels, found only {non_black_pixels} non-black pixels"
    );

    if let Ok(proof_path) = std::env::var("NETCATTY_SAVE_VNC_PROOF") {
        let png = encode_rgba_png(w, h, &fb);
        if let Some(parent) = std::path::Path::new(&proof_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&proof_path, png).expect("write VNC PNG proof");
    }

    vnc.send_pointer(100, 100, 0, 0).await.unwrap();
    vnc.send_clipboard("netcatty-vnc-clipboard".into())
        .await
        .unwrap();
    vnc.close().await.unwrap();
}

#[tokio::test]
async fn live_host_browser_socks5_tunnel_fetches_internal_http_and_binds_native_webview() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    use netcatty_transport::host_browser::{HostBrowserTunnel, NativeHostBrowser};

    let lab = test_lab_dir();
    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial {
        key_id: None,
        label: "test-ed25519".into(),
        private_key_pem: None,
        private_key_path: Some(lab.join("id_ed25519")),
        certificate_openssh: None,
        passphrase: None,
    });

    let store = Arc::new(InMemoryHostKeyStore::new());
    let terminal = SshTransport::connect(cfg.clone(), store.clone()).await.unwrap();
    cfg.keys.clear();
    let tunnel = HostBrowserTunnel::start_connection(&cfg, store, Some(terminal.connection()))
        .await
        .expect("host browser reuses the authenticated terminal without another key");
    for host in ["127.0.0.1", "127.0.0.1.netcatty-ssh.invalid"] {
        let response = tunnel.fetch_http_via_tunnel(host, 8080, "/health").await.unwrap();
        assert!(response.contains("netcatty-gpui-test-host") && response.contains("\"ok\": true"));
    }
    #[cfg(target_os = "macos")]
    if let Some(helper) = std::env::var_os("NETCATTY_TEST_WEBKIT_HELPER") {
        let port = tunnel.socks_port().to_string();
        assert!(tokio::task::spawn_blocking(move || std::process::Command::new(helper)
            .args(["--live-ssh", &port]).status().unwrap()).await.unwrap().success());
    }

    // Wire native WKWebView handle against the live SOCKS5 tunnel port
    let browser = NativeHostBrowser::new(Some((tunnel.socks_host(), tunnel.socks_port())));
    assert_eq!(
        browser.socks5_proxy(),
        Some((tunnel.socks_host().to_string(), tunnel.socks_port()))
    );
    browser.load_url("http://127.0.0.1:8080/");
    assert_eq!(browser.state().url, "http://127.0.0.1:8080/");
    browser.destroy();
    tunnel.stop().await.unwrap();
}

#[tokio::test]
async fn live_ssh_copy_id_adds_once_detects_duplicate_and_cleans_up() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    use netcatty_transport::ssh::ssh_copy_id;

    let mut cfg = base_ssh_config();
    cfg.auth_method = SshAuthMethod::Password;
    cfg.password = Some("netcatty-test-pw".into());

    let store = Arc::new(InMemoryHostKeyStore::new());
    let marker = format!("netcatty-copy-id-test-{}", uuid::Uuid::new_v4());
    let fake_pub = format!(
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl {marker}"
    );

    // 1. First copy installs key
    let r1 = ssh_copy_id(&cfg, store.clone(), &fake_pub)
        .await
        .expect("first ssh_copy_id should succeed");
    assert!(r1.added);
    assert!(!r1.already_present);
    assert!(r1.remote_path.ends_with("authorized_keys"));

    // 2. Second copy detects duplicate without duplicating entry
    let r2 = ssh_copy_id(&cfg, store.clone(), &fake_pub)
        .await
        .expect("second ssh_copy_id should detect duplicate");
    assert!(!r2.added);
    assert!(r2.already_present);

    // 3. Clean up the temporary test key line from authorized_keys
    let (ev_tx, _ev_rx) = async_channel::bounded(8);
    let conn = SshClientConnection::connect(&cfg, store, ev_tx).await.unwrap();
    let cleanup = conn
        .exec_one_shot(&format!(
            "grep -vF '{marker}' \"$HOME/.ssh/authorized_keys\" > \"$HOME/.ssh/authorized_keys.tmp\" && \
             mv \"$HOME/.ssh/authorized_keys.tmp\" \"$HOME/.ssh/authorized_keys\" && \
             chmod 600 \"$HOME/.ssh/authorized_keys\""
        ))
        .await
        .unwrap();
    assert_eq!(cleanup.exit_code, 0);
    conn.disconnect().await.unwrap();
}

#[tokio::test]
async fn live_test_ssh_connection_reports_banner_latency_distro_and_auth_failure() {
    use netcatty_transport::ssh::test_ssh_connection;

    // The failing login is intentional. Separate the daemon so OpenSSH's per-source
    // penalty cannot throttle other tests which arrive from the same Docker gateway.
    struct ProbeDaemon(String);
    impl Drop for ProbeDaemon {
        fn drop(&mut self) {
            let _=std::process::Command::new("docker").args(["rm","-f",&self.0]).output();
        }
    }
    let image = std::env::var("NETCATTY_TEST_SSH_IMAGE")
        .unwrap_or_else(|_| "netcatty-gpui-test-host:local".into());
    let start = std::process::Command::new("docker")
        .args(["run", "-d", "--rm", "--pull", "never", "-p", "127.0.0.1::22",
               "--entrypoint", "/usr/sbin/sshd", &image, "-D", "-e"])
        .output()
        .unwrap();
    assert!(start.status.success(),"Could not start the isolated SSH probe fixture: {}",String::from_utf8_lossy(&start.stderr));
    let daemon=ProbeDaemon(String::from_utf8(start.stdout).unwrap().trim().to_owned());
    let mapping=std::process::Command::new("docker").args(["port",&daemon.0,"22/tcp"]).output().unwrap();
    assert!(mapping.status.success());
    let address=String::from_utf8(mapping.stdout).unwrap();
    let port=address.trim().rsplit(':').next().unwrap().parse::<u16>().unwrap();
    let ready=std::time::Instant::now();
    loop{
        if let Ok(mut socket)=TcpStream::connect(("127.0.0.1",port)).await {
            let mut prefix=[0;4];
            if matches!(tokio::time::timeout(Duration::from_secs(1),socket.read_exact(&mut prefix)).await,Ok(Ok(_)))&&prefix==*b"SSH-" {break;}
        }
        assert!(ready.elapsed()<Duration::from_secs(8),"SSH banner was not ready");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut ok_cfg = base_ssh_config();
    ok_cfg.port=port;
    ok_cfg.auth_method = SshAuthMethod::Password;
    ok_cfg.password = Some("netcatty-test-pw".into());

    let store = Arc::new(InMemoryHostKeyStore::new());
    let ok_report = test_ssh_connection(&ok_cfg, store.clone()).await;
    assert!(ok_report.ok, "expected ok report, got: {ok_report:?}");
    assert!(ok_report.tcp_connect_ms.is_some());
    assert!(ok_report.handshake_ms.is_some());
    assert!(ok_report.auth_ok);
    assert!(
        ok_report
            .ssh_banner
            .as_deref()
            .is_some_and(|b| b.starts_with("SSH-2.0-")),
        "expected SSH-2.0 banner, got: {:?}",
        ok_report.ssh_banner
    );
    assert_eq!(ok_report.distro.as_deref(), Some(expected_fixture_distro().as_str()));
    assert!(
        ok_report
            .remote_uname
            .as_deref()
            .is_some_and(|u| u.contains("Linux")),
        "expected Linux uname, got: {:?}",
        ok_report.remote_uname
    );

    // Wrong password should report TCP + banner OK, auth_ok = false, ok = false with error
    let mut bad_cfg = base_ssh_config();
    bad_cfg.port=port;
    bad_cfg.auth_method = SshAuthMethod::Password;
    bad_cfg.password = Some("definitely-wrong-password".into());
    let bad_report = test_ssh_connection(&bad_cfg, store).await;
    assert!(!bad_report.ok);
    assert!(!bad_report.auth_ok);
    assert!(bad_report.tcp_connect_ms.is_some());
    assert!(bad_report.error.is_some());
}

/// Minimal standards-compliant PNG encoder (RGBA8) using `flate2` for optional VNC proof export.
fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_chunk(&mut out, b"IHDR", &ihdr);

    let row_bytes = (width as usize) * 4;
    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw_scanlines.push(0); // filter type 0 (None)
        let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        raw_scanlines.extend_from_slice(row);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw_scanlines).unwrap();
    let compressed = enc.finish().unwrap();
    push_chunk(&mut out, b"IDAT", &compressed);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

#[tokio::test]
async fn live_port_forward_two_remote_listeners_share_ssh_and_stop_independently() {
    let _fixture_slot = SSH_FIXTURE_SLOTS.acquire().await.unwrap();
    let mut cfg=base_ssh_config();
    cfg.auth_method=SshAuthMethod::Key;
    cfg.keys.push(SshKeyMaterial{key_id:None,label:"Lab key".into(),private_key_pem:None,private_key_path:Some(test_lab_dir().join("id_ed25519")),certificate_openssh:None,passphrase:None});
    let transport=SshTransport::connect(cfg.clone(),Arc::new(InMemoryHostKeyStore::new())).await.unwrap();
    let conn=transport.connection();
    let forwards=SshPortForwardService::default();
    let mut allocated=Vec::new();
    for label in ["first","second"] {
        let listener=tokio::net::TcpListener::bind(("127.0.0.1",0)).await.unwrap();
        let target=listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream,_))=listener.accept().await{let _=stream.write_all(label.as_bytes()).await;}
        });
        let rule=PortForwardRule{id:label.into(),label:label.into(),kind:PortForwardKind::Remote,bind_address:"127.0.0.1".into(),local_port:0,remote_host:Some("127.0.0.1".into()),remote_port:Some(target),auto_reconnect:false};
        let (tx,_rx)=async_channel::unbounded();
        let state=forwards.start_interactive(&rule,&cfg,Some(conn.clone()),tx).await.unwrap();
        allocated.push(state.bound_port.unwrap());
    }
    async fn read_reply(conn:&SshClientConnection,port:u16)->String {
        let mut channel=conn.open_direct_tcpip("127.0.0.1",port,"127.0.0.1",0).await.unwrap().into_stream();
        let mut response=String::new();tokio::time::timeout(Duration::from_secs(4),channel.read_to_string(&mut response)).await.unwrap().unwrap();response
    }
    assert_ne!(allocated[0],allocated[1]);
    assert_eq!(read_reply(&conn,allocated[0]).await,"first");
    assert_eq!(read_reply(&conn,allocated[1]).await,"second");
    forwards.stop("first").await.unwrap();
    assert!(conn.open_direct_tcpip("127.0.0.1",allocated[0],"127.0.0.1",0).await.is_err());
    assert_eq!(read_reply(&conn,allocated[1]).await,"second");
    forwards.stop("second").await.unwrap();
    assert_eq!(transport.exec_one_shot("printf connected").await.unwrap().stdout,"connected");
    transport.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Requires an isolated local OpenSSH fixture with sudo and a protected /root"]
async fn isolated_sftp_drop_checks_privilege_on_the_remote_machine() {
    let mut cfg = base_ssh_config();
    cfg.port = std::env::var("NETCATTY_ISOLATED_SUDO_PORT").unwrap().parse().unwrap();
    let password = std::env::var("NETCATTY_ISOLATED_SUDO_PASSWORD").unwrap();
    let password_required = std::env::var("NETCATTY_ISOLATED_SUDO_MODE").unwrap() == "PASSWD";
    cfg.auth_method = SshAuthMethod::Password;
    cfg.password = Some(password.clone());
    let (events, _receiver) = async_channel::unbounded();
    let conn = Arc::new(SshClientConnection::connect(&cfg, Arc::new(InMemoryHostKeyStore::new()), events)
        .await.unwrap());
    let encoding = SftpFilenameEncoding::Auto;
    let plain = RusshSftpSession::open(conn.clone(), encoding).await.unwrap();
    let dir = format!("/root/nct-sftp-{}", uuid::Uuid::new_v4());
    assert!(plain.mkdir(&dir).await.is_err());
    if password_required {
        let wrong = RusshSftpSession::open_elevated(conn.clone(), encoding, Some("incorrect".to_owned().into())).await;
        assert!(wrong.is_err(), "the remote sudo command must reject a wrong password");
        assert!(plain.stat("/home/testuser").await.is_ok(), "the failed sudo channel must not disconnect normal SFTP");
        assert!(RusshSftpSession::open_elevated(conn.clone(), encoding, None).await.is_err());
        assert!(plain.stat("/home/testuser").await.is_ok(), "missing sudo password must not disconnect normal SFTP");
    }
    let elevated = RusshSftpSession::open_elevated(conn.clone(), encoding, password_required.then(|| password.into())).await.unwrap();
    elevated.mkdir(&dir).await.unwrap();
    let path = format!("{dir}/drop.bin");
    let bytes = Bytes::from_static(b"protected drag\0\xff\n");
    let (tx, rx) = async_channel::unbounded();
    tx.send(bytes.clone()).await.unwrap();
    drop(tx);
    assert_eq!(elevated.write_stream(&path, 0, rx, CancellationToken::new()).await.unwrap(), bytes.len() as u64);
    assert!(plain.stat(&path).await.is_err());
    let (tx, rx) = async_channel::unbounded();
    elevated.read_stream(&path, 0, tx, CancellationToken::new()).await.unwrap();
    let mut read = Vec::new();
    while let Ok(chunk) = rx.recv().await {read.extend_from_slice(&chunk);}
    assert_eq!(read, &bytes[..]);
    elevated.delete(&dir, true).await.unwrap();
    elevated.close().await.unwrap();
    plain.close().await.unwrap();
    conn.disconnect().await.unwrap();
}
