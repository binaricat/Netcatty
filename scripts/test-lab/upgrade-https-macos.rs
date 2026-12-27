// Compiled only by upgrade-https-macos.py as a disposable Cargo example.
use netcatty_domain::release_check::UpdateAsset;
use netcatty_transport::http_proxy::{self, HttpNetworkProxyConfig};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Error, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

mod install {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/upgrade_macos/install.rs"
    ));

    pub fn reject_electron(path: &Path, hash: &str) {
        let parent = tempfile::tempdir().unwrap();
        assert_eq!(
            unpack(path, hash, parent.path()).unwrap_err().to_string(),
            "Unsafe GPUI archive"
        );
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
        assert_eq!(
            prepare(path, "1.2.4", hash).err().unwrap(),
            "Not a packaged installation"
        );
        println!("Electron archive rejected; unpack residue=0; unpackaged caller rejected");
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let port: u16 = std::env::args().nth(1).unwrap().parse().unwrap();
    http_proxy::set_global_http_proxy(HttpNetworkProxyConfig::from_wire(
        "custom",
        format!("http://127.0.0.1:{port}"),
        "",
    ));
    let dir = tempfile::tempdir().unwrap();
    let asset = UpdateAsset {
        name: "Netcatty-1.2.4-mac-arm64.zip".into(),
        size: 159894408,
        sha256: "930682774eb9fd86f3d38b8023ecb490fc33b4b9fbe382fe5b8e462e353fc9a7".into(),
        url: "https://github.com/binaricat/Netcatty/releases/download/v1.2.4/".into(),
    };
    let dest = dir.path().join(&asset.name);
    for (case, expected) in [
        ("untrusted", "Download request failed"),
        ("foreign", "GitHub download redirected outside"),
        ("loop", "Too many GitHub download redirects"),
        ("short", "Download interrupted"),
        ("size", "Downloaded package size mismatch"),
        ("corrupt", "Package SHA-256 verification failed"),
        ("retry", ""),
    ] {
        let progress = Arc::new(AtomicU8::new(0));
        let url = format!("{}{}?{case}", asset.url, asset.name);
        let result = if case == "untrusted" {
            netcatty_transport::plugin_host::download::download_package_file(
                url,
                dest.clone(),
                asset.size,
                Some(asset.sha256.clone()),
                false,
                None,
                progress.clone(),
            )
            .await
        } else {
            fixture::download_package_file(
                url,
                dest.clone(),
                asset.size,
                Some(asset.sha256.clone()),
                false,
                None,
                progress.clone(),
            )
            .await
        };
        if !expected.is_empty() {
            let error = result.unwrap_err();
            assert!(error.starts_with(expected), "{case}: {error}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
            println!("{case}: {error}; residue=0");
        } else {
            assert_eq!(result.unwrap(), asset.sha256);
            assert_eq!(progress.load(Ordering::Relaxed), 100);
            assert!(verify_package(&dest, &asset));
            println!("retry: staged={} sha256={}", asset.size, asset.sha256);
            install::reject_electron(&dest, &asset.sha256);
        }
    }
}
