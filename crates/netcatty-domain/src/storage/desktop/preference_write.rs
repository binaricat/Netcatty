//! Write only edited fields, keeping the Chromium representation of untouched siblings.
use super::*;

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
    if new.is_null() { return Ok((key == hosts::PROXY).then(String::new)); }
    if let Some(text) = new.as_str() { return Ok(Some(text.to_owned())); }
    if !new.is_object() { return Ok(Some(new.to_string())); }
    let mut raw = db.read_optional(key, || None)?.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object).unwrap_or_else(|| json!({}));
    if key == "netcatty_custom_key_bindings_v1" && raw["bindings"].is_object() {
        patch(&mut raw["bindings"], old, new);
    } else {
        patch(&mut raw, old, new);
    }
    Ok(Some(raw.to_string()))
}

impl FileVaultStore {
    pub fn save_desktop_preferences(root: &Path, before: &SettingsDiskEnvelope, after: &SettingsDiskEnvelope) -> Result<bool, DomainError> {
        let Some(data) = active(root).filter(|d| d.root == root) else { return Ok(false) };
        let old = serde_json::to_value(&before.settings).map_err(|_| invalid())?;
        let new = serde_json::to_value(&after.settings).map_err(|_| invalid())?;
        let mut updates = BTreeMap::new();
        let mut edit = |key: &str, a: &Value, b: &Value| -> Result<(), DomainError> {
            if a != b { updates.insert(key.to_owned(), encode(&data.db, key, a, b)?); }
            Ok(())
        };
        for &(key, field) in electron::PREFERENCES.iter().chain(SETTINGS) {
            let field = if field == "customCSS" { "customCss" } else { field };
            edit(key, &old[field], &new[field])?;
        }
        for &(key, field) in SYSTEM {
            edit(key, &old["systemPrefs"][field], &new["systemPrefs"][field])?;
        }
        for (key, field) in [("netcatty_app_icon_variant_v1", "appIconVariant"), ("netcatty_remove_top_tabs_drag_area_v1", "removeTopTabsDragArea"), ("netcatty_auto_import_system_known_hosts_v1", "autoImportKnownHosts")] {
            edit(key, &old["appearancePrefs"][field], &new["appearancePrefs"][field])?;
        }
        for (key, field) in [("netcatty_sftp_default_download_dir_v1", "downloadDir"), ("netcatty_sftp_transfer_concurrency_v1", "transferConcurrency")] {
            edit(key, &old["sftpExtras"][field], &new["sftpExtras"][field])?;
        }
        for key in ["netcatty_pf_prefer_form_mode_v1", "netcatty_pf_view_mode_v1", "netcatty_vault_snippets_view_mode_v1", "netcatty_compose_bar_height_v1", "netcatty_compose_bar_pinned_snippets_v1", "netcatty_snippet_var_values_v1"] {
            edit(key, &old[key], &new[key])?;
        }
        let opacity = |s: &Value| json!({"opacity":s["windowOpacity"],"preferredOpacity":s["preferredWindowOpacity"]});
        edit("netcatty_window_opacity_v1", &opacity(&old), &opacity(&new))?;
        for key in before.local_ui.keys().chain(after.local_ui.keys()) {
            if key.starts_with("netcatty_") {
                edit(key, before.local_ui.get(key).unwrap_or(&Value::Null), after.local_ui.get(key).unwrap_or(&Value::Null))?;
            }
        }
        updates.insert("netcatty_settings_revision_v1".into(), Some(after.revision.to_string()));
        data.db.commit(&updates.iter().map(|(k,v)| (k.as_str(),v.clone())).collect::<Vec<_>>())?;
        Ok(true)
    }
}
