use super::*;
use serde_json::json;

fn imported(scheme: &str, raw: &str) -> AppSettings {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    super::super::db::install_fixture(&dir, &[(SCHEME, scheme), (BINDINGS, raw)]);
    let db = Db::open(&dir).unwrap();
    let mut settings = AppSettings::default();
    seed(&db, &mut settings).unwrap();
    assert_eq!(db.read(SCHEME).unwrap().as_deref(), Some(scheme));
    assert_eq!(db.read(BINDINGS).unwrap().as_deref(), Some(raw));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
    settings
}

#[test]
fn legacy_and_revisioned_shortcuts_keep_secondary_chords_and_per_platform_disables() {
    let map = json!({
        "quick-switch":{"pc":"Disabled","mac":"⌘ + K","extra":[{"pc":"Ctrl + F9"},{"mac":"⌘ + F9","pc":"Alt + J"}]},
        "sftp-rename":{"extra":[{"pc":"F9"}]},
        "switch-tab-1-9":{"pc":"Alt + [1...9]"}
    });
    for (scheme, raw) in [
        ("mac", map.clone()),
        (
            "pc",
            json!({"version":3,"origin":"synthetic","bindings":map}),
        ),
        (
            "disabled",
            json!({"__netcattySyncVersion":4,"__netcattySyncOrigin":"synthetic","bindings":map}),
        ),
    ] {
        let settings = imported(scheme, &raw.to_string());
        assert_eq!(settings.extras["hotkeyScheme"], scheme);
        assert_eq!(
            serde_json::to_value(&settings.custom_key_bindings).unwrap(),
            map
        );
        let mut stored = json!({"settings":settings});
        crate::storage::electron::pack_settings(&mut stored).unwrap();
        crate::storage::electron::unpack_settings(&mut stored).unwrap();
        let reopened: AppSettings = serde_json::from_value(stored["settings"].take()).unwrap();
        assert_eq!(reopened.extras["hotkeyScheme"], scheme);
        assert_eq!(reopened.custom_key_bindings, settings.custom_key_bindings);
    }
}

#[test]
fn invalid_shortcut_data_cannot_discard_valid_platforms_or_change_scheme() {
    let settings = imported(
        "invalid",
        r#"{"copy":{"mac":true,"pc":"Ctrl + F2","extra":[null,{"pc":false,"mac":"⌘ + F2"}]},"missing":1}"#,
    );
    assert!(!settings.extras.contains_key("hotkeyScheme"));
    assert_eq!(
        serde_json::to_value(settings.custom_key_bindings).unwrap(),
        json!({"copy":{"pc":"Ctrl + F2","extra":[{"mac":"⌘ + F2"}]}})
    );
    for raw in [
        "",
        "[]",
        "{",
        "null",
        r#"{"origin":"test","version":4,"bindings":null}"#,
    ] {
        let prefs = imported("disabled", raw);
        assert_eq!(prefs.extras["hotkeyScheme"], "disabled");
        assert!(prefs.custom_key_bindings.is_empty());
    }
}
