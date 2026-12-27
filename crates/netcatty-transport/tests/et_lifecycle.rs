#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use netcatty_transport::roaming::{reap_inactive_et_sessions, start_et_with_timeout};
use netcatty_transport::ssh::{InMemoryHostKeyStore, SshClientConnection};
use netcatty_transport::traits::TerminalTransport;
use netcatty_transport::types::{
    EtConfig, HostKeyPolicy, SshAuthMethod, SshConnectConfig, TransportError, TransportEvent,
};
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::server;

struct DummySshServer;

impl server::Handler for DummySshServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
}

async fn connect_loopback_ssh() -> (u16, SshClientConnection) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut srv_cfg = server::Config::default();
    srv_cfg.keys.push(Ed25519Keypair::from_seed(&[11u8; 32]).into());
    let srv_cfg = Arc::new(srv_cfg);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cfg = Arc::clone(&srv_cfg);
            tokio::spawn(async move {
                let _ = server::run_stream(cfg, stream, DummySshServer).await;
            });
        }
    });
    let ssh_cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let conn = SshClientConnection::connect(
        &ssh_cfg,
        Arc::new(InMemoryHostKeyStore::new()),
        async_channel::bounded(16).0,
    )
    .await
    .unwrap();
    (port, conn)
}

fn write_fake_et(dir: &Path, pid_file: &Path, mode: &str) -> PathBuf {
    let tag = pid_file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("default");
    let script = dir.join(format!("fake-et-{mode}-{tag}.py"));
    let body = format!(
        r#"#!/usr/bin/env python3
import os, sys, time, tty, subprocess, select

mode = {mode:?}
pid_file = {pid_file:?}

logdir = None
args = sys.argv[1:]
for i, a in enumerate(args):
    if a == "--logdir" and i + 1 < len(args):
        logdir = args[i + 1]

if mode == "forwarding":
    expected = os.path.join(os.path.dirname(pid_file), "forwarding tester.sock")
    index = args.index("--ssh-socket")
    assert args[index - 1:index + 2] == ["-f", "--ssh-socket", expected]
    assert args.count("-f") == 1 and args.count("--ssh-socket") == 1
    with open(os.path.join(logdir, "ssh_config")) as config:
        block = config.read()
        assert "  IdentityAgent none" in block and expected not in block
    mode = "raw_ready"
grandchild = None
if mode in ("raw_ready", "hang_with_grandchild"):
    grandchild = subprocess.Popen(["sleep", "60"])

with open(pid_file, "w") as f:
    f.write(f"{{os.getpid()}} {{grandchild.pid if grandchild else 0}}\n")
    f.flush()

if mode == "raw_ready":
    time.sleep(0.15)
    tty.setraw(0)
    os.write(1, b"ET7-READY\r\n")
    while True:
        r, _, _ = select.select([0], [], [], 0.2)
        if r:
            data = os.read(0, 1024)
            if not data:
                break
            os.write(1, b"ECHO:" + data)
elif mode == "hang_with_grandchild":
    time.sleep(60)
elif mode == "crash_early":
    if logdir:
        with open(os.path.join(logdir, "etclient-stderr-1.log"), "w") as f:
            f.write("Could not make initial connection\n")
    sys.exit(1)
"#,
        mode = mode,
        pid_file = pid_file.display().to_string(),
    );
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn read_pids(pid_file: &Path) -> (i32, i32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(text) = std::fs::read_to_string(pid_file) {
            let mut parts = text.split_whitespace();
            if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                if let (Ok(p1), Ok(p2)) = (a.parse::<i32>(), b.parse::<i32>()) {
                    return (p1, p2);
                }
            }
        }
        assert!(Instant::now() < deadline, "timed out waiting for fake et pid file");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_dead_and_reaped(pid: i32) {
    if pid <= 0 {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let rc = unsafe { libc::kill(pid, 0) };
        let err = std::io::Error::last_os_error().raw_os_error();
        let proc_exists = Path::new(&format!("/proc/{pid}/stat")).exists();
        if rc == -1 && err == Some(libc::ESRCH) && !proc_exists {
            return;
        }
        if Instant::now() >= deadline {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            panic!("pid {pid} still alive or zombie (rc={rc}, err={err:?}, stat={stat:?})");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn base_configs(port: u16, binary: &Path) -> (EtConfig, SshConnectConfig) {
    let ssh = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let et = EtConfig {
        session_id: "et-lifecycle-test".into(),
        hostname: "127.0.0.1".into(),
        ssh_port: Some(port),
        et_port: 2022,
        jump_et_port: None,
        username: "tester".into(),
        et_binary: Some(binary.display().to_string()),
        extra_args: Vec::new(),
        cols: 80,
        rows: 24,
        ssh: Some(Box::new(ssh.clone())),
    };
    (et, ssh)
}

#[tokio::test]
async fn et7_cold_start_readiness_via_raw_pty_on_unix() {
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("pids.txt");
    let fake_et = write_fake_et(tmp.path(), &pid_file, "raw_ready");
    let (port, conn) = connect_loopback_ssh().await;
    let (et_cfg, ssh_cfg) = base_configs(port, &fake_et);
    let (tx, _rx) = async_channel::bounded(16);

    let start = Instant::now();
    let (pty, cred_dir) = start_et_with_timeout(&et_cfg, &ssh_cfg, &conn, &tx, Duration::from_secs(5))
        .await
        .expect("ET 7 raw-PTY readiness must succeed promptly on Linux");
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "raw-PTY readiness took too long: {:?}",
        start.elapsed()
    );
    let cred_path = cred_dir.path().to_path_buf();
    assert!(cred_path.exists());
    let (et_pid, grandchild_pid) = read_pids(&pid_file);

    let events = pty.events();
    let mut output = String::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !output.contains("ET7-READY") && Instant::now() < deadline {
        if let Ok(Ok(TransportEvent::Output(bytes))) =
            tokio::time::timeout(Duration::from_millis(200), events.recv()).await
        {
            output.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    assert!(output.contains("ET7-READY"), "output={output:?}");

    pty.write(Bytes::from_static(b"ping\n")).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !output.contains("ECHO:ping") && Instant::now() < deadline {
        if let Ok(Ok(TransportEvent::Output(bytes))) =
            tokio::time::timeout(Duration::from_millis(200), events.recv()).await
        {
            output.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    assert!(output.contains("ECHO:ping"), "output={output:?}");

    pty.close().await.unwrap();
    drop(pty);
    drop(cred_dir);
    assert_dead_and_reaped(et_pid);
    assert_dead_and_reaped(grandchild_pid);
    assert!(!cred_path.exists());
}

#[tokio::test]
async fn et7_first_connect_timeout_kills_and_reaps_process_group() {
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("pids-timeout.txt");
    let fake_et = write_fake_et(tmp.path(), &pid_file, "hang_with_grandchild");
    let (port, conn) = connect_loopback_ssh().await;
    let (et_cfg, ssh_cfg) = base_configs(port, &fake_et);
    let (tx, _rx) = async_channel::bounded(16);

    let start = Instant::now();
    let err = match start_et_with_timeout(&et_cfg, &ssh_cfg, &conn, &tx, Duration::from_millis(800)).await {
        Ok(_) => panic!("expected first-connect timeout"),
        Err(err) => err,
    };
    assert!(
        matches!(err, TransportError::Timeout(_)),
        "expected Timeout, got {err:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    let (et_pid, grandchild_pid) = read_pids(&pid_file);
    assert_dead_and_reaped(et_pid);
    assert_dead_and_reaped(grandchild_pid);
}

#[tokio::test]
async fn et7_abnormal_exit_reports_diagnostic_and_cleans_up() {
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("pids-crash.txt");
    let fake_et = write_fake_et(tmp.path(), &pid_file, "crash_early");
    let (port, conn) = connect_loopback_ssh().await;
    let (et_cfg, ssh_cfg) = base_configs(port, &fake_et);
    let (tx, _rx) = async_channel::bounded(16);

    let err = match start_et_with_timeout(&et_cfg, &ssh_cfg, &conn, &tx, Duration::from_secs(5)).await {
        Ok(_) => panic!("expected abnormal exit error"),
        Err(err) => err,
    };
    let msg = err.to_string();
    assert!(
        msg.contains("the ET server handshake failed") && msg.contains("exit Some(1)"),
        "unexpected diagnostic: {msg}"
    );
    let (et_pid, _) = read_pids(&pid_file);
    assert_dead_and_reaped(et_pid);
}

#[tokio::test]
async fn et7_reconnect_and_stale_lease_reap() {
    use std::os::unix::fs::MetadataExt;

    let tmp = tempfile::tempdir().unwrap();
    let pid_file_1 = tmp.path().join("pids-1.txt");
    let pid_file_2 = tmp.path().join("pids-2.txt");
    let fake_et_1 = write_fake_et(tmp.path(), &pid_file_1, "raw_ready");
    let fake_et_2 = write_fake_et(tmp.path(), &pid_file_2, "raw_ready");
    let (port, conn) = connect_loopback_ssh().await;
    let (tx, _rx) = async_channel::bounded(16);

    let (et_cfg_1, ssh_cfg_1) = base_configs(port, &fake_et_1);
    let (pty1, dir1) = start_et_with_timeout(&et_cfg_1, &ssh_cfg_1, &conn, &tx, Duration::from_secs(5))
        .await
        .unwrap();
    let (pid1, gc1) = read_pids(&pid_file_1);
    pty1.close().await.unwrap();
    drop((pty1, dir1));
    assert_dead_and_reaped(pid1);
    assert_dead_and_reaped(gc1);

    let (et_cfg_2, ssh_cfg_2) = base_configs(port, &fake_et_2);
    let (pty2, dir2) = start_et_with_timeout(&et_cfg_2, &ssh_cfg_2, &conn, &tx, Duration::from_secs(5))
        .await
        .unwrap();
    let (pid2, gc2) = read_pids(&pid_file_2);
    assert_ne!(pid1, pid2);
    pty2.close().await.unwrap();
    drop((pty2, dir2));
    assert_dead_and_reaped(pid2);
    assert_dead_and_reaped(gc2);

    // Simulate a crashed process leaving behind an unlocked leased et-nc-v1-* credential dir.
    let root = netcatty_transport::local_pty::netcatty_temp_dir();
    std::fs::create_dir_all(&root).unwrap();
    let stale_dir = tempfile::Builder::new()
        .prefix("et-nc-v1-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(&root)
        .unwrap()
        .keep();
    let cfg_path = stale_dir.join("ssh_config");
    std::fs::write(&cfg_path, b"Host dummy\n").unwrap();
    let dir_meta = std::fs::metadata(&stale_dir).unwrap();
    let cfg_meta = std::fs::metadata(&cfg_path).unwrap();
    let manifest = serde_json::to_string(&(
        dir_meta.dev(),
        dir_meta.ino(),
        vec![("ssh_config", cfg_meta.ino())],
    ))
    .unwrap();
    let owner_path = stale_dir.join(".owner");
    std::fs::write(&owner_path, manifest.as_bytes()).unwrap();
    std::fs::set_permissions(&owner_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(stale_dir.exists());
    reap_inactive_et_sessions();
    assert!(!stale_dir.exists(), "stale et-nc-v1-* dir must be reaped on Linux");
}

#[tokio::test]
async fn et_passes_forwarding_socket_as_one_argument_without_enabling_login_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let _agent = tokio::net::UnixListener::bind(tmp.path().join("forwarding tester.sock")).unwrap();
    let pid_file = tmp.path().join("forwarding-pids.txt");
    let fake_et = write_fake_et(tmp.path(), &pid_file, "forwarding");
    let (port, conn) = connect_loopback_ssh().await;
    let (et_cfg, mut ssh) = base_configs(port, &fake_et);
    ssh.agent_forwarding = true;
    ssh.identity_agent = Some(tmp.path().join("forwarding %r.sock").display().to_string());
    let (tx, _rx) = async_channel::bounded(16);
    let (pty, _credentials) =
        start_et_with_timeout(&et_cfg, &ssh, &conn, &tx, Duration::from_secs(5))
            .await
            .unwrap();
    let pids = read_pids(&pid_file);
    pty.close().await.unwrap();
    drop(pty);
    assert_dead_and_reaped(pids.0);
    assert_dead_and_reaped(pids.1);
    let _ = conn.disconnect().await;
}
