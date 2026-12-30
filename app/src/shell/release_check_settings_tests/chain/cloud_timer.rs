use super::gpui;
use crate::runtime::{
    cloud_connections::{self, Connection, SyncProviderCredentials},
    settings_runtime::SettingsRuntime,
};
use crate::shell::{sync_settings_tests::LoopbackTimer, ui_test_support::offline_window};
use crate::upgrade_startup::{begin, commit_or_exit, pending};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, exit},
    time::{Duration, Instant},
};

const CASE: &str = "NC_MAC_DAV_TIMER";

mod connections;

#[test]
fn mac_upgrade_webdav_timer() {
    if let Ok(case) = env::var(CASE) {
        return run_child(&case);
    }
    for (case, code) in [("interrupt", 22), ("failure", 23), ("healthy", 0)] {
        let tmp = tempfile::Builder::new()
            .prefix("nc-dav-")
            .tempdir()
            .unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let base = home.join("Library/Application Support");
        let state = home.join("probe");
        fs::create_dir(&state).unwrap();
        fs::create_dir_all(base.join("netcatty")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let ssh = TcpListener::bind("127.0.0.1:0").unwrap();
        ssh.set_nonblocking(true).unwrap();
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.env_clear()
            .env("NC_SSH_PORT", ssh.local_addr().unwrap().port().to_string());
        cmd.current_dir(&home)
            .env("HOME", &home)
            .env("CFFIXED_USER_HOME", &home)
            .env("TMPDIR", &home)
            .env("NO_PROXY", "*")
            .env(CASE, case)
            .env(
                "NC_DAV_PORT",
                listener.local_addr().unwrap().port().to_string(),
            )
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ]);
        {
            let mut child = cmd.spawn().unwrap();
            let start = Instant::now();
            let mut gets = 0;
            let mut attempts = 0;
            let mut posts = 0;
            loop {
                let status = child.try_wait().unwrap();
                match ssh.accept() {
                    Ok((stream, _)) => {
                        assert!(state.join("healthy").is_dir() && !home.join("revoked").exists());
                        attempts += 1;
                        drop(stream);
                        fs::write(home.join("connected"), []).unwrap();
                        continue;
                    }
                    Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock),
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut reader = BufReader::new(&stream);
                        let mut input = (&mut reader).lines();
                        let first = input.next().unwrap().unwrap();
                        if first == format!("POST /{}/mcp HTTP/1.1", child.id()) {
                            assert!(
                                state.join("healthy").is_dir()
                                    && home.join("demand").is_file()
                                    && !home.join("revoked").exists()
                            );
                            connections::respond(reader);
                            posts += 1;
                            continue;
                        }
                        assert_eq!(first, format!("GET /{}/vault HTTP/1.1", child.id()));
                        assert!(state.join("healthy").is_dir() && !home.join("revoked").exists());
                        for line in input {
                            if line.unwrap().is_empty() {
                                break;
                            }
                        }
                        gets += 1;
                        stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                        fs::write(home.join("received"), []).unwrap();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if let Some(status) = status {
                            assert_eq!(status.code(), Some(code));
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("{e}"),
                }
                if start.elapsed() > Duration::from_secs(60) {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("timer timeout");
                }
            }
            assert_eq!(gets, usize::from(code == 0));
            assert_eq!((attempts, posts), (gets, gets));
            eprintln!("{case} SSH TCP={attempts} MCP tools/list={posts} GET={gets}");
        }
    }
}

fn run_child(case: &str) {
    let home = env::current_dir().unwrap();
    assert!(
        home.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("nc-dav-")
    );
    let base = home.join("Library/Application Support");
    assert_eq!(dirs::data_dir().unwrap(), base);
    begin();
    assert!(pending());
    netcatty_transport::init_tls_crypto_provider();
    let root = base.join("netcatty");
    let port = env::var("NC_DAV_PORT").unwrap().parse::<u16>().unwrap();
    let mut peer = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let url = format!("http://127.0.0.1:{port}/{}/mcp", std::process::id());
    connections::configure(&mut peer, &url);
    let (app, shell, mut ui) = offline_window(&root);
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            connections::forward(s, cx, true);
            s.sync_runtime
                .try_lock()
                .unwrap()
                .unlock_master_key("synthetic only")
                .unwrap();
            cloud_connections::remember(
                &mut peer,
                s.vault_runtime.as_ref().unwrap(),
                "webdav",
                &SyncProviderCredentials {
                    webdav_url: format!("http://127.0.0.1:{port}"),
                    webdav_path: format!("{}/vault", std::process::id()),
                    webdav_username: "fixture".into(),
                    webdav_password: "synthetic".into(),
                    ..Default::default()
                },
                Connection::default(),
            )
            .unwrap();
            cx.set_global(LoopbackTimer);
        })
    });
    let pump = |ui: &mut gpui::VisualTestContext| {
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(Duration::from_secs(2));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(100));
        ui.run_until_parked();
    };
    pump(&mut ui);
    assert!(ui.update(|_, cx| shell.read(cx).auto_sync_prefs.is_none()));
    assert!(!netcatty_transport::external_mcp_loopback::shared().is_running());
    if case == "interrupt" {
        exit(22);
    }
    if case == "failure" {
        assert!(
            std::panic::catch_unwind(|| commit_or_exit(|| Err("closed channel".into()), || panic!(
                "commit refused"
            )))
            .is_err()
        );
        assert!(pending());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.start_saved_forwards(cx)));
        pump(&mut ui);
        assert!(!netcatty_transport::external_mcp_loopback::shared().is_running());
        exit(23);
    }
    commit_or_exit(|| fs::create_dir("probe/healthy").map_err(|e| e.to_string()), || panic!("commit"));
    let handle = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_saved_forwards(cx);
            crate::tokio_bridge::TokioRuntime::handle(cx)
        })
    });
    let start = Instant::now();
    while !home.join("received").exists() || !home.join("connected").exists() {
        pump(&mut ui);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    pump(&mut ui);
    connections::mcp(&handle, &root, url);
    fs::write(home.join("revoked"), []).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            connections::forward(s, cx, false);
            cloud_connections::disconnect(&mut peer, s.vault_runtime.as_mut().unwrap(), "webdav")
                .unwrap();
            // Force a fresh initial inspection rather than waiting out the 403 backoff.
            s.sync_runtime.try_lock().unwrap().schedule = Default::default();
            s.auto_sync_prefs = None;
        })
    });
    assert!(cloud_connections::list(&SettingsRuntime::open_in_dir(root).unwrap()).is_empty());
    pump(&mut ui);
    assert!(ui.update(|_, cx| shell.read(cx).auto_sync_prefs.is_some()));
}
