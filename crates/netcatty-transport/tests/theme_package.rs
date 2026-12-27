use netcatty_transport::{plugin_host::DefaultPluginHostService, traits::PluginHostService};

#[tokio::test]
async fn original_forest_package_survives_restart_and_respects_enable_state() {
    // Produced with the Electron project's CLI from examples/plugins/forest-theme-pack.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("plugins");
    let package = temp.path().join("forest.ncpkg");
    std::fs::write(&package, include_bytes!("fixtures/forest-theme-pack.ncpkg")).unwrap();
    let host = DefaultPluginHostService::new(root.clone());
    let installed = host.install_official_package(&package).await.unwrap();
    assert_eq!(installed.id, "com.netcatty.forest-themes");
    assert!(!installed.enabled);
    assert!(installed.permissions.is_empty());
    let themes = installed.extras["themePackEntries"].as_array().unwrap();
    assert_eq!(themes.len(), 2);
    assert_eq!(themes[0]["palette"]["colors"]["background"], "#f4faf6");
    host.set_enabled(&installed.id, true).await.unwrap();
    drop(host);
    let host = DefaultPluginHostService::new(root.clone());
    assert!(host.list_installed().await.unwrap()[0].enabled);
    assert!(host.install_ncpkg(&package).await.unwrap().enabled);
    host.set_enabled(&installed.id, false).await.unwrap();
    drop(host);
    let host = DefaultPluginHostService::new(root.clone());
    assert!(!host.list_installed().await.unwrap()[0].enabled);
    host.uninstall(&installed.id).await.unwrap();
    assert!(DefaultPluginHostService::new(root)
        .list_installed()
        .await
        .unwrap()
        .is_empty());
}

fn rewrite_forest(path: &std::path::Path, version: &str, background: &str) {
    use std::io::{Cursor, Read, Write};
    let mut original = zip::ZipArchive::new(Cursor::new(include_bytes!(
        "fixtures/forest-theme-pack.ncpkg"
    )))
    .unwrap();
    let mut output = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..original.len() {
        let mut f = original.by_index(index).unwrap();
        let mut contents = String::new();
        f.read_to_string(&mut contents).unwrap();
        let contents = match f.name() {
            "netcatty.plugin.json" => contents.replace(
                "\"version\": \"0.1.0\"",
                &format!("\"version\": \"{version}\""),
            ),
            "light.json" => contents.replace("#f4faf6", background),
            _ => contents,
        };
        output
            .start_file(f.name(), zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(contents.as_bytes()).unwrap();
    }
    output.finish().unwrap();
}

#[tokio::test]
async fn updates_preserve_enabled_and_conflicting_reinstalls_leave_working_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("plugins");
    let old = tmp.path().join("original.ncpkg");
    let update = tmp.path().join("update.ncpkg");
    std::fs::write(&old, include_bytes!("fixtures/forest-theme-pack.ncpkg")).unwrap();
    let first = DefaultPluginHostService::new(root.clone());
    let second = DefaultPluginHostService::new(root.clone());
    let installed = first.install_ncpkg(&old).await.unwrap();
    second.set_enabled(&installed.id, true).await.unwrap();
    rewrite_forest(&update, "0.2.0", "#f5faf6");
    let active = first.install_ncpkg(&update).await.unwrap();
    assert_eq!(active.version, "0.2.0");
    assert!(active.enabled);
    assert_eq!(
        active.extras["themePackEntries"][0]["palette"]["colors"]["background"],
        "#f5faf6"
    );
    rewrite_forest(&update, "0.2.0", "#f8faf6");
    assert!(second.install_ncpkg(&update).await.is_err());
    assert_eq!(first.list_installed().await.unwrap(), vec![active.clone()]);
    std::fs::write(&update, b"interrupted copy").unwrap();
    assert!(first.install_ncpkg(&update).await.is_err());
    assert_eq!(second.list_installed().await.unwrap(), vec![active]);
    assert!(first.install_ncpkg(&old).await.unwrap().enabled);
    assert_eq!(second.list_installed().await.unwrap()[0].version, "0.1.0");
    rewrite_forest(&update, "0.3.0", "#16251c");
    let low_contrast = second.install_ncpkg(&update).await.unwrap();
    assert_eq!(
        low_contrast.extras["themePackEntries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        low_contrast.extras["themePackDiagnostics"][0]["code"],
        "invalid"
    );
}

#[tokio::test]
async fn old_extracted_plugin_migrates_once_and_uninstall_retains_private_data_unless_selected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("plugins");
    let id = "com.netcatty.legacy";
    let legacy = root.join("installed").join(id);
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("manifest.json"),serde_json::json!({"id":id,"name":"Legacy","version":"0.1.0","description":"","entry":"index.js","enabled":true,"permissions":[]}).to_string()).unwrap();
    std::fs::write(legacy.join("index.js"), "// Previous local package").unwrap();
    let private = root.join("data").join(id);
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("preferences"), "retained").unwrap();
    let host = DefaultPluginHostService::new(root.clone());
    assert_eq!(host.list_installed().await.unwrap()[0].id, id);
    assert!(!legacy.exists());
    host.uninstall(id).await.unwrap();
    assert!(private.join("preferences").is_file());
    let host = DefaultPluginHostService::new(root.clone());
    assert!(host.list_installed().await.unwrap().is_empty());
    host.uninstall_package(id, true).await.unwrap();
    assert!(!private.exists());
}
