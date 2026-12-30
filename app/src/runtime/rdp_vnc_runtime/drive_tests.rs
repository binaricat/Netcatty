use super::*;
use netcatty_transport::{
    remote_desktop::rdpdr_jail::session::DriveProfile, types::RdpSecurityMode,
};
use tokio::time::{timeout, Duration};

#[test]
#[ignore = "requires the disposable xrdp test server on loopback"]
fn real_xrdp_remembers_only_selected_folder_across_connections() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let folder = root.join("empty");
    std::fs::create_dir(&folder).unwrap();
    let guest = std::env::var_os("NETCATTY_RDP_DRIVE_FIXTURE").map(std::path::PathBuf::from);
    if guest.is_some() {
        let source = folder.join("source.txt");
        std::fs::write(&source, b"local fixture").unwrap();
        std::fs::File::options()
            .write(true)
            .open(source)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
    }
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        for attempt in 0..2 {
            let mut cfg = RdpConfig {
                hostname: "127.0.0.1".into(),
                port: std::env::var("NETCATTY_RDP_TEST_PORT")
                    .unwrap()
                    .parse()
                    .unwrap(),
                username: std::env::var("NETCATTY_RDP_TEST_USER").unwrap(),
                password: Some(std::env::var("NETCATTY_RDP_TEST_PASSWORD").unwrap()),
                security: RdpSecurityMode::Tls,
                width: 800,
                height: 600,
                negotiate_drives: attempt == 0,
                audio_enabled: false,
                ..Default::default()
            };
            let profile = DriveProfile::for_host(&root, "fixture", &cfg.hostname, &cfg).unwrap();
            assert_eq!(profile.has_saved(), attempt == 1);
            cfg.drive_profile = Some(profile.clone());
            let (tx, rx) = async_channel::unbounded();
            let prompts = tokio::spawn(async move {
                while let Ok(event) = rx.recv().await {
                    if let RemoteDesktopEvent::CertificatePrompt { respond, .. } = event {
                        respond.send(true).await.unwrap();
                    }
                }
            });
            let session = timeout(
                Duration::from_secs(30),
                RdpSession::connect_over(cfg, tx, DesktopRoute::Direct),
            )
            .await
            .unwrap()
            .unwrap();
            let events = session.events();
            timeout(Duration::from_secs(20), async {
                while !matches!(events.recv().await.unwrap(), RemoteDesktopEvent::Frame(_)) {}
            })
            .await
            .unwrap();
            let drives = session.drive_control().expect("RDPDR negotiated");
            if attempt == 0 {
                assert!(drives.folders().is_empty());
                let id = drives.grant(&folder, true).unwrap();
                drives.remember(id, true).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            let rows = drives.folders();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].path, folder);
            assert!(rows[0].read_only);
            assert_eq!(rows[0].remembered, Some(true));
            if let Some(fixture) = &guest {
                guest_probe(fixture, "drive-ro").await;
                assert!(!folder.join("denied.txt").exists());
                assert_eq!(
                    std::fs::read(folder.join("source.txt")).unwrap(),
                    b"local fixture"
                );
            }
            if attempt == 1 {
                if let Some(fixture) = &guest {
                    drives.set_read_only(rows[0].id, false).unwrap();
                    guest_probe(fixture, "drive-rw").await;
                    assert_eq!(
                        std::fs::metadata(folder.join("reply.txt"))
                            .unwrap()
                            .modified()
                            .unwrap(),
                        std::time::UNIX_EPOCH + Duration::from_secs(1_702_000_000)
                    );
                    assert_eq!(
                        std::fs::read(folder.join("reply.txt")).unwrap(),
                        b"guest FIXTURE"
                    );
                }
                let revoke = || drives.remove(drives.folders()[0].id).unwrap();
                if let Some(fixture) = &guest {
                    timeout(Duration::from_secs(25), verify_revoke(fixture, revoke))
                        .await
                        .expect("revocation timed out");
                } else {
                    revoke();
                }
                assert!(!profile.has_saved());
            }
            session.close().await.unwrap();
            prompts.abort();
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// The isolated guest's forced command can probe only its own synthetic
/// thinclient_drives mount. No local user folders or SSH config are used.
fn guest_command(fixture: &std::path::Path, action: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("ssh");
    command
        .args([
            "-F",
            "/dev/null",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "IdentityAgent=none",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=4",
            "-o",
        ])
        .arg(format!(
            "UserKnownHostsFile={}",
            fixture.join("known_hosts").display()
        ))
        .arg("-i")
        .arg(fixture.join("bootstrap"))
        .args(["-p", "22222", "rdpfixture@127.0.0.1", action])
        .kill_on_drop(true);
    command
}

async fn verify_revoke(fixture: &std::path::Path, revoke: impl FnOnce()) {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut child = guest_command(fixture, "drive-hold")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(
        lines.next_line().await.unwrap().as_deref(),
        Some("held-direct")
    );
    revoke();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"check\n")
        .await
        .unwrap();
    assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("revoked"));
    assert!(child.wait().await.unwrap().success());
    eprintln!("xrdp guest verified held and fresh reads fail after removal");
}

async fn guest_probe(fixture: &std::path::Path, action: &str) {
    let result = timeout(
        Duration::from_secs(24),
        guest_command(fixture, action).output(),
    )
    .await
    .expect("guest drive timeout")
    .unwrap();
    assert!(
        result.status.success(),
        "{action}: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    eprintln!("xrdp guest verified {action}");
}
