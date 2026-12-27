use super::*;
use crate::runtime::app_update;
#[cfg(target_os = "macos")]
use netcatty_domain::release_check as release;
use sha2::{Digest, Sha256};
use std::fs;
#[cfg(target_os = "macos")]
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

#[cfg(target_os = "macos")]
#[path = "../../upgrade_macos.rs"]
mod transaction;

#[cfg(target_os = "macos")]
mod cloud_timer;

pub(super) fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        app_update::register_installer(|path, version, digest| {
            if version == "2.0.0" {
                assert_eq!(digest, format!("{:x}", Sha256::digest(b"candidate")));
                assert_eq!(fs::read(path).unwrap(), b"candidate");
            }
            fs::write(path.with_extension("prepared"), b"prepared").unwrap();
            let marker = path.with_extension("authorized");
            Ok(Box::new(move || {
                fs::write(marker, b"once").map_err(|e| e.to_string())
            }))
        })
    });
}

#[cfg(target_os = "linux")]
#[::core::prelude::v1::test]
fn linux_loopback_update_download_and_installer_handoff_chain() {
    register();
    netcatty_transport::init_tls_crypto_provider();
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let runtime = main.update(|_, cx| crate::tokio_bridge::TokioRuntime::handle(cx));
    let (addr, server) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for body in [
                b"cut".as_slice(),
                b"short",
                b"tampered!",
                b"candidate",
                b"candidate",
            ] {
                let (socket, _) = listener.accept().await.unwrap();
                let mut stream = tokio::io::BufReader::new(socket);
                let mut request = String::new();
                stream.read_line(&mut request).await.unwrap();
                assert_eq!(request, "GET /package HTTP/1.1\r\n");
                while !request.ends_with("\r\n\r\n") {
                    assert!(stream.read_line(&mut request).await.unwrap() > 0);
                }
                let len = if body == b"cut" { 9 } else { body.len() };
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {len}\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                stream.write_all(body).await.unwrap();
            }
        });
        (addr, server)
    });
    let asset = netcatty_domain::release_check::UpdateAsset {
        name: "Netcatty-GPUI-2.0.0-candidate.zip".into(),
        size: 9,
        sha256: format!("{:x}", Sha256::digest(b"candidate")),
        url: "https://github.com/binaricat/Netcatty/releases/download/v2.0.0/Netcatty-GPUI-2.0.0-candidate.zip".into(),
    };
    let release = netcatty_domain::release_check::parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
    let loopback = app_update::Loopback(addr, asset.clone(), release);

    // 1. Cut, short, and tampered loopback responses must fail without staging a file.
    let stage_dir = tempfile::tempdir().unwrap();
    for attempt in 0..3 {
        let dest = stage_dir.path().join(format!("attempt-{attempt}.zip"));
        assert!(runtime
            .block_on(loopback.download(
                asset.url.clone(),
                dest.clone(),
                asset.size,
                Some(asset.sha256.clone()),
            ))
            .is_err());
        assert!(!dest.exists());
    }

    // 2. Open Settings window and drive auth-failure discard -> fresh download -> confirmed handoff.
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    let messages = ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.active_tab = SettingsTab::System;
            cx.notify();
        });
        w.render_frame(cx);
        crate::chrome::i18n::Messages::current(cx)
    });

    for attempt in 0..2 {
        let path = stage_dir.path().join(format!("verified-{attempt}.zip"));
        runtime
            .block_on(loopback.download(
                asset.url.clone(),
                path.clone(),
                asset.size,
                Some(asset.sha256.clone()),
            ))
            .unwrap();
        assert!(app_update::verify_package(&path, &asset));
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.state.update_download = Default::default();
                v.state.update_download.update_available("2.0.0");
                v.state.update_download.downloaded();
                v.state.update_asset = Some(asset.clone());
                v.state.update_package = Some(path.clone());
                cx.notify();
            });
            w.render_frame(cx);
        });
        let prepared = path.with_extension("prepared");
        let authorized = path.with_extension("authorized");
        scroll_click(&mut ui, "sys-install-update");
        assert!(app.has_pending_prompt() && !prepared.exists() && !authorized.exists());
        if attempt == 0 {
            fs::create_dir(&authorized).unwrap();
        }
        app.simulate_prompt_answer(messages.text("settings.update.restartNow"));
        ui.run_until_parked();
        assert!(prepared.is_file());
        if attempt == 0 {
            fs::remove_dir(&authorized).unwrap();
            view.read_with(&ui, |v, _| {
                assert_eq!(v.state.update_download.phase, UpdatePhase::Error);
                assert!(v.state.update_package.is_none() && !v.state.update_download.installing);
            });
        } else {
            assert_eq!(fs::read(&authorized).unwrap(), b"once");
            fs::remove_file(&authorized).unwrap();
        }
        fs::remove_file(&prepared).unwrap();
        fs::remove_file(&path).unwrap();
    }
    runtime.block_on(server).unwrap();
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn signed_loopback_update_chain() {
    register();
    netcatty_transport::init_tls_crypto_provider();
    for automatic in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut main) = window(dir.path());
        let runtime = main.update(|_, cx| crate::tokio_bridge::TokioRuntime::handle(cx));
        let (raw, source, server) = runtime.block_on(serve());
        let (settings, view) = main.update(|w, cx| {
            cx.set_global(source);
            shell.update(cx, |s, cx| {
                if automatic {
                    assert!(s.apply_startup_release_check("1.0.0", Some(raw), cx));
                }
                s.open_settings(w, cx);
            });
            let settings = shell.read(cx).settings_window(cx).unwrap();
            let view = settings
                .update(cx, |root, _, cx| {
                    root.downcast::<gpui_kit::base::Root>()
                        .unwrap()
                        .read(cx)
                        .view()
                        .clone()
                        .downcast::<SettingsWindowView>()
                        .unwrap()
                })
                .unwrap();
            (settings, view)
        });
        let mut ui = VisualTestContext::from_window(settings, &app);
        let messages = ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.active_tab = SettingsTab::System;
                v.state.auto_update_enabled = automatic;
                cx.notify();
            });
            w.render_frame(cx);
            crate::chrome::i18n::Messages::current(cx)
        });
        scroll_click(&mut ui, "sys-check-update");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while view.read_with(&ui, |v, _| {
            v.state.update_download.phase == UpdatePhase::Checking
        }) {
            assert!(std::time::Instant::now() < deadline);
            ui.run_until_parked();
            std::thread::yield_now();
        }
        ui.update(|w, cx| w.render_frame(cx));
        if !automatic {
            assert_eq!(
                view.read_with(&ui, |v, _| v.state.update_download.phase),
                UpdatePhase::Available
            );
        }
        let mut previous = None;
        for attempt in 0..5 {
            if !automatic || attempt > 0 {
                scroll_click(&mut ui, "sys-download-update");
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                ui.run_until_parked();
                if view.read_with(&ui, |v, _| {
                    v.state.update_download.phase != UpdatePhase::Downloading
                }) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            ui.update(|w, cx| w.render_frame(cx));
            let (phase, path) = view.read_with(&ui, |v, _| {
                (
                    v.state.update_download.phase,
                    v.state.update_package.clone(),
                )
            });
            if attempt < 3 {
                assert_eq!(phase, UpdatePhase::Error);
                assert!(path.is_none() && !app.has_pending_prompt());
                assert!(ui.debug_bounds("sys-install-update").is_none());
                continue;
            }
            assert_eq!(phase, UpdatePhase::Ready);
            let path = path.unwrap();
            assert_ne!(previous.as_ref(), Some(&path));
            let prepared = path.with_extension("prepared");
            let authorized = path.with_extension("authorized");
            scroll_click(&mut ui, "sys-install-update");
            assert!(app.has_pending_prompt() && !prepared.exists() && !authorized.exists());
            if attempt == 3 {
                fs::create_dir(&authorized).unwrap();
            }
            app.simulate_prompt_answer(messages.text("settings.update.restartNow"));
            ui.run_until_parked();
            assert!(prepared.is_file());
            if attempt == 3 {
                fs::remove_dir(&authorized).unwrap();
                view.read_with(&ui, |v, _| {
                    assert_eq!(v.state.update_download.phase, UpdatePhase::Error);
                    assert!(
                        v.state.update_package.is_none() && !v.state.update_download.installing
                    );
                });
                ui.update(|w, cx| w.render_frame(cx));
            } else {
                assert_eq!(fs::read(&authorized).unwrap(), b"once");
                relaunch(automatic);
                fs::remove_file(authorized).unwrap();
            }
            fs::remove_file(prepared).unwrap();
            fs::remove_file(&path).unwrap();
            previous = Some(path);
        }
        runtime.block_on(server).unwrap();
    }
}

