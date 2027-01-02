//! Write only edited fields, keeping the Chromium representation of untouched siblings.
use super::*;
use std::collections::HashMap;

const SETTINGS: &[(&str, &str)] = &[
    ("netcatty_http_network_proxy_v1", "networkProxy"),
    ("netcatty_global_default_proxy_profile_v1", "defaultProxyProfileId"),
    ("netcatty_hotkey_scheme_v1", "hotkeyScheme"),
    ("netcatty_custom_themes_v1", "customTerminalThemes"),
    ("netcatty_window_background_blur_v1", "windowBackgroundBlur"),
    ("netcatty_editor_word_wrap_v1", "editorWordWrap"),
    ("netcatty_show_sftp_tab_v1", "showSftpTab"),
    ("netcatty_shell_only_tab_number_shortcuts_v1", "shellOnlyTabNumberShortcuts"),
    ("netcatty_show_tab_number_badges_v1", "showTabNumberBadges"),
    ("netcatty_disable_terminal_font_zoom_v1", "disableTerminalFontZoom"),
    ("netcatty_workspace_focus_style_v1", "workspaceFocusStyle"),
    ("netcatty_show_recent_hosts_v1", "showRecentHosts"),
    ("netcatty_show_host_tree_sidebar_v1", "showHostTreeSidebar"),
    ("netcatty_host_click_behavior_v1", "hostClickBehavior"),
    ("netcatty_show_only_ungrouped_hosts_in_root_v1", "showOnlyUngroupedHostsInRoot"),
    ("netcatty_vault_notes_font_family_v1", "noteFontFamily"),
    ("netcatty_vault_notes_font_size_v1", "noteFontSize"),
    ("netcatty_vault_notes_code_font_size_v1", "noteCodeFontSize"),
    ("netcatty_external_editor_v1", "externalEditor"),
    ("netcatty_sftp_global_bookmarks_v1", "sftpGlobalBookmarks"),
    ("netcatty_sftp_show_hidden_files_v1", "sftpShowHiddenFiles"),
    ("netcatty_sftp_auto_sync_v1", "sftpAutoSync"),
    ("netcatty_sftp_use_packed_download_v1", "sftpUsePackedDownload"),
    ("netcatty_sftp_skip_unchanged_v1", "sftpSkipUnchanged"),
    ("netcatty_sftp_auto_open_sidebar_v1", "sftpAutoOpenSidebar"),
    ("netcatty_sftp_follow_terminal_cwd_v1", "sftpFollowTerminalCwd"),
    ("netcatty_sftp_use_compressed_upload_v1", "sftpUseCompressedUpload"),
    ("netcatty_sftp_double_click_behavior_v1", "sftpDoubleClickBehavior"),
    ("netcatty_sftp_tree_double_click_behavior_v1", "sftpTreeDoubleClickBehavior"),
    ("netcatty_sftp_default_view_mode_v1", "sftpDefaultViewMode"),
    ("netcatty_sftp_last_download_dir_v1", "lastDownloadDir"),
    ("netcatty_remote_desktop_auto_record_v1", "remoteDesktopAutoRecord"),
    ("netcatty_remote_desktop_recording_include_audio_v1", "remoteDesktopRecordingIncludeAudio"),
    ("netcatty_remote_desktop_recording_fps_v1", "remoteDesktopRecordingFps"),
    ("netcatty_remote_desktop_recording_max_mb_v1", "remoteDesktopRecordingMaxMb"),
    ("netcatty_remote_desktop_recording_retention_days_v1", "remoteDesktopRecordingRetentionDays"),
    ("netcatty_vault_keys_view_mode_v1", "netcatty_keychain_view_mode_v1"),
    ("netcatty_vault_proxy_profiles_view_mode_v1", "netcatty_proxies_view_mode_v1"),
    ("netcatty_vault_known_hosts_view_mode_v1", "netcatty_known_hosts_view_mode_v1"),
];

