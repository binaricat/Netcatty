use super::*;
use serde_json::json;
const EXIT_MIGRATED: &str = "netcatty_term_auto_close_exit_migrated_v1";
const SHIFT_MIGRATED: &str = "netcatty_term_shift_enter_newline_migrated_v1";

fn imported(value: Value, migrated: bool) -> TerminalSettings {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let raw = value.to_string();
    let mut data = vec![(TERMINAL, raw.as_str())];
    if migrated {
        data.extend([(EXIT_MIGRATED, "true"), (SHIFT_MIGRATED, "true")]);
    }
    super::super::db::install_fixture(&root, &data);
    let mut settings = AppSettings::default();
    let db = Db::open(&root).unwrap();
    seed(&db, &mut settings).unwrap();
    assert_eq!(db.read(TERMINAL).unwrap(), Some(raw));
    assert_eq!(db.read(EXIT_MIGRATED).unwrap().is_some(), migrated);
    assert_eq!(db.read(SHIFT_MIGRATED).unwrap().is_some(), migrated);
    drop(db);
    std::fs::remove_dir_all(&root).unwrap();
    settings.terminal_settings
}

#[test]
fn adopts_desktop_terminal_settings_and_supported_extensions() {
    let prefs = imported(
        json!({
            "fontWeight": 500, "cursorShape":"bar", "cursorBarWidth": 8,
            "clearWipesScrollback": false, "preserveSelectionOnInput":true,
            "copyOnSelect":true,"middleClickPaste":false, "shiftEnterNewlineText":"custom",
            "contextChipsEnabled":false,"linkBrowser":"system","inlineImagesEnabled":true,
            "inlineImageSequenceLimitMb":100,"systemManagerTmuxRefreshInterval":5,
            "autocompleteGhostText":true,"autocompletePopupMenu":true,"autocompleteMaxSuggestions":8,
            "unknownDesktopOnlyField": true
        }),
        false,
    );
    assert_eq!(prefs.font_weight, 500);
    assert_eq!(prefs.cursor_shape, "bar");
    assert_eq!(prefs.cursor_bar_width, 4.);
    assert!(
        !prefs.clear_wipes_scrollback && prefs.preserve_selection_on_input && prefs.copy_on_select
    );
    assert_eq!(prefs.middle_click_action(), "disabled");
    assert_eq!(prefs.shift_enter_newline_text, "custom");
    assert_eq!(prefs.extras["contextChipsEnabled"], false);
    assert_eq!(prefs.extras["linkBrowser"], "system");
    assert_eq!(prefs.extras["systemManagerTmuxRefreshInterval"], 5);
    assert!(ImageOptions::read(&prefs.extras).enabled);
    assert_eq!(ImageOptions::read(&prefs.extras).sequence_mb, 64);
    assert!(!prefs.autocomplete_ghost_text);
    assert_eq!(prefs.extras["autocompleteMaxSuggestions"], 50);
    assert!(!prefs.extras.contains_key("unknownDesktopOnlyField"));
}

#[test]
fn explicit_terminal_settings_ignore_absent_or_present_markers() {
    for previous in ["\\n", "\n"] {
        let data = json!({"autoCloseOnExit":true,"shiftEnterNewlineText":previous});
        let prefs = imported(data.clone(), false);
        assert!(prefs.auto_close_on_exit);
        assert_eq!(prefs.shift_enter_newline_text, previous);
        let prefs = imported(data, true);
        assert!(prefs.auto_close_on_exit);
        assert_eq!(prefs.shift_enter_newline_text, previous);
    }
}

#[test]
fn malformed_fields_do_not_discard_unrelated_policies() {
    let prefs = imported(
        json!({
            "cursorBlink":"invalid","localShell":null,"localShellArgs":["ignored"],
            "keywordHighlightRules":[null,{"id":"custom","label":"Test","patterns":["foo"],"color":"#abcdef","enabled":false}],
            "dynamicTabTitleMode":"invalid","osc52Clipboard":"off","scrollOnInput":false,
            "middleClickPaste":false,"middleClickBehavior":"context-menu",
            "multilinePasteConfirmMinLines":8.7
        }),
        false,
    );
    assert!(prefs.cursor_blink && prefs.local_shell_args.is_empty());
    assert_eq!(prefs.keyword_highlight_rules[0].id, "custom");
    assert!(!prefs.keyword_highlight_rules[0].enabled);
    assert_eq!(prefs.dynamic_tab_title_mode, "agent");
    assert_eq!(prefs.osc52_clipboard, "off");
    assert!(!prefs.scroll_on_input);
    assert_eq!(prefs.middle_click_action(), "context-menu");
    assert_eq!(prefs.multiline_paste_confirm_min_lines, 9);
    assert_eq!(imported(Value::Null, false), TerminalSettings::default());
}

