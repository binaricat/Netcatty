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
        let local = root.join("native");
        let case = std::env::var("NETCATTY_UPDATE_CASE").unwrap();
        let on = [(KEY, "true")];
        let off = [(KEY, "false")];
        let hosts = [
            (
                "netcatty_hosts_v1",
                r#"[{"id":"lab","hostname":"lab.invalid","label":"Lab"}]"#,
            ),
            (KEY, "true"),
            ("netcatty_ui_language_v1", "ar"),
            ("netcatty_close_to_tray_v1", "false"),
            ("netcatty_toggle_window_hotkey_v1", ""),
            ("netcatty.sessionLogApplication", r#"{"path":"/Applications/Viewer.app","name":"Viewer"}"#),
            ("netcatty_term_settings_v1", r#"{"rendererType":"webgl","hibernatePreferWasmSerialize":true,"hibernateReplayChunkBytes":8192,"startupCommandDelayMs":0}"#),
        ];
        let values: Option<&[(&str, &str)]> = match case.as_str() {
            "empty" => Some(&[]),
            "conflict" => Some(&on),
            "control" | "late" | "saved" | "explicit" => Some(&off),
            "hosts" => Some(&hosts),
            _ => None,
        };
        FileVaultStore::connect_update_fixture(&root, &local, values).unwrap();
        let open = || SettingsRuntime::open_in_dir(local.clone()).unwrap();
        let mut settings = open();
        let expected = matches!(
            case.as_str(),
            "fresh"
                | "language"
                | "choose"
                | "explicit"
                | "locked"
                | "bad-lock"
                | "broken"
                | "string"
                | "other"
                | "reenabled"
        );
        assert_eq!(settings.automatic_updates(), expected, "{case}");
        assert!(
            SettingsRuntime::open_in_dir(root.join("unrelated"))
                .unwrap()
                .automatic_updates()
        );
        if case == "hosts" {
            use netcatty_domain::storage::VaultStore;
            assert!(FileVaultStore::desktop_profile_attached(&local));
            let snapshot = FileVaultStore::with_dir(local.clone())
                .load_snapshot()
                .unwrap();
            assert_eq!(snapshot.payload.hosts[0].id, "lab");
            assert_eq!(settings.settings().ui_language, "ar");
            let system = &settings.settings().extras["systemPrefs"];
            assert_eq!(system["showTrayIcon"], false);
            assert_eq!(system["globalHotkeyEnabled"], false);
            assert_eq!(settings.log_application().unwrap().name, "Viewer");
            assert_eq!(settings.settings().terminal_settings.startup_command_delay_ms, 0);
            assert_eq!(settings.settings().terminal_settings.extras["hibernateReplayChunkBytes"], 8192);
            assert_eq!(settings.settings().terminal_settings.extras["rendererType"], "webgl");
            assert!(!local.join(SETTINGS_FILE_NAME).exists());
            // Simulate the previous importer: a complete settings file with no
            // log viewer (possibly reset), no replay preferences and a later edit.
            let mut previous = settings.envelope.clone();
            previous.revision = 7;
            previous.local_ui.clear();
            previous.settings.extras.insert("systemPrefs".into(), json!({
                "closeToTray":false, "showTrayIcon":true, "globalHotkey":"⌃ + F8", "globalHotkeyEnabled":true
            }));
            let terminal = &mut previous.settings.terminal_settings.extras;
            terminal.remove("hibernateReplayChunkBytes");
            terminal.remove("rendererType");
            terminal.insert("hibernatePreferWasmSerialize".into(), false.into());
            for (key, choice) in [("renderer", "dom"), ("rendererType", "auto")] {
                let mut edited = previous.clone();
                edited.settings.terminal_settings.extras.insert(key.into(), choice.into());
                fs::write(local.join(SETTINGS_FILE_NAME), serde_json::to_vec(&edited).unwrap()).unwrap();
                let saved = open();
                assert_eq!(saved.settings().terminal_settings.extras[key], choice);
                if key == "renderer" { assert!(!saved.settings().terminal_settings.extras.contains_key("rendererType")); }
            }
            fs::write(local.join(SETTINGS_FILE_NAME), serde_json::to_vec(&previous).unwrap()).unwrap();
            let mut upgraded = open();
            let system = &upgraded.settings().extras["systemPrefs"];
            assert_eq!(system["showTrayIcon"], true);
            assert_eq!(system["globalHotkeyEnabled"], true);
            assert!(upgraded.log_application().is_none());
            let terminal = &upgraded.settings().terminal_settings.extras;
            assert_eq!(terminal["hibernateReplayChunkBytes"], 8192);
            assert_eq!(terminal["hibernatePreferWasmSerialize"], false);
            assert_eq!(terminal["rendererType"], "webgl");
            upgraded.update_settings(|s| { s.terminal_settings.extras.remove("hibernateReplayChunkBytes"); }).unwrap();
            let mut wire = netcatty_domain::models::SyncPayload::default();
            open().export_cloud_preferences(&mut wire).unwrap();
            assert_eq!(wire.raw_settings_json.unwrap()["terminalSettings"]["rendererType"], "webgl");
            assert!(!open().settings().terminal_settings.extras.contains_key("hibernateReplayChunkBytes"));
            return;
        }
        if case == "saved" || case == "explicit" {
            assert_eq!(settings.settings().ui_language, "fr");
            assert_eq!(settings.settings().extras["systemPrefs"]["other"], 42);
        } else if case != "reenabled" {
            assert!(!local.join(SETTINGS_FILE_NAME).exists());
        }
        if matches!(case.as_str(), "language" | "choose" | "enable") {
            settings
                .save_window_form(|s| {
                    s.ui_language = "fr".into();
                    s.extras.insert("systemPrefs".into(), json!({"other":42}));
                    if case != "language" {
                        s.extras.get_mut("systemPrefs").unwrap()["autoUpdateEnabled"] = true.into();
                    }
                })
                .unwrap();
        } else if matches!(case.as_str(), "saved" | "conflict" | "explicit") {
            settings
                .update_settings(|s| s.theme = "dark".into())
                .unwrap();
            assert_eq!(open().automatic_updates(), expected);
        }
        return;
    }
    // A process owns one installed profile. Restart rather than resetting global state.
    for (first, second) in [
        ("only", "hosts"),
        ("empty", ""),
        ("conflict", ""),
        ("control", ""),
        ("fresh", "late"),
        ("language", "saved"),
        ("choose", "explicit"),
        ("locked", ""),
        ("bad-lock", ""),
        ("broken", ""),
        ("string", ""),
        ("other", ""),
        ("enable", "reenabled"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("source");
        fs::create_dir_all(root.join("native")).unwrap();
        fs::write(root.join("fixture-only"), "Netcatty").unwrap();
        fs::write(dir.path().join("auto-update-pref.json"), OFF).unwrap();
        for case in [first, second].into_iter().filter(|s| !s.is_empty()) {
            let pref = root.join("auto-update-pref.json");
            let lock = root.join("app-lock-settings.json");
            match case {
                "fresh" | "language" | "choose" | "control" | "other" => (),
                "broken" => fs::write(&pref, "{").unwrap(),
                "string" => fs::write(&pref, r#"{"enabled":"false"}"#).unwrap(),
                _ => fs::write(&pref, OFF).unwrap(),
            }
            if case == "locked" {
                fs::write(&lock, r#"{"enabled":true}"#).unwrap();
            }
            if case == "bad-lock" {
                fs::write(&lock, "{").unwrap();
            }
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