const AI_SETTINGS: &[(&str, &str)] = &[
    (chat::AGENTS, "externalAgents"),
    ("netcatty_ai_default_agent_v1", "defaultAgentId"),
    ("netcatty_ai_permission_mode_v1", "globalPermissionMode"),
    ("netcatty_ai_tool_integration_mode_v1", "toolIntegrationMode"),
    ("netcatty_ai_show_terminal_selection_action_v1", "showTerminalSelectionAction"),
    ("netcatty_ai_command_blocklist_v1", "commandBlocklist"),
    ("netcatty_ai_command_timeout_v1", "commandTimeout"),
    ("netcatty_ai_max_iterations_v1", "maxIterations"),
    ("netcatty_ai_tool_output_max_chars_v1", "toolOutputMaxChars"),
    ("netcatty_ai_session_message_cap_v1", "sessionMessageCap"),
    ("netcatty_ai_auto_llm_title_v1", "autoLlmTitle"),
    ("netcatty_ai_title_model_v1", "titleModel"),
    ("netcatty_ai_quick_messages_v1", "quickMessages"),
    ("netcatty_ai_response_idle_timeout_v1", "responseIdleTimeout"),
    ("netcatty_ai_agent_provider_map_v1", "agentProviderMap"),
    ("netcatty_ai_agent_model_map_v1", "agentModelMap"),
    ("netcatty_ai_agent_thinking_map_v1", "agentThinkingMap"),
];

const SYSTEM: &[(&str, &str)] = &[
    ("netcatty_restore_previous_session_v1", "restorePreviousSession"),
    ("netcatty_restore_terminal_cwd_v1", "restoreTerminalCwd"),
    ("netcatty_session_logs_enabled_v1", "sessionLogsEnabled"),
    ("netcatty_session_logs_timestamps_enabled_v1", "sessionLogsTimestamps"),
    ("netcatty_session_logs_format_v1", "sessionLogsFormat"),
    ("netcatty_session_logs_dir_v1", "sessionLogsDir"),
    ("netcatty_ssh_debug_logs_enabled_v1", "sshDebugLogsEnabled"),
    ("netcatty_ssh_deep_link_enabled_v1", "sshDeepLinkEnabled"),
    ("netcatty_jms_deep_link_enabled_v1", "jmsDeepLinkEnabled"),
    ("netcatty_global_hotkey_enabled_v1", "globalHotkeyEnabled"),
    ("netcatty_toggle_window_hotkey_v1", "globalHotkey"),
    ("netcatty_auto_update_enabled_v1", "autoUpdateEnabled"),
    ("netcatty_close_to_tray_v1", "closeToTray"),
    ("netcatty_show_tray_icon_v1", "showTrayIcon"),
    ("netcatty_startup_landing_v1", "startupLanding"),
    ("netcatty_jumpserver_rdp_launch_mode_v1", "jumpServerRdpLaunchMode"),
];

fn patch(raw: &mut Value, old: &Value, new: &Value) {
    if old == new { return; }
    if let (Some(before), Some(after)) = (old.as_object(), new.as_object()) {
        if !raw.is_object() { *raw = json!({}); }
        for key in before.keys().filter(|k| !after.contains_key(*k)) {
            raw.as_object_mut().unwrap().remove(key);
        }
        for (key, value) in after {
            if old[key] != *value { patch(&mut raw[key], &old[key], value); }
        }
    } else { raw.clone_from(new); }
}

fn encode(db: &Db, key: &str, old: &Value, new: &Value) -> Result<Option<String>, DomainError> {
    if key == chat::AGENTS {
        // The UI sees only managed agents and never receives raw command arguments,
        // account details or custom environments. Patch visible rows in place.
        let mut rows: Vec<Value> = db.read(key)?.map(|raw| serde_json::from_str(&raw))
            .transpose().map_err(|_| invalid())?.unwrap_or_default();
        let before = old.as_array().map(Vec::as_slice).unwrap_or_default();
        let after = new.as_array().map(Vec::as_slice).unwrap_or_default();
        for previous in before {
            let id = &previous["id"];
            let mut matches = rows.iter().enumerate().filter(|(_, row)| row["id"] == *id);
            let (index, _) = matches.next().ok_or_else(invalid)?;
            if matches.next().is_some() { return Err(invalid()); }
            if let Some(next) = after.iter().find(|row| row["id"] == *id) {
                let raw = &mut rows[index];
                patch(raw, previous, next);
                if next["command"] != previous["command"] && raw.get("cliPath").is_some() {
                    raw["cliPath"] = next["command"].clone();
                }
            } else {
                rows.remove(index);
            }
        }
        for next in after.iter().filter(|row| !before.iter().any(|old| old["id"] == row["id"])) {
            if rows.iter().any(|row| row["id"] == next["id"]) { return Err(invalid()); }
            rows.push(next.clone());
        }
        return Ok(Some(Value::Array(rows).to_string()));
    }
    if new.is_null() { return Ok((key == hosts::PROXY).then(String::new)); }
    let next = |v: u64| v.saturating_add(1).max(chrono::Utc::now().timestamp_millis() as u64);
    if key == "netcatty_term_font_size_v1" {
        let raw = db.read_optional(key, || None)?.unwrap_or_default();
        let version = raw.split('|').nth(1).and_then(|s| s.parse().ok());
        return Ok(Some(format!("{}|{}|gpui", new.as_f64().ok_or_else(invalid)?.round(), next(version.unwrap_or(0)))));
    }
    if key == "netcatty_color_v1" {
        use crate::appearance::{parse_custom_accent_record, serialize_custom_accent_record};
        let mut accent = parse_custom_accent_record(new);
        accent.version = next(parse_custom_accent_record(old).version).max(accent.version);
        return Ok(Some(serialize_custom_accent_record(&accent)));
    }
    if let Some(text) = new.as_str() { return Ok(Some(text.to_owned())); }
    if !new.is_object() { return Ok(Some(new.to_string())); }
    let mut raw = db.read_optional(key, || None)?.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object).unwrap_or_else(|| json!({}));
    if key == "netcatty_custom_key_bindings_v1" && raw["bindings"].is_object() {
        patch(&mut raw["bindings"], old, new);
        for (version, origin) in [("version", "origin"), ("__netcattySyncVersion", "__netcattySyncOrigin")] {
            if let Some(v) = raw[version].as_u64() {
                raw[version] = next(v).into();
                raw[origin] = "gpui".into();
            }
        }
    } else if key == "netcatty_window_opacity_v1" {
        raw["opacity"] = new["opacity"].clone();
        raw["preferredOpacity"] = new["preferredOpacity"].clone();
        raw["version"] = next(raw["version"].as_u64().unwrap_or(0)).into();
    } else {
        patch(&mut raw, old, new);
    }
    Ok(Some(raw.to_string()))
}