#[cfg(target_os = "macos")]
async fn serve() -> (String, app_update::Loopback, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let arch = std::env::consts::ARCH;
    let suffix = if arch == "aarch64" { "arm64" } else { "x64" };
    let name = format!("Netcatty-GPUI-2.0.0-macos-{suffix}.zip");
    let manifest = serde_json::json!({"schema":1,"product":"com.netcatty.app","channel":"stable",
        "version":"2.0.0","tag":"v2.0.0","assets":[{"name":name,"os":"macos","arch":arch,
        "url":format!("https://github.com/binaricat/Netcatty/releases/download/v2.0.0/{name}"),
        "size":9,"sha256":format!("{:x}",Sha256::digest(b"candidate"))}]})
    .to_string()
    .into_bytes();
    let (sig, verify) = release::fixture::signed_manifest(&manifest);
    let server = tokio::spawn(async move {
        for (route, body) in [
            ("check", br#"{"tag_name":"v2.0.0"}"#.to_vec()),
            ("manifest", manifest),
            ("sig", sig),
            ("package", b"cut".to_vec()),
            ("package", b"short".to_vec()),
            ("package", b"tampered!".to_vec()),
            ("package", b"candidate".to_vec()),
            ("package", b"candidate".to_vec()),
        ] {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = tokio::io::BufReader::new(socket);
            let mut request = String::new();
            stream.read_line(&mut request).await.unwrap();
            assert_eq!(request, format!("GET /{route} HTTP/1.1\r\n"));
            while !request.ends_with("\r\n\r\n") {
                assert!(stream.read_line(&mut request).await.unwrap() > 0);
            }
            let len = if body == b"cut" { 9 } else { body.len() };
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {len}\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            stream.write_all(&body).await.unwrap();
        }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let raw = String::from_utf8(
        app_update::read(&client, &format!("http://{addr}/check"), 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let info = release::parse_github_release(&raw).unwrap();
    let bytes = app_update::read(&client, &format!("http://{addr}/manifest"), 65536)
        .await
        .unwrap();
    let mut signature = app_update::read(&client, &format!("http://{addr}/sig"), 64)
        .await
        .unwrap();
    signature[0] ^= 1;
    assert!(verify(&info, &bytes, &signature).is_none());
    signature[0] ^= 1;
    let verified = verify(&info, &bytes, &signature).unwrap();
    let asset = release::select_update_asset(&verified, "macos", arch).unwrap();
    (raw, app_update::Loopback(addr, asset, verified), server)
}

#[cfg(target_os = "macos")]
fn relaunch(healthy: bool) {
    let home = tempfile::tempdir().unwrap();
    let base = home.path().join("Library/Application Support");
    for name in ["netcatty", "netcatty-gpui"] {
        for prefix in ["", ".netcatty-upgrade/prepared"] {
            let dir = base.join(prefix).join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("data"), name).unwrap();
        }
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .env("HOME", home.path())
        .env("TMPDIR", home.path().parent().unwrap())
        .current_dir(home.path())
        .env("NC_CHAIN_CHILD", if healthy { "commit" } else { "fail" })
        .args([
            "--exact",
            "shell::release_check_settings_tests::chain::isolated_chain_child",
            "--ignored",
        ])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(if healthy { 0 } else { 13 }));
    let mut replaced = false;
    transaction::after_exit(&base, || {
        replaced = true;
        Ok(())
    })
    .unwrap();
    assert_eq!(replaced, !healthy);
    for name in ["netcatty", "netcatty-gpui"] {
        assert_eq!(
            fs::read_to_string(base.join(name).join("data")).unwrap(),
            if healthy { "after commit" } else { name }
        );
    }
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "child of signed_loopback_update_chain"]
fn isolated_chain_child() {
    let Ok(mode) = std::env::var("NC_CHAIN_CHILD") else {
        return;
    };
    let home = std::env::current_dir().unwrap();
    assert_eq!(
        home.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    let base = home.join("Library/Application Support");
    assert_eq!(dirs::data_dir().unwrap().canonicalize().unwrap(), base);
    transaction::recover_before_open().unwrap();
    assert!(transaction::is_pending().unwrap());
    for name in ["netcatty", "netcatty-gpui"] {
        fs::write(base.join(name).join("data"), "uncommitted").unwrap();
    }
    if mode == "fail" {
        std::process::exit(13);
    }
    transaction::commit_healthy().unwrap();
    for name in ["netcatty", "netcatty-gpui"] {
        fs::write(base.join(name).join("data"), "after commit").unwrap();
    }
}
