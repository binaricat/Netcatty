use super::synthetic::hosts_log;
use super::*;
use crate::storage::desktop::db::fragment;

#[test]
fn preference_only_restart_still_imports_hosts() {
    const CHILD: &str = "NETCATTY_TEST_UPDATE_RESTART";
    if let Some(dir) = std::env::var_os(CHILD) {
        let root = PathBuf::from(dir).join("data");
        let native = root.join("netcatty-gpui");
        assert_eq!(electron_root().as_ref(), Some(&root));
        assert_eq!(crate::profile_directory::profile_directory().as_ref(), Some(&native));
        let store = FileVaultStore::with_dir(native.clone());
        assert!(store.import_desktop_snapshot(VaultSnapshot::default, |_| panic!()).unwrap().is_none());
        let mut initial = SettingsDiskEnvelope::default();
        FileVaultStore::seed_update_opt_out(&native, &mut initial);
        assert_eq!(initial.settings.extras["systemPrefs"]["autoUpdateEnabled"], false);
        assert!(!native.join(SETTINGS_FILE_NAME).exists());
        assert!(!store.vault_file_path().exists());
        assert!(!store.desktop_import_pending().unwrap());
        return;
    }
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let root = dir.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(dir.join("resources")).unwrap();
    fs::write(dir.join("resources/netcatty-package"), []).unwrap();
    let exe = dir.join("restart.exe");
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let native = root.join("netcatty-gpui");
    fs::write(root.join("auto-update-pref.json"), r#"{"enabled":false}"#).unwrap();
    let import = || FileVaultStore::with_dir(native.clone())
        .import_from(&root, VaultSnapshot::default, |_| panic!());
    for _ in 0..2 {
        let result = std::process::Command::new(&exe)
            .env(CHILD, &dir)
            .env("PORTABLE_EXECUTABLE_DIR", &dir)
            .arg("preference_only_restart_still_imports_hosts")
            .output().unwrap();
        assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{result:?}");
        assert!(!native.join(SETTINGS_FILE_NAME).exists());
    }
    let db = root.join("Local Storage/leveldb");
    fs::create_dir_all(&db).unwrap();
    fs::write(db.join("LOCK"), []).unwrap();
    fs::write(db.join("CURRENT"), b"MANIFEST-000001\n").unwrap();
    fs::write(db.join("MANIFEST-000001"), fragment(b"\x01\x1aleveldb.BytewiseComparator\x02\x02")).unwrap();
    fs::write(db.join("000002.log"), hosts_log("a")).unwrap();
    let lock = root.join("app-lock-settings.json");
    fs::write(&lock, r#"{"enabled":true}"#).unwrap();
    assert!(FileVaultStore::preview_counts_from(&root).is_err());
    assert!(import().is_err());
    assert!(!native.join(SETTINGS_FILE_NAME).exists());
    fs::remove_file(lock).unwrap();
    for _ in 0..2 {
        assert_eq!(FileVaultStore::preview_counts_from(&root).unwrap(), Some([2, 0, 0]));
        assert_eq!(fs::read(db.join("000002.log")).unwrap(), hosts_log("a"));
        assert!(!native.join(SETTINGS_FILE_NAME).exists());
    }
    let barrier = std::sync::Barrier::new(2);
    let race = || { barrier.wait(); import().unwrap().is_some() };
    std::thread::scope(|scope| {
        let other = scope.spawn(race);
        assert_ne!(race(), other.join().unwrap(), "exactly one import");
    });
    let store = FileVaultStore::with_dir(native.clone());
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 2);
    let bytes = fs::read(native.join(SETTINGS_FILE_NAME)).unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["settings"]["systemPrefs"]["autoUpdateEnabled"], false);
    let vault = fs::read(store.vault_file_path()).unwrap();
    assert_eq!(FileVaultStore::preview_counts_from(&root).unwrap(), Some([2, 0, 0]));
    assert_eq!(fs::read(store.vault_file_path()).unwrap(), vault);
    assert_eq!(fs::read(native.join(SETTINGS_FILE_NAME)).unwrap(), bytes);
    assert!(import().unwrap().is_none());
    fs::remove_dir_all(dir).unwrap();
}