impl FileVaultStore {
    /// A stored default (including an empty list) is an explicit choice. Only
    /// exported fields consume these names; device-only keys stay local.
    pub fn desktop_explicit_preferences(root: &Path) -> Result<std::collections::BTreeSet<String>, DomainError> {
        let mut present = std::collections::BTreeSet::new();
        let Some(data) = active(root) else { return Ok(present) };
        for &(key, field) in electron::PREFERENCES.iter().chain(SETTINGS) {
            let Some(raw) = data.db.read_optional(key, || None)? else { continue };
            if field == "terminalSettings" {
                if let Ok(Value::Object(fields)) = serde_json::from_str(&raw) {
                    present.extend(fields.keys().map(|name| format!("terminalSettings/{name}")));
                }
            } else if field == "sftpGlobalBookmarks" {
                // Nonempty bookmarks export as non-defaults. A malformed list
                // filtered down to zero entries must not become a cloud clear.
                if matches!(serde_json::from_str(&raw), Ok(Value::Array(rows)) if rows.is_empty()) {
                    present.insert(field.into());
                }
            } else {
                present.insert(field.into());
            }
        }
        for &(key, field) in AI_SETTINGS.iter().chain(electron::AI) {
            if data.db.read_optional(key, || None)?.is_some() {
                present.insert(format!("ai/{field}"));
            }
        }
        Ok(present)
    }

    pub fn desktop_settings_modified(root: &Path) -> Option<std::time::SystemTime> {
        active(root).map(|data| data.db.settings_modified())
    }

    pub fn desktop_restore_previous_session(root: &Path) -> Option<Result<bool, DomainError>> {
        let data = active(root)?;
        Some(data.restore_previous_session())
    }

    pub fn desktop_terminal_settings(
        root: &Path,
    ) -> Option<Result<crate::models::TerminalSettings, DomainError>> {
        let data = active(root)?;
        Some(data.terminal_settings())
    }

    /// The caller holds the same settings lock as a full preferences save.
    pub fn edit_desktop_chat_pointers(
        root: &Path,
        edit: impl FnOnce(&mut HashMap<String, Option<String>>),
    ) -> Result<(), DomainError> {
        active(root).ok_or_else(invalid)?.edit_chat_pointers(edit)
    }

