//! Revalidate the staged package before the explicit OS handoff. The expected
//! digest belongs to the original update candidate, never to a file beside it.
use netcatty_domain::release_check::UpdateAsset;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

mod handoff;
pub(crate) use handoff::*;
mod install_form;
pub(crate) use install_form::*;
#[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
pub(crate) mod native_lab;

#[cfg(any(
    all(any(test, feature = "signed-update-probe"), feature = "ui-tests", target_os = "macos"),
    all(test, feature = "ui-tests", target_os = "linux")
))]
#[derive(Clone)]
pub(crate) struct Loopback(
    pub std::net::SocketAddr,
    pub UpdateAsset,
    pub netcatty_domain::release_check::ReleaseInfo,
);
#[cfg(all(test, feature = "ui-tests", any(target_os = "macos", target_os = "linux")))]
impl gpui_kit::Global for Loopback {}
#[cfg(any(
    all(any(test, feature = "signed-update-probe"), feature = "ui-tests", target_os = "macos"),
    all(test, feature = "ui-tests", target_os = "linux")
))]
impl Loopback {
    pub async fn download(
        &self,
        url: String,
        dest: std::path::PathBuf,
        size: u64,
        sha: Option<String>,
    ) -> Result<(), String> {
        assert!(self.0.ip().is_loopback());
        assert_eq!(
            (&url, size, sha.as_ref()),
            (&self.1.url, self.1.size, Some(&self.1.sha256))
        );
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let bytes = read(
            &client,
            &format!("http://{}/package", self.0),
            size as usize,
        )
        .await
        .ok_or("interrupted")?;
        let temp = tempfile::NamedTempFile::new_in(dest.parent().unwrap()).unwrap();
        std::fs::write(temp.path(), bytes).unwrap();
        if !verify_package(temp.path(), &self.1) {
            return Err("invalid package".into());
        }
        temp.persist(dest).unwrap();
        Ok(())
    }
}

pub(crate) fn verify_package(path: &Path, asset: &UpdateAsset) -> bool {
    if asset.size == 0
        || !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == asset.size)
    {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    let mut limited = file.take(asset.size.saturating_add(1));
    if std::io::copy(&mut limited, &mut hash).ok() != Some(asset.size) {
        return false;
    }
    format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&asset.sha256)
}

pub(crate) fn discard_invalid_download(path: &Path, asset: &UpdateAsset) {
    let Some(nonce) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("netcatty-download-"))
        .and_then(|name| name.strip_suffix(&format!("-{}", asset.name)))
    else {
        return;
    };
    if path.parent() != Some(std::env::temp_dir().as_path())
        || !uuid::Uuid::parse_str(nonce).is_ok_and(|id| id.to_string() == nonce)
        || !path.symlink_metadata().is_ok_and(|meta| meta.is_file())
    {
        return;
    }
    if let Err(error) = std::fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("Could not discard invalid update: {error}");
        }
    }
}

// GPUI's test platform has no OS file manager. Record only the verified handoff.
#[cfg(test)]
pub(crate) struct RevealedPackage(pub std::path::PathBuf);
#[cfg(test)]
impl gpui_kit::Global for RevealedPackage {}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::release_check::{
        has_newer_release, parse_github_release, UpdateDownload, UpdatePhase,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // No production override for the release URL. The fixture only supplies
    // bytes. Its digest is pinned independently of both HTTP responses.
    #[tokio::test]
    async fn release_loopback_auto_and_manual_retry_then_handoff() {
        netcatty_transport::init_tls_crypto_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let announcement = r#"{"tag_name":"v2.0.0"}"#;
        let payload = "mock installer 2";
        let server = tokio::spawn(async move {
            for body in [announcement, "broken", "short", "mock installer X", payload].repeat(2) {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 2048];
                let n = stream.read(&mut request).await.unwrap();
                assert!(request[..n].starts_with(b"GET /"));
                let header = format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                    if body == "broken" {
                        payload.len()
                    } else {
                        body.len()
                    }
                );
                stream.write_all(header.as_bytes()).await.unwrap();
                stream.write_all(body.as_bytes()).await.unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        for auto_download in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let staged = dir.path().join("download");
            let installed = dir.path().join("mock-install");
            std::fs::write(&installed, b"mock installer 1").unwrap();
            let raw = client.get(&url).send().await.unwrap().text().await.unwrap();
            let release = parse_github_release(&raw).unwrap();
            assert!(has_newer_release("1.0.0", &release));
            let asset = UpdateAsset {
                name: "fixture".into(),
                url: format!("{url}/package"),
                size: payload.len() as u64,
                sha256: format!("{:x}", Sha256::digest(payload)),
            };
            assert!(!verify_package(&staged, &asset));
            let mut state = UpdateDownload {
                auto_download,
                ..Default::default()
            };
            state.update_available(release.version.clone());
            if !auto_download {
                assert_eq!(state.phase, UpdatePhase::Available);
                assert!(!staged.exists());
                state.phase = UpdatePhase::Downloading;
            }
            for attempt in 0..4 {
                assert_eq!(state.phase, UpdatePhase::Downloading);
                let bytes = client.get(&asset.url).send().await.unwrap().bytes().await;
                if attempt == 0 {
                    assert!(bytes.is_err());
                    assert!(!staged.exists());
                } else {
                    std::fs::write(&staged, bytes.unwrap()).unwrap();
                }
                if attempt < 3 {
                    assert!(!verify_package(&staged, &asset));
                    assert!(state.fail("incomplete or corrupt package"));
                    assert_eq!(state.phase, UpdatePhase::Error);
                    assert_eq!(std::fs::read(&installed).unwrap(), b"mock installer 1");
                    state.update_available(release.version.clone());
                    if !auto_download {
                        state.phase = UpdatePhase::Downloading;
                    }
                    assert!(state.error.is_none());
                    continue;
                }
                assert!(verify_package(&staged, &asset));
                state.downloaded();
                assert_eq!(state.phase, UpdatePhase::Ready);
                // Simulate an installer in a disposable directory. Never execute downloaded code.
                std::fs::copy(&staged, &installed).unwrap();
                assert!(verify_package(&installed, &asset));
                assert!(!has_newer_release("2.0.0", &release));
            }
        }
        server.await.unwrap();
    }

