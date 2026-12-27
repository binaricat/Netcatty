//! Persist the same record names and JSON values as Electron's localStorage.
//! The native file is one atomic snapshot. Chromium never opens it.
use super::*;
use serde_json::{Map, Value};

pub const COLLECTIONS: &[(&str, &str)] = &[
    ("netcatty_hosts_v1", "hosts"),
    ("netcatty_keys_v1", "keys"),
    ("netcatty_groups_v1", "customGroups"),
    ("netcatty_group_configs_v1", "groupConfigs"),
    ("netcatty_snippets_v1", "snippets"),
    ("netcatty_snippet_packages_v1", "snippetPackages"),
    ("netcatty_notes_v1", "notes"),
    ("netcatty_note_groups_v1", "noteGroups"),
    ("netcatty_identities_v1", "identities"),
    ("netcatty_proxy_profiles_v1", "proxyProfiles"),
    ("netcatty_port_forwarding_v1", "portForwardingRules"),
    ("netcatty_known_hosts_v1", "knownHosts"),
    ("netcatty_monitor_panels_v1", "monitorPanels"),
    ("netcatty_ai_sessions_v1", "aiSessions"),
];
pub const HISTORY: &[(&str, &str)] = &[
    ("netcatty_connection_logs_v1", "connectionLogs"),
    ("netcatty_shell_history_v1", "shellHistory"),
];
pub const PREFERENCES: &[(&str, &str)] = &[
    ("netcatty_theme_v1", "theme"),
    ("netcatty_ui_language_v1", "uiLanguage"),
    ("netcatty_color_v1", "customAccent"),
    ("netcatty_accent_mode_v1", "accentMode"),
    ("netcatty_ui_theme_light_v1", "lightUiThemeId"),
    ("netcatty_ui_theme_dark_v1", "darkUiThemeId"),
    ("netcatty_ui_font_family_v1", "uiFontFamilyId"),
    ("netcatty_term_settings_v1", "terminalSettings"),
    ("netcatty_terminal_side_panel_auto_open_v1", "terminalSidePanelAutoOpen"),
    ("netcatty_terminal_side_panel_auto_open_tab_v1", "terminalSidePanelAutoOpenTab"),
    ("netcatty_local_shell_side_panel_auto_open_v1", "localShellSidePanelAutoOpen"),
    ("netcatty_local_shell_side_panel_auto_open_tab_v1", "localShellSidePanelAutoOpenTab"),
    ("netcatty_term_theme_v1", "terminalTheme"),
    ("netcatty_term_theme_dark_v1", "terminalThemeDark"),
    ("netcatty_term_theme_light_v1", "terminalThemeLight"),
    (
        "netcatty_term_follow_app_theme_v1",
        "followAppTerminalTheme",
    ),
    ("netcatty_term_font_family_v1", "terminalFontFamily"),
    ("netcatty_term_font_size_v1", "terminalFontSize"),
    ("netcatty_custom_key_bindings_v1", "customKeyBindings"),
    ("netcatty_custom_css_v1", "customCSS"),
];
pub const AI: &[(&str, &str)] = &[
    ("netcatty_ai_providers_v1", "providers"),
    ("netcatty_ai_active_provider_v1", "activeProviderId"),
    ("netcatty_ai_active_model_v1", "activeModelId"),
    ("netcatty_ai_web_search_v1", "webSearchConfig"),
];

fn invalid(msg: &str) -> DomainError {
    DomainError::Storage(msg.to_owned())
}

fn move_keys(
    from: &mut Map<String, Value>,
    to: &mut Map<String, Value>,
    keys: &[(&str, &str)],
    encode: bool,
) -> Result<(), DomainError> {
    for &(storage, field) in keys {
        let (src, dst) = if encode {
            (field, storage)
        } else {
            (storage, field)
        };
        if let Some(value) = from.remove(src) {
            if to.insert(dst.to_owned(), value).is_some() {
                return Err(invalid("Duplicate storage field"));
            }
        }
    }
    Ok(())
}

pub(super) fn pack(json: &mut Value) -> Result<(), DomainError> {
    let root = json
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid vault"))?;
    let mut local = Map::new();
    let payload = root
        .get_mut("payload")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Invalid vault payload"))?;
    move_keys(payload, &mut local, COLLECTIONS, true)?;
    move_keys(root, &mut local, HISTORY, true)?;
    // Preserve new fields written by a more recent native version.
    if let Some(other) = root.remove("localStorage") {
        let other = other
            .as_object()
            .ok_or_else(|| invalid("Invalid localStorage"))?;
        for (k, v) in other {
            if local.insert(k.clone(), v.clone()).is_some() {
                return Err(invalid("Duplicate localStorage field"));
            }
        }
    }
    root.insert("localStorage".into(), local.into());
    root.insert(
        "storageFormat".into(),
        Value::String("netcatty-local-v1".into()),
    );
    Ok(())
}

pub(super) fn unpack(json: &mut Value) -> Result<bool, DomainError> {
    let root = json
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid vault"))?;
    match root.remove("storageFormat") {
        None if !root.contains_key("localStorage") => return Ok(false),
        Some(Value::String(format)) if format == "netcatty-local-v1" => {}
        _ => return Err(invalid("Unrecognized local storage version")),
    }
    let Some(Value::Object(mut local)) = root.remove("localStorage") else {
        return Err(invalid("Missing localStorage"));
    };
    for required in [
        "netcatty_hosts_v1",
        "netcatty_keys_v1",
        "netcatty_snippets_v1",
        "netcatty_groups_v1",
    ] {
        if !local.get(required).is_some_and(Value::is_array) {
            return Err(invalid("Missing or invalid vault collection"));
        }
    }
    let payload = root
        .get_mut("payload")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Missing vault payload"))?;
    move_keys(&mut local, payload, COLLECTIONS, false)?;
    move_keys(&mut local, root, HISTORY, false)?;
    if !local.is_empty() {
        root.insert("localStorage".into(), local.into());
    }
    Ok(true)
}

pub fn pack_settings(json: &mut Value) -> Result<(), DomainError> {
    let prefs = json
        .get_mut("settings")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Missing settings"))?;
    let mut local = Map::new();
    move_keys(prefs, &mut local, PREFERENCES, true)?;
    json["localStorage"] = local.into();
    Ok(())
}
pub fn unpack_settings(json: &mut Value) -> Result<(), DomainError> {
    let Some(local) = json.as_object_mut().and_then(|r| r.remove("localStorage")) else {
        return Ok(());
    };
    let Value::Object(mut local) = local else {
        return Err(invalid("Invalid settings store"));
    };
    let prefs = json
        .get_mut("settings")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| invalid("Missing settings"))?;
    move_keys(&mut local, prefs, PREFERENCES, false)?;
    if !local.is_empty() {
        return Err(invalid("Settings require a newer version"));
    }
    Ok(())
}
