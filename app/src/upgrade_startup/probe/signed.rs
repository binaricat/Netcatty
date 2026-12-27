//! Only the isolated window child owns the ephemeral key and recording installer.
use super::*;
use crate::runtime::app_update::{self, Loopback};
use netcatty_domain::release_check::{self as release, ReleaseInfo};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicUsize, Ordering};

static SOURCE: OnceLock<Loopback> = OnceLock::new();
static CHECKS: AtomicUsize = AtomicUsize::new(0);
const PACKAGE: &[u8] = b"candidate";

pub(super) fn restarted() -> bool {
    signed_run() && env::var_os("NC_PROBE_RETRY").is_some()
}

pub(crate) fn enabled() -> bool {
    active() && signed_run()
}

pub(crate) fn source() -> Option<Loopback> {
    SOURCE.get().cloned()
}

pub(super) fn register() {
    app_update::register_installer(|path, version, digest| {
        assert!(enabled());
        assert_eq!(
            path.parent().unwrap().canonicalize().unwrap(),
            env::temp_dir().canonicalize().unwrap()
        );
        assert_eq!(version, "2.0.0");
        assert_eq!(digest, format!("{:x}", Sha256::digest(PACKAGE)));
        assert_eq!(fs::read(path).unwrap(), PACKAGE);
        event("prepare");
        Ok(Box::new(|| {
            event("authorize");
            println!("recorded verified handoff; no package execution");
            Ok(())
        }))
    });
}

pub(crate) async fn authenticate(info: &ReleaseInfo, current: &str) -> Option<ReleaseInfo> {
    assert!(enabled());
    assert_eq!(current, "1.0.0");
    let attempt = CHECKS.fetch_add(1, Ordering::SeqCst) + usize::from(restarted());
    assert!(attempt < 2);
    let arch = env::consts::ARCH;
    let suffix = if arch == "aarch64" { "arm64" } else { "x64" };
    let name = format!("Netcatty-GPUI-2.0.0-macos-{suffix}.zip");
    let manifest = serde_json::json!({"schema":1,"product":"com.netcatty.app","channel":"stable",
        "version":"2.0.0","tag":"v2.0.0","assets":[{"name":name,"os":"macos","arch":arch,
        "url":format!("https://github.com/binaricat/Netcatty/releases/download/v2.0.0/{name}"),
        "size":PACKAGE.len(),"sha256":format!("{:x}",Sha256::digest(PACKAGE))}]})
    .to_string()
    .into_bytes();
    let (mut sig, verify) = release::fixture::signed_manifest(&manifest);
    if attempt == 0 {
        sig[0] ^= 1;
    }
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut replies = vec![("manifest", manifest), ("sig", sig)];
        if restarted() {
            replies.push(("package", PACKAGE.to_vec()));
        } else if attempt == 1 {
            if interrupted_run() {
                replies.push(("package", b"cut".to_vec()));
            }
            replies.extend([
                ("package", b"tampered!".to_vec()),
                ("package", PACKAGE.to_vec()),
            ]);
        }
        for (route, bytes) in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
            assert_eq!(lines.next().unwrap(), format!("GET /{route} HTTP/1.1"));
            assert!(lines.any(|line| line.is_empty()));
            println!("GET /{route} bytes={}", bytes.len());
            if route == "package" {
                event(if bytes == b"cut" {
                    "interrupted"
                } else if bytes == PACKAGE {
                    "intact"
                } else {
                    "corrupt"
                });
            }
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                if route == "package" {
                    PACKAGE.len()
                } else {
                    bytes.len()
                }
            )
            .unwrap();
            socket.write_all(&bytes).unwrap();
        }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap();
    let body = app_update::read(&client, &format!("http://{addr}/manifest"), 65536).await?;
    let signature = app_update::read(&client, &format!("http://{addr}/sig"), 64).await?;
    let result = verify(info, &body, &signature);
    if result.is_none() {
        event("bad-signature");
    }
    let verified = result?;
    event("verified-signature");
    let asset = release::select_update_asset(&verified, "macos", arch)?;
    assert!(SOURCE.set(Loopback(addr, asset, verified.clone())).is_ok());
    Some(verified)
}