    pub fn save_desktop_preferences(root: &Path, before: &SettingsDiskEnvelope, after: &SettingsDiskEnvelope) -> Result<bool, DomainError> {
        let Some(data) = active(root).filter(|d| d.root == root) else { return Ok(false) };
        let mut updates = data.preference_edits(before, after)?;
        // Only local settings writes can change startup authority. Cloud and
        // restore transactions use preference_edits directly.
        if before.settings.external_mcp_enabled != after.settings.external_mcp_enabled {
            updates.insert(chat::MCP_ENABLED.into(), Some(after.settings.external_mcp_enabled.to_string()));
        }
        // Local launch commands must never be applied by sync or backup restore.
        let servers = after.settings.ai.extras.get("mcpServers");
        if servers != before.settings.ai.extras.get("mcpServers") {
            updates.insert(chat::MCP_SERVERS.into(), servers.map(Value::to_string));
        }
        let sync = |env: &SettingsDiskEnvelope| env.settings.extras.get("syncPrefs").cloned().unwrap_or_default();
        sync_handoff::DesktopSync(data.clone()).edit_prefs(&sync(before), &sync(after), &mut updates)?;
        updates.insert("netcatty_settings_revision_v1".into(), Some(after.revision.to_string()));
        data.db.commit(&updates.iter().map(|(k,v)| (k.as_str(),v.clone())).collect::<Vec<_>>())?;
        Ok(true)
    }
}

impl Desktop {
    pub(super) fn restore_previous_session(&self) -> Result<bool, DomainError> {
        let reader = seed::Preferences(self);
        seed::Reader::read(&reader, "netcatty_restore_previous_session_v1")
            .map(|raw| raw.is_none_or(|value| value == "true"))
    }

    pub(super) fn terminal_settings(&self) -> Result<crate::models::TerminalSettings, DomainError> {
        let mut settings = crate::models::AppSettings::default();
        terminal::seed(&seed::Preferences(self), &mut settings)?;
        Ok(settings.terminal_settings)
    }

    pub(super) fn edit_chat_pointers(
        &self,
        edit: impl FnOnce(&mut HashMap<String, Option<String>>),
    ) -> Result<(), DomainError> {
        const KEY: &str = "netcatty_ai_active_session_map_v1";
        const REVISION: &str = "netcatty_settings_revision_v1";
        let before = seed::Reader::read(self, KEY)?
            .and_then(|raw| serde_json::from_str::<HashMap<String, Option<String>>>(&raw).ok())
            .unwrap_or_default();
        let mut after = before.clone();
        edit(&mut after);
        if after == before {
            return Ok(());
        }
        let revision = self.db.read(REVISION)?
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or_default();
        let encoded = serde_json::to_string(&after).map_err(|_| invalid())?;
        self.db.commit(&[
            (KEY, Some(encoded)),
            (REVISION, Some(revision.saturating_add(1).to_string())),
        ])
    }

    pub(super) fn incoming_preferences(&self, wire: &mut Value) -> Result<BTreeMap<String, Option<String>>, DomainError> {
        use crate::cloud_preferences::{apply_changes, normalize_preference_wire, read_fields};
        normalize_preference_wire(wire);
        crate::cloud_preferences::omit_tool_authority(wire);
        let fields = read_fields(wire, false);
        if fields.is_empty() { return Ok(BTreeMap::new()); }
        let mut before = SettingsDiskEnvelope::default();
        FileVaultStore::seed_from_db(self, &mut before)?;
        let mut after = before.clone();
        after.settings = apply_changes(&before.settings, &BTreeMap::new(), &fields).map_err(|_| invalid())?;
        let mut updates = self.preference_edits(&before, &after)?;
        if !updates.is_empty() {
            let key = "netcatty_settings_revision_v1";
            let revision = self.db.read(key)?.and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            updates.insert(key.into(), Some(revision.saturating_add(1).to_string()));
        }
        Ok(updates)
    }

