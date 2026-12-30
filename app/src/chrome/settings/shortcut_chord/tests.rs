use super::{matches_saved_snippet_shortcut, resolve_shortcuts};
use crate::chrome::settings::{active_shortcut_for_keystroke, HotkeyScheme};
use gpui_kit::Keystroke;
use netcatty_domain::models::AppSettings;

#[cfg(target_os = "macos")]
#[test]
fn mac_portable_bracket_shortcuts_survive_reopen_and_scheme_reset() {
    use crate::runtime::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
    use serde_json::json;

    // Electron syncPayload.ts exports the bindings map, not its localStorage envelope.
    for (default_id, bracket, brace, event) in [
        ("prev-tab", "[", "{", "cmd-{"),
        ("next-tab", "]", "}", "cmd-}"),
    ] {
        let folded = Keystroke::parse(event).unwrap();
        let mut shifted = folded.clone();
        shifted.modifiers.shift = true;
        let action = |runtime: &SettingsRuntime, event: &Keystroke| {
            active_shortcut_for_keystroke(Some(runtime.settings()), event).map(|(id, _)| id)
        };
        for (label, claims_default) in [
            (format!("⌘ + Shift + {bracket}"), true),
            (format!("⌘ + Shift + {brace}"), false),
            (format!("⌘ + {brace}"), true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            let payload = json!({
                "hosts": [], "keys": [], "snippets": [], "syncedAt": 1,
                "settings": {"customKeyBindings": {"quick-switch": {"mac": label, "pc": "Ctrl + F9"}}}
            });
            VaultRuntime::open_in_dir(dir.path().into(), true)
                .unwrap()
                .import_official_backup(&payload.to_string(), None)
                .unwrap();
            for _ in 0..2 {
                let runtime = open();
                let binding = &runtime.settings().custom_key_bindings["quick-switch"];
                assert_eq!(binding.mac.as_ref(), Some(&label));
                let owner = if claims_default {
                    "quick-switch"
                } else {
                    default_id
                };
                assert_eq!(action(&runtime, &folded), Some(owner), "{label}");
                assert_eq!(
                    action(&runtime, &shifted),
                    (!claims_default).then_some("quick-switch"),
                    "{label}"
                );
            }
            open()
                .reset_shortcut_for_scheme("quick-switch", true)
                .unwrap();
            let reopened = open();
            let binding = &reopened.settings().custom_key_bindings["quick-switch"];
            assert_eq!(binding.mac, None);
            assert_eq!(binding.pc.as_deref(), Some("Ctrl + F9"));
            assert_eq!(action(&reopened, &folded), Some(default_id));
            assert_eq!(action(&reopened, &shifted), None);
        }

        // Two explicit labels survive even when macOS delivers only one folded event.
        let dir = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let bindings = json!({
            "next-tab": {"mac": format!("⌘ + Shift + {bracket}")},
            "quick-switch": {"mac": format!("⌘ + {brace}")},
        });
        let payload = json!({"hosts": [], "keys": [], "snippets": [], "syncedAt": 1,
            "settings": {"customKeyBindings": bindings}});
        VaultRuntime::open_in_dir(dir.path().into(), true)
            .unwrap()
            .import_official_backup(&payload.to_string(), None)
            .unwrap();
        let mut runtime = open();
        for id in ["next-tab", "quick-switch"] {
            assert_eq!(
                runtime.settings().custom_key_bindings[id].mac.as_deref(),
                bindings[id]["mac"].as_str()
            );
        }
        assert_eq!(action(&runtime, &folded), Some("next-tab"));
        runtime.reset_shortcut_for_scheme("next-tab", true).unwrap();
        assert_eq!(action(&open(), &folded), Some("quick-switch"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_tab_brackets_respect_recorded_brace_overrides() {
    let mut settings = AppSettings::default();
    let action = |s: &AppSettings, key: &'static str| {
        active_shortcut_for_keystroke(Some(s), &Keystroke::parse(key).unwrap()).map(|(id, _)| id)
    };
    assert_eq!(action(&settings, "cmd-{"), Some("prev-tab"));
    assert_eq!(action(&settings, "cmd-}"), Some("next-tab"));
    assert_ne!(action(&settings, "cmd-["), Some("prev-tab"));
    settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
        "quick-switch": {"mac": "⌘ + {"}, "next-tab": {"mac": "Disabled"}
    }))
    .unwrap();
    assert_eq!(action(&settings, "cmd-{"), Some("quick-switch"));
    assert_eq!(action(&settings, "cmd-}"), None);
}

#[test]
fn saved_snippet_shortcut_matches_modifiers_in_any_order_and_only_in_its_scheme() {
    let chord = Keystroke::parse("ctrl-shift-f10").unwrap();
    assert!(matches_saved_snippet_shortcut(
        "Shift + Ctrl + F10",
        &chord,
        false
    ));
    assert!(!matches_saved_snippet_shortcut(
        "Shift + Ctrl + F10",
        &chord,
        true
    ));
    assert!(matches_saved_snippet_shortcut(
        "Shift + ⌃ + F10",
        &chord,
        true
    ));
    assert!(!matches_saved_snippet_shortcut(
        "Shift + ⌃ + F10",
        &chord,
        false
    ));
    assert!(!matches_saved_snippet_shortcut("Ctrl + F10", &chord, false));
}

#[test]
fn script_shortcut_conflicts_follow_active_schemes_extra_chords_and_patterns() {
    let mut settings = AppSettings::default();
    settings.extras.insert("hotkeyScheme".into(), "pc".into());
    settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
        "quick-switch": {"extra": [{"pc": "Ctrl + F"}]},
        "sftp-rename": {"extra": [{"pc": "Ctrl + Shift + F9", "mac": "⌘ + F9"}]},
    }))
    .unwrap();
    let find = |settings: &AppSettings, chord: &'static str| {
        active_shortcut_for_keystroke(Some(settings), &Keystroke::parse(chord).unwrap())
            .map(|(id, _)| id)
    };
    assert_eq!(find(&settings, "ctrl-f"), Some("quick-switch"));
    assert_eq!(find(&settings, "ctrl-shift-f9"), Some("sftp-rename"));
    assert_eq!(find(&settings, "f2"), Some("sftp-rename"));
    assert_eq!(find(&settings, "ctrl-4"), Some("switch-tab-1-9"));
    assert_eq!(find(&settings, "ctrl-alt-right"), Some("move-focus"));
    assert_eq!(find(&settings, "ctrl-alt-4"), None);

    settings.custom_key_bindings.remove("quick-switch");
    assert_eq!(find(&settings, "ctrl-f"), Some("search-terminal"));

    settings.extras.insert("hotkeyScheme".into(), "mac".into());
    assert_eq!(find(&settings, "cmd-f9"), Some("sftp-rename"));
    assert_eq!(find(&settings, "ctrl-shift-f9"), None);
    assert_eq!(find(&settings, "cmd-4"), Some("switch-tab-1-9"));

    settings
        .extras
        .insert("hotkeyScheme".into(), "disabled".into());
    assert_eq!(find(&settings, "cmd-f9"), None);
    assert_eq!(find(&settings, "f2"), None);
    assert_eq!(find(&settings, "cmd-4"), None);
}

