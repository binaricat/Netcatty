use super::*;

#[cfg(target_os = "macos")]
#[test]
fn desktop_update_opt_out_on_restart() {
    use netcatty_domain::FileVaultStore;
    const CHILD: &str = "NETCATTY_UPDATE_FIXTURE_DIR";
    const OFF: &str = r#"{"enabled":false}"#;
    const KEY: &str = "netcatty_auto_update_enabled_v1";
    if let Some(dir) = std::env::var_os(CHILD) {
        let root = PathBuf::from(dir);
        assert_eq!(fs::read(root.join("fixture-only")).unwrap(), b"Netcatty");
        let case = std::env::var("NETCATTY_UPDATE_CASE").unwrap();
        let on = [(KEY, "true")];
        FileVaultStore::connect_update_fixture(&root, &root, (case == "first").then_some(&on)).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
        assert_eq!(settings.automatic_updates(), case != "disabled");
        if case != "reenabled" {
            settings.update_settings(|s| {
                s.extras.get_mut("systemPrefs").unwrap()["autoUpdateEnabled"] = (case == "disabled").into();
            }).unwrap();
        }
        assert!(!root.join(SETTINGS_FILE_NAME).exists());
        return;
    }
    // A process owns one installed profile. Restart rather than resetting global state.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("fixture-only"), "Netcatty").unwrap();
        fs::write(dir.path().join("auto-update-pref.json"), OFF).unwrap();
        for case in ["first", "disabled", "reenabled"] {
            let pref = root.join("auto-update-pref.json");
            let before = fs::read(&pref).ok();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .env(CHILD, &root)
                .env("NETCATTY_UPDATE_CASE", case)
                .arg("desktop_update_opt_out_on_restart")
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "{case}: {result:?}"
            );
            assert_eq!(fs::read(&pref).ok(), before);
            eprintln!("{case}: ok");
        }
    }
}

#[test]
fn release_cache_preserves_dismissal_and_does_not_refresh_on_read() {
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let mut panel = open();
    let mut main = open();
    main.dismiss_release("1.2.0").unwrap();
    let release = release_check::parse_github_release(
        r#"{"tag_name":"v1.2.0","name":"Fixture","body":"hello"}"#,
    )
    .unwrap();
    panel.record_release(&release, 1000).unwrap();
    assert!(panel.dismissed_release("1.2.0"));
    let reopened = open();
    assert!(reopened.cached_release(999).is_none());
    assert_eq!(
        reopened.cached_release(3_600_999),
        Some((release.clone(), true))
    );
    assert_eq!(reopened.cached_release(3_601_000), Some((release, false)));
    assert!(!reopened.dismissed_release("1.3.0"));
}

#[test]
fn electron_strings_and_corrupt_metadata_are_handled_without_trusting_asset_urls() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    rt.update_local_ui::<String>("netcatty_auto_update_enabled_v1", |s| *s = "false".into())
        .unwrap();
    assert!(!rt.automatic_updates());
    rt.update_local_ui::<String>(CHECKED, |s| *s = "100".into())
        .unwrap();
    for (tag, version) in [("v1.2", "1.2"), ("v1.2", "4.0"), ("../1.2", "1.2")] {
        rt.update_local_ui::<String>(RELEASE, |s| {
            *s = json!({"version":version,"tagName":tag,
            "htmlUrl":"file:///tmp/test","assets":[{"url":"file:///evil"}]})
            .to_string()
        })
        .unwrap();
        let cached = rt.cached_release(101);
        if tag == "v1.2" && version == "1.2" {
            let (release, fresh) = cached.unwrap();
            assert!(fresh);
            assert_eq!(release.html_url, release_check::release_url(Some("1.2")));
            assert!(release_check::select_update_asset(&release, "macos", "aarch64").is_none());
        } else {
            assert!(cached.is_none());
        }
    }
}