    #[::core::prelude::v1::test]
    fn discard_invalid_download_removes_only_matching_temp_nonce_files() {
        let asset = UpdateAsset {
            name: "Netcatty-GPUI-2.0.0-linux-x64.AppImage".into(),
            size: 9,
            sha256: "a".repeat(64),
            url: "https://github.com/binaricat/Netcatty/releases/download/v2.0.0/Netcatty-GPUI-2.0.0-linux-x64.AppImage".into(),
        };
        let valid = std::env::temp_dir().join(format!(
            "netcatty-download-{}-{}",
            uuid::Uuid::new_v4(),
            asset.name
        ));
        std::fs::write(&valid, b"corrupt").unwrap();
        discard_invalid_download(&valid, &asset);
        assert!(!valid.exists(), "valid temp nonce download must be removed");

        // Non-UUID nonce in temp dir must NOT be removed
        let bad_nonce = std::env::temp_dir().join(format!("netcatty-download-notauuid-{}", asset.name));
        std::fs::write(&bad_nonce, b"keep").unwrap();
        discard_invalid_download(&bad_nonce, &asset);
        assert!(bad_nonce.is_file());
        std::fs::remove_file(&bad_nonce).unwrap();

        // Wrong suffix in temp dir must NOT be removed
        let wrong_suffix = std::env::temp_dir().join(format!(
            "netcatty-download-{}-other.AppImage",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(&wrong_suffix, b"keep").unwrap();
        discard_invalid_download(&wrong_suffix, &asset);
        assert!(wrong_suffix.is_file());
        std::fs::remove_file(&wrong_suffix).unwrap();

        // Matching name outside temp_dir must NOT be removed
        let other_dir = tempfile::tempdir().unwrap();
        let outside = other_dir.path().join(format!(
            "netcatty-download-{}-{}",
            uuid::Uuid::new_v4(),
            asset.name
        ));
        std::fs::write(&outside, b"keep").unwrap();
        discard_invalid_download(&outside, &asset);
        assert!(outside.is_file());

        // Directory with matching name in temp_dir must NOT be removed
        let fake_dir = std::env::temp_dir().join(format!(
            "netcatty-download-{}-{}",
            uuid::Uuid::new_v4(),
            asset.name
        ));
        std::fs::create_dir(&fake_dir).unwrap();
        discard_invalid_download(&fake_dir, &asset);
        assert!(fake_dir.is_dir());
        std::fs::remove_dir(&fake_dir).unwrap();

        // Symlink with matching name in temp_dir must NOT be removed or followed
        #[cfg(unix)]
        {
            let link = std::env::temp_dir().join(format!(
                "netcatty-download-{}-{}",
                uuid::Uuid::new_v4(),
                asset.name
            ));
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            discard_invalid_download(&link, &asset);
            assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
            assert!(outside.is_file());
            std::fs::remove_file(&link).unwrap();
        }
    }

    #[cfg(all(feature = "ui-tests", any(target_os = "macos", target_os = "linux")))]
    #[tokio::test]
    async fn loopback_download_rejects_cut_short_tampered_and_accepts_verified_package() {
        netcatty_transport::init_tls_crypto_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for body in [b"cut".as_slice(), b"short", b"tampered!", b"candidate"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut req = [0u8; 1024];
                let n = socket.read(&mut req).await.unwrap();
                assert!(req[..n].starts_with(b"GET /package HTTP/1.1"));
                let len = if body == b"cut" { 9 } else { body.len() };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {len}\r\n\r\n"
                );
                socket.write_all(header.as_bytes()).await.unwrap();
                socket.write_all(body).await.unwrap();
            }
        });
        let asset = UpdateAsset {
            name: "Netcatty-2.0.0-mac-x64.zip".into(),
            size: 9,
            sha256: format!("{:x}", Sha256::digest(b"candidate")),
            url: "https://github.com/binaricat/Netcatty/releases/download/v2.0.0/Netcatty-2.0.0-mac-x64.zip".into(),
        };
        let release = parse_github_release(r#"{"tag_name":"v2.0.0"}"#).unwrap();
        let loopback = Loopback(addr, asset.clone(), release);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(&asset.name);
        for _ in 0..3 {
            assert!(loopback
                .download(asset.url.clone(), dest.clone(), asset.size, Some(asset.sha256.clone()))
                .await
                .is_err());
            assert!(!dest.exists());
        }
        loopback
            .download(asset.url.clone(), dest.clone(), asset.size, Some(asset.sha256.clone()))
            .await
            .unwrap();
        assert!(verify_package(&dest, &asset));
        server.await.unwrap();
    }
}