#[test]
fn custom_chords_shadow_only_unmodified_defaults_in_the_same_scheme_and_catalog() {
    let file = [
        ("sftp-copy", "⌘ + C", "Ctrl + C"),
        ("sftp-rename", "F2", "F2"),
    ];
    let app = [("app-copy", "⌘ + C", "Ctrl + C")];
    let matches = |settings: &AppSettings,
                   scheme,
                   defaults: &[(&'static str, &'static str, &'static str)],
                   key: &'static str| {
        let key = Keystroke::parse(key).unwrap();
        resolve_shortcuts(Some(settings), scheme, defaults.iter().copied())
            .into_iter()
            .filter(|shortcut| {
                shortcut.key.as_ref().is_some_and(|binding| {
                    binding.key.eq_ignore_ascii_case(&key.key) && binding.modifiers == key.modifiers
                })
            })
            .map(|shortcut| shortcut.id)
            .collect::<Vec<_>>()
    };
    let mut settings = AppSettings::default();
    settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
        "sftp-rename": {"extra":[{"pc":"Ctrl + C"}]}
    }))
    .unwrap();
    assert_eq!(
        matches(&settings, HotkeyScheme::Pc, &file, "ctrl-c"),
        ["sftp-rename"]
    );
    assert_eq!(
        matches(&settings, HotkeyScheme::Mac, &file, "cmd-c"),
        ["sftp-copy"]
    );
    assert_eq!(
        matches(&settings, HotkeyScheme::Pc, &app, "ctrl-c"),
        ["app-copy"]
    );
    assert!(matches(&settings, HotkeyScheme::Disabled, &file, "ctrl-c").is_empty());
    settings.custom_key_bindings.insert(
        "sftp-copy".into(),
        serde_json::from_value(serde_json::json!({"pc":"Ctrl + C"})).unwrap(),
    );
    assert_eq!(
        matches(&settings, HotkeyScheme::Pc, &file, "ctrl-c"),
        ["sftp-copy", "sftp-rename"]
    );
}

#[test]
fn mismatched_scheme_modifiers_do_not_trigger_imported_shortcuts() {
    let mut settings = AppSettings::default();
    settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
        "quick-switch":{"mac":"Ctrl + F9","pc":"⌘ + F9","extra":[{"mac":"⌘ + F8","pc":"Ctrl + F8"}]}
    }))
    .unwrap();
    for (scheme, invalid, valid) in [("mac", "ctrl-f9", "cmd-f8"), ("pc", "cmd-f9", "ctrl-f8")] {
        settings.extras.insert("hotkeyScheme".into(), scheme.into());
        let find = |key| {
            active_shortcut_for_keystroke(Some(&settings), &Keystroke::parse(key).unwrap())
                .map(|b| b.0)
        };
        assert_eq!(find(invalid), None);
        assert_eq!(find(valid), Some("quick-switch"));
    }
}