#[test]
fn toolbar_and_encoding_are_local_and_independent_of_terminal_defaults() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let key = crate::terminal_encoding::create_terminal_encoding_storage_key(
        Some("fixture 8"),
        None,
        None,
        None,
        None,
    );
    let invalid = format!("{key}X");
    let containers = "netcatty_container_runtime_v1";
    let directory = "netcatty_terminal_ymodem_send_dir_v1";
    let saved = json!({
        "a":{"source":"kubernetes","context":"demo","namespace":"test","engine":"podman","unknown":1},
        "b":{"source":"docker","engine":"invalid","namespace":4},
        "c":{"source":"other"},
        "":{"source":"nerdctl"}
    }).to_string();
    let width = "netcatty_workspace_focus_sidebar_width";
    let toolbar = "netcatty_terminal_toolbar_layout_v1";
    let raw = r#"{"order":["encoding","search"],"placement":{"encoding":"show","scripts":"hide"}}"#;
    super::super::db::install_fixture(
        &root,
        &[
            ("netcatty_network_device_suggest_handled_v1:路由 1", "true"),
            ("netcatty_network_device_suggest_handled_v1:router", "false"),
            (containers, &saved),
            (directory, root.to_str().unwrap()),
            (toolbar, raw),
            (width, "293.75"),
            (&key, "gb18030"),
            (&invalid, "GBK"),
        ],
    );
    let db = Db::open(&root).unwrap();
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    seed_toolbar(&db, &mut initial).unwrap();
    assert!(read_device_tip(&db,"路由 1").unwrap());
    assert!(!read_device_tip(&db,"router").unwrap());
    assert!(!read_device_tip(&db,"other").unwrap());
    assert!(!initial.local_ui.contains_key("netcatty_network_device_suggest_handled_v1:路由 1"));
    assert_eq!(initial.local_ui[containers], json!({
        "a":{"source":"kubernetes","context":"demo","namespace":"test","engine":"podman"},
        "b":{"source":"docker"}
    }));
    assert_eq!(initial.local_ui[directory], root.to_str().unwrap());
    assert!(!initial.settings.extras.contains_key(containers));
    assert!(!initial.settings.extras.contains_key(directory));
    assert_eq!(initial.local_ui[toolbar]["placement"]["encoding"], "show");
    assert!(!initial.settings.extras.contains_key(toolbar));
    assert_eq!(initial.local_ui[width], "293.75");
    assert_eq!(db.read(width).unwrap().as_deref(), Some("293.75"));
    assert!(!initial.settings.extras.contains_key(width));
    assert_eq!(
        read_encoding(&db, &key).unwrap().as_deref(),
        Some("gb18030")
    );
    assert_eq!(read_encoding(&db, &invalid).unwrap(), None);
    assert_eq!(db.read(toolbar).unwrap().as_deref(), Some(raw));
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn snapshot_host_preferences_keep_encoded_ids_separate_from_raw_tip_ids() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let id = "路由 1";
    let key = "netcatty_terminal_encoding_by_host_v1:%E8%B7%AF%E7%94%B1%201";
    let tip = "netcatty_network_device_suggest_handled_v1:路由 1";
    super::super::db::install_fixture(
        &root,
        &[
            (key, "gb18030"),
            (tip, "true"),
            ("netcatty_terminal_encoding_by_host_v1:skipped", "utf-8"),
            ("netcatty_network_device_suggest_handled_v1:skipped", "true"),
        ],
    );
    let db = Db::open(&root).unwrap();
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    seed_host_preferences(&db, &[], &mut initial).unwrap();
    assert!(initial.local_ui.is_empty());
    let host = crate::models::Host {
        id: id.into(),
        hostname: "lab.invalid".into(),
        charset: Some("UTF-8".into()),
        ..Default::default()
    };
    seed_host_preferences(&db, &[host], &mut initial).unwrap();
    assert_eq!(initial.local_ui.len(), 2);
    assert_eq!(initial.local_ui[tip], true);
    assert_eq!(
        initial.local_ui["netcatty_terminal_encoding_by_host_v1"],
        json!({(key): "gb18030"})
    );
    assert_eq!(db.read(key).unwrap().as_deref(), Some("gb18030"));
    assert_eq!(db.read(tip).unwrap().as_deref(), Some("true"));
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
