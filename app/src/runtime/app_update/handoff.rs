use super::*;
use netcatty_domain::release_check::{self, ReleaseInfo};

pub(crate) type Authorize = Box<dyn FnOnce() -> Result<(), String> + Send>;
pub(crate) type Prepare = fn(&Path, &str, &str) -> Result<Authorize, String>;
static INSTALLER: std::sync::OnceLock<Prepare> = std::sync::OnceLock::new();

#[cfg(any(target_os = "macos", test))]
pub(crate) fn register_installer(prepare: Prepare) {
    assert!(INSTALLER.set(prepare).is_ok());
}

pub(crate) fn installer(asset: &UpdateAsset) -> Option<Prepare> {
    if !asset.name.ends_with(".zip") {
        return None;
    }
    INSTALLER.get().copied()
}

/// A v2 download is always a manual reveal, even for a portable ZIP.
/// Never route it through the macOS installer or a test registration.
pub(crate) fn installer_for(
    asset: &UpdateAsset,
    manual: Option<&ManualInstallCandidate>,
) -> Option<Prepare> {
    if manual.is_some() {
        return None;
    }
    installer(asset)
}

pub(crate) async fn announcement(body: &str, current: &str) -> Option<ReleaseInfo> {
    let release = release_check::parse_github_release(body).ok()?;
    Some(authenticate(&release, current).await.unwrap_or(release))
}

fn trusted_redirect(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

fn authenticated_v2_offer(
    release: &ReleaseInfo,
    current: &str,
    bytes: &[u8],
    sig: &[u8],
    detect: impl FnOnce() -> Option<release_check::InstallForm>,
) -> Option<ReleaseInfo> {
    // Query native installation databases only after successful verification
    // of the bounded public manifest, never for an unsigned announcement.
    let verified = release_check::verify_manifest_v2(release, current, bytes, sig)?;
    let form = detect()?;
    release_check::select_update_asset_for_install(
        &verified, std::env::consts::OS, std::env::consts::ARCH, form,
    )?;
    Some(verified)
}

async fn authenticate(release: &ReleaseInfo, current: &str) -> Option<ReleaseInfo> {
    #[cfg(all(not(test), feature = "signed-update-probe", target_os = "macos"))]
    if crate::upgrade_startup::probe::signed::enabled() {
        return crate::upgrade_startup::probe::signed::authenticate(release, current).await;
    }
    let v2 = matches!(std::env::consts::OS, "windows" | "linux");
    // The URL itself is unavailable without an approved release key. Fetch
    // only this bounded public metadata, not an installer, before proof.
    let url = if v2 {
        release_check::manifest_v2_url(release, current)?
    } else if std::env::consts::OS == "macos" {
        release_check::manifest_url(release, current)?
    } else {
        return None;
    };
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 3 && trusted_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .ok()?;
    let bytes = read(&client, &url, 65536).await?;
    let sig = read(&client, &format!("{url}.sig"), 64).await?;
    if v2 {
        authenticated_v2_offer(release, current, &bytes, &sig, detected_install_form)
    } else {
        release_check::verify_manifest(release, current, &bytes, &sig)
    }
}

pub(crate) async fn read(client: &reqwest::Client, url: &str, limit: usize) -> Option<Vec<u8>> {
    let mut response = client.get(url).send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > limit - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn unverified_v2_manifest_never_detects_installation() {
        let release = release_check::parse_github_release(r#"{"tag_name":"v2.0.1"}"#).unwrap();
        assert!(release_check::manifest_v2_url(&release, "2.0.0").is_none());
        assert!(authenticated_v2_offer(&release, "2.0.0", b"untrusted", &[0; 64], || {
            panic!("no verified V2 manifest: do not query platform")
        }).is_none());
    }

    #[test]
    fn manifest_redirect_requires_exact_https_origin() {
        assert!(trusted_redirect(
            &"https://release-assets.githubusercontent.com/a"
                .parse()
                .unwrap()
        ));
        for url in [
            "http://objects.githubusercontent.com/a",
            "https://objects.githubusercontent.com.evil.invalid/a",
            "https://user@objects.githubusercontent.com/a",
            "https://objects.githubusercontent.com:8443/a",
        ] {
            assert!(!trusted_redirect(&url.parse().unwrap()));
        }
    }

    #[tokio::test]
    async fn manifest_bounds_apply_without_content_length() {
        netcatty_transport::init_tls_crypto_provider();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        for size in [65536, 65537] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                socket.read(&mut [0; 2048]).await.unwrap();
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                socket.write_all(&vec![0xff; size]).await.unwrap();
            });
            let bytes = read(&client, &url, 65536).await;
            server.await.unwrap();
            assert_eq!(bytes, (size == 65536).then(|| vec![0xff; size]));
        }
    }
}