pub(super) async fn retry(settings: AnyWindowHandle, cx: &mut AsyncApp) {
    use release::UpdatePhase::{Available, Error, Ready};
    let steps = [
        ("bad-signature", Available, "sys-check-update"),
        ("verified-signature", Available, "sys-download-update"),
        ("interrupted", Error, "sys-download-update"),
        ("corrupt", Error, "sys-download-update"),
        ("intact", Ready, "sys-install-update"),
    ];
    let mut staged = None;
    for (marker, phase, id) in steps {
        if !interrupted_run() && marker == "interrupted" {
            continue;
        }
        if restarted() && !matches!(marker, "verified-signature" | "intact") {
            continue;
        }
        let events = fs::read_to_string(BASE.get().unwrap().join("events")).unwrap();
        assert!(!events.contains("prepare true") && !events.contains("authorize true"));
        assert!(events.contains(marker));
        settings
            .update(cx, |root, w, cx| {
                let root = root.downcast::<gpui_kit::base::Root>().unwrap();
                let view = root
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap();
                let state = &view.read(cx).state;
                assert_eq!(state.update_download.phase, phase);
                assert_eq!(state.update_asset.is_some(), marker != "bad-signature");
                staged = state.update_package.clone();
                assert_eq!(staged.is_some(), phase == Ready);
                if phase == Error {
                    let error = if marker == "interrupted" {
                        "interrupted"
                    } else {
                        "invalid package"
                    };
                    assert_eq!(state.update_download.error.as_deref(), Some(error));
                    assert_no_downloads();
                }
                println!(
                    "step={marker} phase={:?} staged={} handoffs=0",
                    state.update_download.phase,
                    state.update_package.is_some()
                );
                assert!(w.is_visible());
                if marker == "bad-signature" {
                    assert!(w.try_find("sys-download-update").is_none());
                }
                if phase != Ready {
                    assert!(w.try_find("sys-install-update").is_none());
                }
                control(w, cx, id, true);
            })
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(1100))
            .await;
    }
    if !interrupted_run() {
        println!("AX {} confirm", process::id());
        return;
    }
    if restarted() {
        println!("AX {} repeat-confirm", process::id());
        return;
    }
    let path = staged.unwrap();
    assert_eq!(fs::read(&path).unwrap(), PACKAGE);
    fs::write(&path, b"tampered!").unwrap();
    println!("AX {} confirm", process::id());
    cx.background_executor().timer(Duration::from_secs(2)).await;
    settings
        .update(cx, |root, w, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().unwrap();
            let view = root
                .read(cx)
                .view()
                .clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>()
                .unwrap();
            let state = &view.read(cx).state;
            assert_eq!(state.update_download.phase, Error);
            assert!(state.update_package.is_none() && !state.update_download.installing);
            assert!(w.try_find("sys-install-update").is_none());
            assert!(w.find("sys-download-update").visible());
        })
        .unwrap();
    println!("damaged cache rejected; file remains={}", path.exists());
    assert_no_downloads();
    event("cache-rejected");
}

fn assert_no_downloads() {
    assert!(
        !fs::read_dir(env::temp_dir()).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("netcatty-download-")),
        "rejected download still on disk"
    );
}

pub(super) fn cold(settings: AnyWindowHandle, cx: &mut AsyncApp) {
    assert_no_downloads();
    settings
        .update(cx, |root, w, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().unwrap();
            let view = root
                .read(cx)
                .view()
                .clone()
                .downcast::<crate::chrome::settings::SettingsWindowView>()
                .unwrap();
            let state = &view.read(cx).state;
            assert!(!state.auto_update_enabled && state.update_package.is_none());
            assert!(state.update_download.phase != release::UpdatePhase::Ready);
            assert!(w.try_find("sys-install-update").is_none());
            assert!(w.find("sys-check-update").visible());
            println!("cold settings: auto=false staged=false install=false");
        })
        .unwrap();
}
