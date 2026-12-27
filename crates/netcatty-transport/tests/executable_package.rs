use netcatty_transport::{plugin_host::DefaultPluginHostService, traits::PluginHostService};
use std::path::PathBuf;

#[tokio::test]
#[ignore = "set NETCATTY_DATABASE_NCPKG (V2) and NETCATTY_V1_DATABASE_NCPKG (original V1)"]
async fn old_database_archive_cannot_replace_the_enabled_version() {
    let current = PathBuf::from(std::env::var_os("NETCATTY_DATABASE_NCPKG").unwrap());
    let old = PathBuf::from(std::env::var_os("NETCATTY_V1_DATABASE_NCPKG").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(temp.path().join("plugins"));
    let installed = host.install_ncpkg(&current).await.unwrap();
    assert_eq!(installed.id, "com.binaricat.netcatty-database");
    assert_eq!(installed.entry, "browser.js");
    assert_eq!(installed.extras["runtime"], "browser");
    assert!(!installed.enabled);
    host.set_enabled(&installed.id, true).await.unwrap();

    let refused = host.install_ncpkg(&old).await.unwrap_err().to_string();
    assert!(refused.contains("from the original source"), "{refused}");
    let entries = host.list_installed().await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].version, installed.version);
    assert!(entries[0].enabled);

    host.set_enabled(&installed.id, false).await.unwrap();
    host.uninstall(&installed.id).await.unwrap();
    assert!(host.list_installed().await.unwrap().is_empty());
}
