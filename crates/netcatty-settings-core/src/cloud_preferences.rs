//! Portable field selection and legacy value conversion, independent of profile storage.
use netcatty_domain::models::AppSettings;
use netcatty_domain::models::terminal_input::{
    DEFAULT_SHIFT_ENTER_TEXT, normalize_multiline_paste_confirm_min_lines,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const TOP: &[&str] = &[
    "accentMode",
    "autoCloseOnExitDefaultMigrated",
    "customAccent",
    "customCSS",
    "customKeyBindings",
    "customTerminalThemes",
    "darkUiThemeId",
    "defaultProxyProfileId",
    "disableTerminalFontZoom",
    "editorWordWrap",
    "followAppTerminalTheme",
    "hostClickBehavior",
    "lightUiThemeId",
    "localShellSidePanelAutoOpen",
    "localShellSidePanelAutoOpenTab",
    "noteCodeFontSize",
    "noteFontFamily",
    "noteFontSize",
    "sftpAutoOpenSidebar",
    "sftpAutoSync",
    "sftpDefaultViewMode",
    "sftpDoubleClickBehavior",
    "sftpFollowTerminalCwd",
    "sftpGlobalBookmarks",
    "sftpShowHiddenFiles",
    "sftpSkipUnchanged",
    "sftpTreeDoubleClickBehavior",
    "sftpUseCompressedUpload",
    "sftpUsePackedDownload",
    "shellOnlyTabNumberShortcuts",
    "showHostTreeSidebar",
    "showOnlyUngroupedHostsInRoot",
    "showRecentHosts",
    "showSftpTab",
    "showTabNumberBadges",
    "terminalFontFamily",
    "terminalFontSize",
    "terminalSidePanelAutoOpen",
    "terminalSidePanelAutoOpenTab",
    "terminalTheme",
    "terminalThemeDark",
    "terminalThemeLight",
    "theme",
    "uiFontFamilyId",
    "uiLanguage",
    "workspaceFocusStyle",
];
pub const TERMINAL: &[&str] = &[
    "startupCommandDelayMs",
    "scrollback",
    "drawBoldInBrightColors",
    "terminalEmulationType",
    "fontLigatures",
    "fontSmoothing",
    "fontWeight",
    "fontWeightBold",
    "fallbackFont",
    "linePadding",
    "cursorShape",
    "cursorBlink",
    "cursorBarWidth",
    "highlightCursorLine",
    "minimumContrastRatio",
    "altAsMeta",
    "optionArrowWordJump",
    "shiftEnterNewlineEnabled",
    "shiftEnterNewlineText",
    "shiftEnterForceText",
    "kittyKeyboardProtocolEnabled",
    "scrollOnInput",
    "scrollOnOutput",
    "scrollOnKeyPress",
    "scrollOnPaste",
    "smoothScrolling",
    "rightClickBehavior",
    "rightClickLongPressMenu",
    "showContextMenuOverFullscreenApps",
    "middleClickBehavior",
    "copyOnSelect",
    "normalizeTextOnCopy",
    "middleClickPaste",
    "wordSeparators",
    "linkModifier",
    "keywordHighlightEnabled",
    "keywordHighlightRules",
    "keepaliveInterval",
    "keepaliveCountMax",
    "disableBracketedPaste",
    "clearWipesScrollback",
    "autoUploadClipboardImageOnPaste",
    "confirmBeforeMultilinePaste",
    "multilinePasteConfirmMinLines",
    "preserveSelectionOnInput",
    "forcePromptNewLine",
    "osc52Clipboard",
    "oscNotifications",
    "dynamicTabTitleMode",
    "tabDoubleClickBehavior",
    "autoCloseOnExit",
    "disconnectedNoticeMode",
    "showHostInfoBar",
    "hostInfoBarTitleMode",
    "showServerStats",
    "serverStatsRefreshInterval",
    "systemManagerProcessRefreshInterval",
    "systemManagerTmuxRefreshInterval",
    "systemManagerDockerListRefreshInterval",
    "systemManagerDockerStatsRefreshInterval",
    "rendererType",
    "inlineImagesEnabled",
    "inlineImageKittyEnabled",
    "inlineImageSixelEnabled",
    "inlineImageIipEnabled",
    "autocompleteEnabled",
    "autocompleteGhostText",
    "autocompletePopupMenu",
    "autocompleteDebounceMs",
    "autocompleteMinChars",
    "autocompleteMaxSuggestions",
    "autocompleteHistoryScope",
    "autocompleteShowSnippets",
];

// Credential fields are sealed in the snapshot and become portable only when
// an unlocked sync job collects a payload. External agent paths stay local.
const AI_PREFERENCES: &[&str] = &[
    "providers",
    "webSearchConfig",
    "activeProviderId",
    "activeModelId",
    "globalPermissionMode",
    "toolIntegrationMode",
    "defaultAgentId",
    "commandTimeout",
    "responseIdleTimeout",
    "maxIterations",
    "toolOutputMaxChars",
    "agentModelMap",
    "agentProviderMap",
    "agentThinkingMap",
    "quickMessages",
    "showTerminalSelectionAction",
    "commandBlocklist",
];
pub type Fields = BTreeMap<String, Value>;

// A matching agent ID on another machine need not identify the same executable.
const LOCAL_AI: &[&str] = &[
    "globalPermissionMode", "hostPermissions", "commandBlocklist", "toolIntegrationMode",
    "externalAgents", "defaultAgentId", "agentProviderMap", "agentModelMap", "agentThinkingMap",
];

/// Replay portable values, but don't replay an already observed grant after local revocation.
pub fn reset_restore_baseline(prior: &mut Fields) {
    prior.retain(|field, _| field.strip_prefix("ai/").is_some_and(|key| LOCAL_AI.contains(&key)));
}

/// Local backups are preference patches, not consent to change tool authority.
/// Carry live fields into the published snapshot: a previous restore may still
/// be visible only through vault.json, with no matching settings.json write.
pub fn prepare_local_restore(live: Option<&Value>, incoming: &mut Option<Value>) {
    let mut wire = incoming.take().unwrap_or_else(|| Value::Object(Map::new()));
    normalize_preference_wire(&mut wire);
    if let Some(fields) = wire.as_object_mut() {
        for key in ["syncConfig", "syncPrefs", "cloudProviderConnections", "externalMcpEnabled"] {
            fields.remove(key);
        }
    }
    if let Some(ai) = wire.get_mut("ai").and_then(Value::as_object_mut) {
        for &key in LOCAL_AI {
            ai.remove(key);
        }
        if ai.is_empty() {
            wire.as_object_mut().unwrap().remove("ai");
        }
    }
    if let Some(live) = live {
        let supplied = read_fields(&wire, false);
        for (field, value) in read_fields(live, false) {
            if !supplied.contains_key(&field) {
                put(&mut wire, &field, value, false);
            }
        }
    }
    *incoming = wire.as_object().is_some_and(|obj| !obj.is_empty()).then_some(wire);
}

fn native_key(wire: &str) -> &str {
    match wire {
        "customCSS" => "customCss",
        other => other,
    }
}

/// Resolve compatibility pairs inside one payload, before merging local defaults.
/// A local migration marker cannot turn another device's old default into consent.
pub fn normalize_preference_wire(json: &mut Value) {
    // Ignore malformed remote values instead of overriding this device's choice.
    if let Some(fields) = json.as_object_mut() {
        if fields.get("sftpTreeDoubleClickBehavior").is_some_and(|v| !AppSettings::valid_tree_double_click(v)) {
            fields.remove("sftpTreeDoubleClickBehavior");
        }
    }
    let migrated = json.get("autoCloseOnExitDefaultMigrated") == Some(&Value::Bool(true));
    if !migrated {
        if let Some(fields) = json.as_object_mut() {
            fields.remove("autoCloseOnExitDefaultMigrated");
        }
    }
    let Some(term) = json.get_mut("terminalSettings").and_then(Value::as_object_mut) else {
        return;
    };
    // Canonicalize only fields present in this patch. Missing keys must keep
    // the local preference, even when the remote settings object exists.
    if term.get("rendererType").and_then(Value::as_str) == Some("canvas") {
        term.insert("rendererType".into(), "dom".into());
    }
    if let Some(lines) = term.get_mut("multilinePasteConfirmMinLines") {
        *lines = normalize_multiline_paste_confirm_min_lines(lines.as_f64()).into();
    }
    if let Some(text) = term.get_mut("shiftEnterNewlineText") {
        if !text.is_string() {
            *text = DEFAULT_SHIFT_ENTER_TEXT.into();
        }
    }
    match term.get("middleClickBehavior").and_then(Value::as_str) {
        Some(action @ ("paste" | "disabled" | "context-menu")) => {
            let paste = action == "paste";
            term.insert("middleClickPaste".into(), paste.into());
        }
        None if !term.contains_key("middleClickBehavior") => {
            if let Some(paste) = term.get("middleClickPaste").and_then(Value::as_bool) {
                let action = if paste { "paste" } else { "disabled" };
                term.insert("middleClickBehavior".into(), action.into());
            }
        }
        _ => {}
    }
    if !migrated && term.get("autoCloseOnExit") == Some(&Value::Bool(true)) {
        term.insert("autoCloseOnExit".into(), false.into());
        json["autoCloseOnExitDefaultMigrated"] = true.into();
    }
}

pub fn read_fields(json: &Value, native: bool) -> Fields {
    let mut fields = Fields::new();
    for &field in TOP {
        let key = if native { native_key(field) } else { field };
        if let Some(value) = json.get(key) {
            if field == "sftpTreeDoubleClickBehavior" && !AppSettings::valid_tree_double_click(value) {
                continue;
            }
            fields.insert(field.into(), value.clone());
        }
    }
    for (parent, keys) in [("terminalSettings", TERMINAL), ("ai", AI_PREFERENCES)] {
        if let Some(object) = json.get(parent) {
            for &field in keys {
                if let Some(value) = object.get(field) {
                    fields.insert(format!("{parent}/{field}"), value.clone());
                }
            }
        }
    }
    fields
}

pub fn put(target: &mut Value, path: &str, value: Value, native: bool) {
    if let Some((parent, key)) = path.split_once('/') {
        if !target[parent].is_object() {
            target[parent] = Value::Object(Map::new());
        }
        target[parent][key] = value;
    } else {
        let value = if native
            && path == "defaultProxyProfileId"
            && value.as_str().is_some_and(|s| s.trim().is_empty())
        {
            Value::Null
        } else {
            value
        };
        target[if native { native_key(path) } else { path }] = value;
    }
}

pub fn apply_changes(
    original: &AppSettings,
    prior: &Fields,
    next: &Fields,
) -> serde_json::Result<AppSettings> {
    let changes = next
        .iter()
        .filter(|(field, value)| prior.get(*field) != Some(*value));
    let mut effective = serde_json::to_value(original)?;
    for (field, value) in changes.clone() {
        put(&mut effective, field, value.clone(), true);
    }
    if let Ok(settings) = serde_json::from_value(effective) {
        return Ok(settings);
    }
    // One malformed legacy value must not discard valid changes on either side of it.
    let mut last = original.clone();
    for (field, value) in changes {
        let mut json = serde_json::to_value(&last)?;
        put(&mut json, field, value.clone(), true);
        if let Ok(valid) = serde_json::from_value(json) {
            last = valid;
        }
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_restore_cannot_select_a_matching_executable_or_replay_revoked_access() {
        let mut local = AppSettings::default();
        local.ai.extras.insert("externalAgents".into(), json!([
            {"id":"same","enabled":true,"acpCommand":"synthetic"}
        ]));
        local.ai.global_permission_mode = "observer".into();
        for account in [Value::Null, json!("B")] {
            local.extras.insert("syncConfig".into(), account.clone());
            let mut source = Some(json!({"theme":"dark", "externalMcpEnabled":true,
                "syncConfig":"A", "ai":{"defaultAgentId":"same", "externalAgents":[{}],
                "agentProviderMap":{"same":"other"}, "agentModelMap":{"same":"other"},
                "agentThinkingMap":{"same":"high"}, "toolIntegrationMode":"mcp"}}));
            let live = json!({"ai":{"globalPermissionMode":"auto","defaultAgentId":"same"}});
            let mut fresh = source.clone();
            prepare_local_restore(None, &mut fresh);
            assert_eq!(fresh, Some(json!({"theme":"dark"})));
            let mut prior = read_fields(&live, false);
            reset_restore_baseline(&mut prior);
            prepare_local_restore(Some(&live), &mut source);
            let next = read_fields(source.as_ref().unwrap(), false);
            let cold = apply_changes(&local, &prior, &next).unwrap();
            assert_eq!(cold.ai.default_agent_id(), "catty");
            assert_eq!(cold.ai.global_permission_mode, "observer");
            assert_eq!(cold.ai.extras, local.ai.extras);
            assert_eq!(cold.extras["syncConfig"], account);
            assert!(!cold.external_mcp_enabled);
            assert_eq!(cold.theme, "dark");
        }
    }

    #[test]
    fn local_restore_keeps_only_target_agent_bindings_across_retries() {
        let source = json!({"terminalFontSize":23,"ai":{"defaultAgentId":"codex",
            "agentProviderMap":{"codex":"source"},"agentModelMap":{"codex":"source-model"},
            "agentThinkingMap":{"codex":"high"}}});
        for ai in [json!({}), json!({"defaultAgentId":"catty","agentProviderMap":{"codex":"target"},
            "agentModelMap":{"codex":"target-model"},"agentThinkingMap":{"codex":"low"}}),
            json!({"agentProviderMap":{},"agentModelMap":{},"agentThinkingMap":{}})] {
            let mut live = json!({"ai":ai});
            for _ in 0..2 {
                let mut incoming = Some(source.clone());
                prepare_local_restore(Some(&live), &mut incoming);
                live = incoming.unwrap();
                assert_eq!(live["terminalFontSize"], 23);
                assert_eq!(live.get("ai").cloned().unwrap_or_else(|| json!({})), ai);
            }
        }
    }

    #[test]
    fn local_restore_retains_unwritten_preferences_and_never_imports_authority() {
        let live = json!({"terminalFontSize":23,"ai":{"globalPermissionMode":"observer",
            "commandBlocklist":["blocked"],"toolIntegrationMode":"skills"}});
        let source = json!({"theme":"dark","ai":{"globalPermissionMode":"auto",
            "commandBlocklist":[],"hostPermissions":[{"allow":true}],"toolIntegrationMode":"mcp"}});
        let mut incoming = Some(source.clone());
        prepare_local_restore(Some(&live), &mut incoming);
        let wire = incoming.unwrap();
        assert_eq!(wire["ai"], live["ai"]);
        let cold = apply_changes(&AppSettings::default(), &Fields::new(), &read_fields(&wire, false)).unwrap();
        assert_eq!(cold.ai.global_permission_mode, "observer");
        assert_eq!(cold.terminal_font_size, 23.);
        assert_eq!(cold.theme, "dark");
        let mut retry = Some(source.clone());
        prepare_local_restore(Some(&wire), &mut retry);
        assert_eq!(retry.as_ref(), Some(&wire));
        let mut absent = None;
        prepare_local_restore(Some(&live), &mut absent);
        assert_eq!(absent, Some(live));
        let mut fresh = Some(source);
        prepare_local_restore(None, &mut fresh);
        assert_eq!(fresh, Some(json!({"theme":"dark"})));
    }

    #[test]
    fn tree_double_click_sync_ignores_bad_values_and_keeps_other_changes() {
        let local = AppSettings {
            sftp_tree_double_click_behavior: "expand".into(),
            ..Default::default()
        };
        for value in [json!("open"), json!("transfer"), json!(1), json!(null), json!("")] {
            let mut wire = json!({"sftpTreeDoubleClickBehavior":value, "sftpShowHiddenFiles":true});
            let next = read_fields(&wire, false);
            let applied = apply_changes(&local, &Fields::new(), &next).unwrap();
            assert_eq!(applied.sftp_tree_double_click_behavior, "expand");
            assert!(applied.sftp_show_hidden_files);
            normalize_preference_wire(&mut wire);
            assert_eq!(wire, json!({"sftpShowHiddenFiles":true}));
        }
        for mode in ["navigate", "expand"] {
            let mut wire = json!({"sftpTreeDoubleClickBehavior":mode});
            normalize_preference_wire(&mut wire);
            let next = read_fields(&wire, false);
            assert_eq!(next["sftpTreeDoubleClickBehavior"], mode);
            assert_eq!(apply_changes(&local, &Fields::new(), &next).unwrap().sftp_tree_double_click_behavior, mode);
        }
    }

    #[test]
    fn terminal_migration_uses_only_the_incoming_choice_and_preserves_siblings() {
        for (marker, expected) in [(json!(null), false), (json!(false), false), (json!(true), true)] {
            let mut wire = json!({"autoCloseOnExitDefaultMigrated":marker,
                "terminalSettings":{"autoCloseOnExit":true, "scrollback":9500,
                    "middleClickBehavior":"context-menu","middleClickPaste":true}});
            normalize_preference_wire(&mut wire);
            assert_eq!(wire["terminalSettings"]["autoCloseOnExit"], expected);
            assert_eq!(wire["autoCloseOnExitDefaultMigrated"], true);
            assert_eq!(wire["terminalSettings"]["middleClickPaste"], false);
            assert_eq!(wire["terminalSettings"]["scrollback"], 9500);
            let again = wire.clone();
            normalize_preference_wire(&mut wire);
            assert_eq!(wire, again);
        }
    }

    #[test]
    fn projection_maps_native_css_and_excludes_device_fields() {
        let native = json!({"customCss":"a{}", "windowOpacity":0.6,
            "terminalSettings":{"scrollback":7345,"unknown":true},
            "ai":{"agentModelMap":{"catty":"model"},"externalAgents":["local"]}});
        let mut wire = json!({"terminalSettings":null});
        for (path, value) in read_fields(&native, true) {
            put(&mut wire, &path, value, false);
        }
        assert_eq!(
            wire,
            json!({"customCSS":"a{}", "terminalSettings":{"scrollback":7345},
            "ai":{"agentModelMap":{"catty":"model"}}})
        );
        let applied = apply_changes(
            &AppSettings::default(),
            &Fields::new(),
            &read_fields(&wire, false),
        )
        .unwrap();
        assert_eq!(applied.custom_css.as_deref(), Some("a{}"));
        assert_eq!(applied.terminal_settings.scrollback, 7345);
    }

    #[test]
    fn invalid_legacy_values_keep_local_overrides_and_valid_siblings() {
        let mut local = AppSettings::default();
        local.default_proxy_profile_id = Some("old".into());
        local.theme = "light".into();
        local.terminal_font_size = 19.;
        let prior = read_fields(&json!({"theme":"dark"}), false);
        let next = read_fields(
            &json!({"theme":"dark", "customCSS":"b{}", "defaultProxyProfileId":"  ",
            "terminalFontSize":"invalid", "terminalSettings":{"scrollback":8765,"cursorBlink":[]}}),
            false,
        );
        let applied = apply_changes(&local, &prior, &next).unwrap();
        assert_eq!(applied.theme, "light");
        assert_eq!(applied.default_proxy_profile_id, None);
        assert_eq!(applied.custom_css.as_deref(), Some("b{}"));
        assert_eq!(applied.terminal_font_size, 19.);
        assert_eq!(
            applied.terminal_settings.cursor_blink,
            local.terminal_settings.cursor_blink
        );
        assert_eq!(applied.terminal_settings.scrollback, 8765);
    }
}
