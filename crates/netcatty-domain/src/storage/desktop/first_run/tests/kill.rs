use super::*;
use std::{
    env,
    process::Command,
    thread,
    time::{Duration, Instant},
};

pub(in crate::storage::desktop::first_run) fn pause(stage: &str) {
    if env::var("NC_PAIR_STAGE").as_deref() != Ok(stage) {
        return;
    }
    fs::write(
        env::var_os("NC_PAIR_READY").unwrap(),
        format!("{}:{stage}", std::process::id()),
    )
    .unwrap();
    thread::sleep(Duration::from_secs(45));
    panic!("parent disappeared");
}

#[test]
#[ignore = "isolated Windows Electron fixture"]
fn restart_matrix() {
    if let Some(dir) = env::var_os("NC_PAIR_DEST") {
        let store = FileVaultStore::with_dir(dir.into());
        store
            .import_from(
                Path::new(&env::var_os("NC_PAIR_SOURCE").unwrap()),
                VaultSnapshot::default,
                |_| false,
            )
            .unwrap();
        assert!(store.desktop_import_pending().unwrap());
        pause("pending");
        panic!("missed checkpoint");
    }
    for version in ["123", "124", "bookmarks"] {
        let source = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&source).unwrap();
        let single = version == "bookmarks";
        if single {
            fs::write(
                source.join("host-browser-bookmarks.json"),
                r#"[{"id":"team","title":"Docs","url":"https://docs.test","hostId":"north"}]"#,
            )
            .unwrap();
        } else {
            let mut cmd = Command::new(env::var_os("NETCATTY_TEST_ELECTRON").unwrap());
            cmd.arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../research/electron-idb-check/tests/fixture.cjs"),
            )
            .arg(&source)
            .arg("--first-run-profile");
            if version == "124" {
                cmd.arg("--pair-124");
            }
            assert!(cmd.status().unwrap().success());
        }
        for case in [
            "before", "journal", "vault", "both", "pending", "edited", "retry",
        ] {
            if single && matches!(case, "before" | "both") {
                continue;
            }
            let dir = env::temp_dir().join(Uuid::new_v4().to_string());
            fs::create_dir(&dir).unwrap();
            let stop = |stage: &str| {
                let ready = dir.join(Uuid::new_v4().to_string());
                let mut child = Command::new(env::current_exe().unwrap())
                    .args([
                        "--ignored",
                        "--exact",
                        "storage::desktop::first_run::tests::kill::restart_matrix",
                        "--nocapture",
                    ])
                    .env("NC_PAIR_STAGE", stage)
                    .env("NC_PAIR_SOURCE", &source)
                    .env("NC_PAIR_DEST", &dir)
                    .env("NC_PAIR_READY", &ready)
                    .spawn()
                    .unwrap();
                let start = Instant::now();
                while fs::read_to_string(&ready).ok() != Some(format!("{}:{stage}", child.id())) {
                    assert!(
                        child.try_wait().unwrap().is_none()
                            && start.elapsed() < Duration::from_secs(30),
                        "{version}/{case}/{stage}"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                child.kill().unwrap();
                assert!(!child.wait().unwrap().success());
                eprintln!("stopped {version}/{case}/{stage}");
            };
            match case {
                "edited" => stop("vault"),
                "retry" => {
                    stop("journal");
                    stop("vault");
                }
                other => stop(other),
            }
            let store = FileVaultStore::with_dir(dir.clone());
            let vault = store.vault_file_path();
            let prefs = dir.join(SETTINGS_FILE_NAME);
            if case == "edited" {
                fs::write(&vault, b"newer").unwrap();
                assert!(store.desktop_import_pending().is_err());
                assert_eq!(fs::read(vault).unwrap(), b"newer");
                assert!(!prefs.exists());
            } else {
                assert_eq!(
                    store
                        .import_from(&source, VaultSnapshot::default, |_| false)
                        .unwrap()
                        .is_some(),
                    case == "before"
                );
                assert!(store.desktop_import_pending().unwrap());
                let text = fs::read_to_string(vault).unwrap();
                if single {
                    assert!(text.contains("docs.test") && !prefs.exists());
                } else {
                    assert!(text.contains(if version == "124" {
                        "second.invalid"
                    } else {
                        "direct.invalid"
                    }));
                    let mut raw: Value = serde_json::from_slice(&fs::read(prefs).unwrap()).unwrap();
                    electron::unpack_settings(&mut raw).unwrap();
                    let data: SettingsDiskEnvelope = serde_json::from_value(raw).unwrap();
                    assert_eq!(
                        data.settings.terminal_font_size,
                        if version == "124" { 24. } else { 19. }
                    );
                }
                store.confirm_desktop_import().unwrap();
                assert!(!store.desktop_import_pending().unwrap());
            }
            fs::remove_dir_all(dir).unwrap();
        }
        fs::remove_dir_all(source).unwrap();
    }
}
