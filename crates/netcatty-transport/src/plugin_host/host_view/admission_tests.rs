use crate::plugin_host::{DefaultPluginHostService, download, package};
use crate::traits::PluginHostService;
use crate::types::PluginManifestSummary;
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

// Emulate a previously installed V1 package without using the admission path
// under test. Keep verifiable archive bytes for list, upgrade and removal.
pub(super) fn seed_enabled(root: &Path, path: &Path) -> PluginManifestSummary {
    let data = fs::read(path).unwrap();
    let digest = package::hash(&data);
    let assets = tempfile::tempdir().unwrap();
    let summary = package::unpack(
        std::io::Cursor::new(&data),
        assets.path(),
        &digest,
        package::Purpose::InstalledMetadata,
    )
    .unwrap();
    let folder = root.join("packages-v1").join(&summary.id);
    let version = folder.join("versions").join(&digest);
    fs::create_dir_all(&version).unwrap();
    fs::write(version.join("source.ncpkg"), data).unwrap();
    fs::write(
        folder.join("state.json"),
        json!({
            "enabled":true,"active":summary.version, "versions":{(summary.version.clone()):digest}
        })
        .to_string(),
    )
    .unwrap();
    summary
}

fn fixture(dir: &Path, api: &str, ui: bool) -> PathBuf {
    let path = dir.join("test.ncpkg");
    let mut m = json!({
        "manifestVersion":1,"id":"com.example.admission","name":"admission","displayName":"Sample","publisher":"example","version":"1.0.0",
        "engines":{"netcatty":">=0.0.0","api":api}, "main":{"browser":"index.js"},
        "features":{"required":[]}, "activationEvents":[], "permissions":{"required":[]}, "contributes":{}
    });
    if ui {
        m["features"]["required"] = json!(["views.host-drawn", "views.vault-pages"]);
        m["permissions"]["required"] = json!(["views"]);
        m["activationEvents"] = json!(["onView:com.example.admission.page"]);
        m["contributes"]["views"] =
            json!([{"id":"com.example.admission.page","title":"Sample","location":"vault-page"}]);
    }
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("netcatty.plugin.json", opts).unwrap();
    zip.write_all(m.to_string().as_bytes()).unwrap();
    zip.start_file("index.js", opts).unwrap();
    zip.write_all(b"export default { activate() {} };").unwrap();
    zip.finish().unwrap();
    path
}

fn assert_guidance(message: String) {
    assert!(
        message.contains("from the original source")
            && message.contains("current plugin SDK")
            && message.contains("当前插件开发包")
            && message.contains("从原版源码重新打包"),
        "{message}"
    );
}

async fn verify_legacy_ui(path: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(dir.path().to_owned());
    assert_guidance(download::inspect_ncpkg_archive(path).unwrap_err());
    assert_guidance(host.install_ncpkg(path).await.unwrap_err().to_string());
    assert_guidance(
        host.install_official_package(path)
            .await
            .unwrap_err()
            .to_string(),
    );
    assert!(host.list_installed().await.unwrap().is_empty());
    let old = seed_enabled(dir.path(), path);
    let page = host.vault_page_views().unwrap().pop().unwrap();
    let assert_rejected = || {
        assert_guidance(
            host.open_host_view(&old.id, &page.view_id, "test", json!({}))
                .err()
                .unwrap()
                .to_string(),
        );
        assert!(!dir.path().join("data").join(&old.id).exists());
    };
    assert_rejected();
    // A previous run may already have extracted the old bundle.
    let data = fs::read(path).unwrap();
    let digest = package::hash(&data);
    let cache = dir.path().join("runtime-v1").join(&old.id).join(&digest);
    assert!(!cache.exists());
    fs::create_dir_all(&cache).unwrap();
    package::unpack(
        std::io::Cursor::new(data),
        &cache,
        &digest,
        package::Purpose::InstalledMetadata,
    )
    .unwrap();
    assert_rejected();
    host.set_enabled(&old.id, false).await.unwrap();
    assert_guidance(
        host.set_enabled(&old.id, true)
            .await
            .unwrap_err()
            .to_string(),
    );
    assert!(host.vault_page_views().unwrap().is_empty());
    host.uninstall(&old.id).await.unwrap();
    assert!(host.list_installed().await.unwrap().is_empty());
}

#[tokio::test]
async fn old_ui_is_rejected_before_installation_but_can_be_removed() {
    let dir = tempfile::tempdir().unwrap();
    verify_legacy_ui(&fixture(dir.path(), ">=0.1.0-internal.1 <0.2.0", true)).await;
}

#[tokio::test]
async fn old_non_ui_and_current_ui_packages_keep_their_admission_rules() {
    for (api, ui) in [
        ("=0.1.0-internal.1", false),
        (">=0.2.0 <0.3.0", true),
        (">=0.1.0-internal.1", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let archive = fixture(dir.path(), api, ui);
        download::inspect_ncpkg_archive(&archive).unwrap();
        let host = DefaultPluginHostService::new(dir.path().join("profile"));
        let installed = host.install_ncpkg(&archive).await.unwrap();
        host.set_enabled(&installed.id, true).await.unwrap();
        assert_eq!(host.vault_page_views().unwrap().len(), usize::from(ui));
    }
}

#[test]
fn future_ui_is_not_misreported_as_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let message =
        download::inspect_ncpkg_archive(&fixture(dir.path(), ">=0.3.0", true)).unwrap_err();
    assert!(
        message.contains("Incompatible plugin API version"),
        "{message}"
    );
}

#[tokio::test]
#[ignore = "requires the original Monitor and Database archives"]
async fn original_v1_packages_require_rebuild() {
    for key in ["NETCATTY_MONITOR_NCPKG", "NETCATTY_V1_DATABASE_NCPKG"] {
        let archive = PathBuf::from(std::env::var_os(key).unwrap());
        verify_legacy_ui(&archive).await;
    }
}