    fn preference_edits(&self, before: &SettingsDiskEnvelope, after: &SettingsDiskEnvelope) -> Result<BTreeMap<String, Option<String>>, DomainError> {
        let old = serde_json::to_value(&before.settings).map_err(|_| invalid())?;
        let new = serde_json::to_value(&after.settings).map_err(|_| invalid())?;
        let mut updates = BTreeMap::new();
        let mut edit = |key: &str, a: &Value, b: &Value| -> Result<(), DomainError> {
            if a != b { updates.insert(key.to_owned(), encode(&self.db, key, a, b)?); }
            Ok(())
        };
        for &(key, field) in electron::PREFERENCES.iter().chain(SETTINGS) {
            let field = if field == "customCSS" { "customCss" } else { field };
            edit(key, &old[field], &new[field])?;
        }
        for &(key, field) in SYSTEM {
            // Changing the close action makes the current icon choice independent.
            if field == "showTrayIcon" && old["systemPrefs"]["closeToTray"] != new["systemPrefs"]["closeToTray"]
                && new["systemPrefs"][field].is_boolean() {
                edit(key, &Value::Null, &new["systemPrefs"][field])?;
                continue;
            }
            edit(key, &old["systemPrefs"][field], &new["systemPrefs"][field])?;
        }
        for &(key, field) in AI_SETTINGS {
            edit(key, &old["ai"][field], &new["ai"][field])?;
        }
        for (field, key) in chat::RESELECT {
            edit(key, before.local_ui.get(field).unwrap_or(&Value::Null), after.local_ui.get(field).unwrap_or(&Value::Null))?;
        }
        for (key, field) in [("netcatty_app_icon_variant_v1", "appIconVariant"), ("netcatty_remove_top_tabs_drag_area_v1", "removeTopTabsDragArea"), ("netcatty_auto_import_system_known_hosts_v1", "autoImportKnownHosts")] {
            edit(key, &old["appearancePrefs"][field], &new["appearancePrefs"][field])?;
        }
        for (key, field) in [("netcatty_sftp_default_download_dir_v1", "downloadDir"), ("netcatty_sftp_transfer_concurrency_v1", "transferConcurrency")] {
            edit(key, &old["sftpExtras"][field], &new["sftpExtras"][field])?;
        }
        let ttl = |s: &Value| match s["sftpExtras"]["idleTtl"].as_str() {
            Some("Never") => json!(0),
            Some("1 minute") => json!(60_000),
            Some("5 minutes") => json!(300_000),
            Some("15 minutes") => json!(900_000),
            Some("30 minutes") => json!(1_800_000),
            _ => Value::Null,
        };
        edit("netcatty_ssh_transport_idle_ttl_ms_v1", &ttl(&old), &ttl(&new))?;
        let opener = |path: &str| match path {
            "builtin-editor" => json!({"openerType":"builtin-editor"}),
            _ if Path::new(path).is_absolute() => json!({"openerType":"system-app", "systemApp":{
                "path":path,"name":Path::new(path).file_name().and_then(|v| v.to_str()).unwrap_or(path)
            }}),
            _ => Value::Null,
        };
        let default_opener = |s: &Value| match s["sftpExtras"]["defaultOpener"].as_str() {
            Some("Built-in Editor") => opener("builtin-editor"),
            Some("System Application") => opener(s["sftpExtras"]["defaultAppPath"].as_str().unwrap_or_default()),
            _ => Value::Null,
        };
        edit("netcatty_sftp_default_opener_v1", &default_opener(&old), &default_opener(&new))?;
        let associations = |s: &Value| Value::Object(s["fileAssociations"].as_array().into_iter().flatten()
            .filter_map(|row| Some((row["extension"].as_str()?.to_owned(), opener(row["opener"].as_str()?))))
            .collect());
        edit("netcatty_sftp_file_associations_v1", &associations(&old), &associations(&new))?;
        for key in ["netcatty_pf_prefer_form_mode_v1", "netcatty_pf_view_mode_v1", "netcatty_vault_snippets_view_mode_v1", "netcatty_compose_bar_height_v1", "netcatty_compose_bar_pinned_snippets_v1", "netcatty_snippet_var_values_v1"] {
            edit(key, &old[key], &new[key])?;
        }
        let opacity = |s: &Value| json!({"opacity":s["windowOpacity"],"preferredOpacity":s["preferredWindowOpacity"]});
        edit("netcatty_window_opacity_v1", &opacity(&old), &opacity(&new))?;
        for key in before.local_ui.keys().chain(after.local_ui.keys()) {
            let a = before.local_ui.get(key).unwrap_or(&Value::Null);
            let b = after.local_ui.get(key).unwrap_or(&Value::Null);
            if key == "netcatty_terminal_encoding_by_host_v1" {
                for name in [a,b].into_iter().filter_map(Value::as_object).flat_map(|map| map.keys()) {
                    if name.starts_with(crate::terminal_encoding::ENCODING_KEY_PREFIX) {
                        edit(name, &a[name], &b[name])?;
                    }
                }
            } else if key == "netcatty_ai_external_mcp_http" {
                for (field, name) in [
                    ("enabled", chat::HTTP_ENABLED),
                    ("allowCustomBind", chat::HTTP_CUSTOM),
                    ("port", "netcatty_ai_external_mcp_http_port_v1"),
                    ("listenAddress", "netcatty_ai_external_mcp_http_listen_address_v1"),
                    ("clientHost", "netcatty_ai_external_mcp_http_client_host_v1"),
                ] {
                    edit(name, &a[field], &b[field])?;
                }
            } else if key.starts_with("netcatty_") || key == preferences::LOG_APPLICATION || key == chat::CLIENT_PROFILE {
                edit(key, a, b)?;
            }
        }
        Ok(updates)
    }
}
