//! Import appearance and device preferences only when creating the native settings file.
//! Electron may store revisioned values, which must not be rewritten as scalars.
use super::*;
use super::seed::Reader;
use crate::appearance::{parse_custom_accent_record, serialize_custom_accent_record, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::models::AppSettings;

fn font_size(raw: &str) -> Option<f32> {
    let raw = raw.trim();
    let size = if raw.starts_with('{') {
        let parsed: Value = serde_json::from_str(raw).ok()?;
        parsed["fontSize"].as_f64()? as f32
    } else {
        let mut fields = raw.split('|');
        let number = fields.next()?.parse::<f32>().ok()?;
        if let Some(version) = fields.next() {
            if !version.parse::<f64>().ok()?.is_finite()
                || fields.next()?.is_empty()
                || fields.next().is_some()
            {
                return None;
            }
        }
        number
    };
    size.is_finite()
        .then(|| size.round().clamp(MIN_FONT_SIZE, MAX_FONT_SIZE))
}

pub(super) fn seed(db: &dyn Reader, settings: &mut AppSettings) -> Result<(), DomainError> {
    if let Some(raw) = db.read("netcatty_http_network_proxy_v1")? {
        if let Some(raw) = serde_json::from_str::<Value>(&raw).ok().filter(Value::is_object) {
            let proxy = crate::models::settings::http_proxy::normalize_proxy(&raw);
            settings.extras.insert("networkProxy".into(), proxy);
        } else {
            db.malformed();
        }
    }
    for &(name, field) in electron::PREFERENCES {
        if !matches!(
            field,
            "theme"
                | "uiLanguage"
                | "lightUiThemeId"
                | "darkUiThemeId"
                | "accentMode"
                | "customAccent"
                | "uiFontFamilyId"
                | "terminalTheme"
                | "terminalThemeDark"
                | "terminalThemeLight"
                | "followAppTerminalTheme"
                | "terminalFontFamily"
                | "terminalFontSize"
        ) {
            continue;
        }
        let Some(value) = db.read(name)?.filter(|v| !v.trim().is_empty()) else {
            continue;
        };
        match field {
            "theme" if matches!(value.as_str(), "dark" | "light" | "system") => {
                settings.theme = value
            }
            "uiLanguage" => {
                if let Some(lang) = crate::locale::match_supported_locale(&value) {
                    settings.ui_language = lang.into();
                } else {
                    db.malformed();
                }
            }
            "lightUiThemeId" => settings.light_ui_theme_id = value,
            "darkUiThemeId" => settings.dark_ui_theme_id = value,
            "accentMode" if matches!(value.as_str(), "theme" | "custom") => {
                settings.accent_mode = value
            }
            "customAccent" => {
                let accent = parse_custom_accent_record(&Value::String(value));
                settings.custom_accent = Some(if accent.version == 0 {
                    accent.color
                } else {
                    serialize_custom_accent_record(&accent)
                });
            }
            "uiFontFamilyId" => settings.ui_font_family_id = value,
            "terminalTheme" => settings.terminal_theme = value,
            "terminalThemeDark" => settings.terminal_theme_dark = Some(value),
            "terminalThemeLight" => settings.terminal_theme_light = Some(value),
            "followAppTerminalTheme" => {
                if let Ok(follow) = value.parse() {
                    settings.follow_app_terminal_theme = follow;
                } else {
                    db.malformed();
                }
            }
            "terminalFontFamily" => settings.terminal_font_family = value,
            "terminalFontSize" => {
                if let Some(size) = font_size(&value) {
                    settings.terminal_font_size = size;
                } else {
                    db.malformed();
                }
            }
            _ => db.malformed(),
        }
    }
    seed_system(db, settings)
}

// These localStorage values belong to this device. Keep them outside the
// synced vault payload and never update Chromium's settings on native edits.
pub(super) fn seed_announcements(
    db: &dyn Reader,
    initial: &mut crate::models::SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    use crate::release_check::{announcement_record, cached_announcement, numeric_version};
    let local = &mut initial.local_ui;
    let dismissed = "netcatty_update_dismissed_version_v1";
    if let Some(version) = db.read(dismissed)?.filter(|v| numeric_version(v) == Some(v.as_str())) {
        local.insert(dismissed.into(), version.into());
    }
    let checked = "netcatty_update_last_check_v1";
    let Some(time) = db.read(checked)?.and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0 && *n <= chrono::Utc::now().timestamp_millis() as u64)
    else {
        return Ok(());
    };
    local.insert(checked.into(), time.into());
    let key = "netcatty_update_latest_release_v1";
    if let Some(release) = db.read(key)?
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|row| cached_announcement(&row))
    {
        local.insert(key.into(), announcement_record(&release).to_string().into());
    }
    Ok(())
}

fn seed_system(db: &dyn Reader, settings: &mut AppSettings) -> Result<(), DomainError> {
    let mut prefs = serde_json::Map::new();
    for (key, field) in [
        (
            "netcatty_restore_previous_session_v1",
            "restorePreviousSession",
        ),
        ("netcatty_restore_terminal_cwd_v1", "restoreTerminalCwd"),
        ("netcatty_session_logs_enabled_v1", "sessionLogsEnabled"),
        (
            "netcatty_session_logs_timestamps_enabled_v1",
            "sessionLogsTimestamps",
        ),
        ("netcatty_ssh_debug_logs_enabled_v1", "sshDebugLogsEnabled"),
        ("netcatty_ssh_deep_link_enabled_v1", "sshDeepLinkEnabled"),
        ("netcatty_jms_deep_link_enabled_v1", "jmsDeepLinkEnabled"),
        ("netcatty_global_hotkey_enabled_v1", "globalHotkeyEnabled"),
        ("netcatty_auto_update_enabled_v1", "autoUpdateEnabled"),
        ("netcatty_close_to_tray_v1", "closeToTray"),
        ("netcatty_show_tray_icon_v1", "showTrayIcon"),
    ] {
        if let Some(raw) = db.read(key)? {
            if let Ok(flag) = raw.parse::<bool>() {
                prefs.insert(field.into(), Value::Bool(flag));
            } else if db.recovering() {
                db.malformed();
                if matches!(field, "restorePreviousSession" | "sshDeepLinkEnabled" | "jmsDeepLinkEnabled") {
                    prefs.insert(field.into(), Value::Bool(false));
                }
            }
        }
    }
    for (key, field, choices) in [
        (
            "netcatty_startup_landing_v1",
            "startupLanding",
            &["vault", "local-terminal"][..],
        ),
        (
            "netcatty_session_logs_format_v1",
            "sessionLogsFormat",
            &["txt", "raw", "html"],
        ),
        (
            "netcatty_jumpserver_rdp_launch_mode_v1",
            "jumpServerRdpLaunchMode",
            &["system", "builtin"],
        ),
    ] {
        if let Some(value) = db.read(key)?.filter(|v| choices.contains(&v.as_str())) {
            prefs.insert(field.into(), Value::String(value));
        }
    }
    if let Some(path) = db
        .read("netcatty_session_logs_dir_v1")?
        .filter(|v| !v.contains(char::from(0)) && Path::new(v).is_absolute())
    {
        prefs.insert("sessionLogsDir".into(), Value::String(path));
    }
    if let Some(chord) = db
        .read("netcatty_toggle_window_hotkey_v1")?
        .filter(|v| !v.trim().is_empty() && v.len() <= 128 && !v.chars().any(char::is_control))
    {
        prefs.insert("globalHotkey".into(), Value::String(chord));
    }
    if !prefs.is_empty() {
        settings
            .extras
            .insert("systemPrefs".into(), Value::Object(prefs));
    }
    for (key, field) in [
        (
            "netcatty_remote_desktop_auto_record_v1",
            "remoteDesktopAutoRecord",
        ),
        (
            "netcatty_remote_desktop_recording_include_audio_v1",
            "remoteDesktopRecordingIncludeAudio",
        ),
    ] {
        if let Some(flag) = db.read(key)?.and_then(|v| v.parse::<bool>().ok()) {
            settings.extras.insert(field.into(), Value::Bool(flag));
        }
    }
    for (key, field, min, max) in [
        (
            "netcatty_remote_desktop_recording_fps_v1",
            "remoteDesktopRecordingFps",
            5.,
            15.,
        ),
        (
            "netcatty_remote_desktop_recording_max_mb_v1",
            "remoteDesktopRecordingMaxMb",
            64.,
            102400.,
        ),
        (
            "netcatty_remote_desktop_recording_retention_days_v1",
            "remoteDesktopRecordingRetentionDays",
            0.,
            3650.,
        ),
    ] {
        let Some(n) = db
            .read(key)?
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|n| (min..=max).contains(n))
        else {
            continue;
        };
        if field == "remoteDesktopRecordingFps" && ![5., 10., 15.].contains(&n) {
            continue;
        }
        settings
            .extras
            .insert(field.into(), (n.round() as u64).into());
    }
    Ok(())
}

pub(super) fn backfill(db: &dyn Reader, initial: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    const DONE: &str = "desktopDevicePreferencesV1";
    if initial.local_ui.contains_key(DONE) {
        return Ok(());
    }
    // The native form saves both the switch and the chord on every edit.
    // Electron unregisters an empty chord even when the switch is on.
    let extras = &mut initial.settings.extras;
    if extras.get("systemPrefs").is_none_or(|p| p.is_object() && p.get("globalHotkey").is_none())
        && db.read("netcatty_toggle_window_hotkey_v1")?.as_deref() == Some("")
    {
        extras.entry("systemPrefs".to_owned()).or_insert_with(|| json!({}))["globalHotkeyEnabled"] = false.into();
    }
    // These two controls are retained for Electron. Native suspension does
    // not replay a serialized terminal. Native edits (including reset) write values.
    const REPLAY: &str = "hibernateReplayChunkBytes";
    const WASM: &str = "hibernatePreferWasmSerialize";
    let terminal = &mut initial.settings.terminal_settings.extras;
    // Preserve the Electron choice for the form and sync, not GPUI's GPU backend.
    let missing_renderer = !terminal.contains_key("rendererType") && !terminal.contains_key("renderer")
        && !initial.local_ui.get("explicitCloudPreferences").and_then(Value::as_array)
            .is_some_and(|fields| fields.iter().any(|f| f == "terminalSettings/rendererType"));
    if !terminal.contains_key(REPLAY) || !terminal.contains_key(WASM) || missing_renderer {
        if let Some(raw) = db.json::<Value>("netcatty_term_settings_v1")? {
            if missing_renderer {
                let renderer = raw.get("rendererType").or_else(|| raw.get("renderer")).and_then(Value::as_str);
                if let Some(choice @ ("auto" | "webgl" | "dom" | "canvas")) = renderer {
                    let choice = if choice == "canvas" { "dom" } else { choice };
                    terminal.insert("rendererType".into(), choice.into());
                }
            }
            if let Some(n) = raw[REPLAY].as_f64() {
                terminal.entry(REPLAY.to_owned()).or_insert_with(|| (n.round().clamp(4096., 65536.) as u32).into());
            }
            if let Some(flag) = raw[WASM].as_bool() {
                terminal.entry(WASM.to_owned()).or_insert_with(|| flag.into());
            }
        }
    }
    const KEY: &str = "netcatty.sessionLogApplication";
    // Native resets remove this key and increment the revision. An edited
    // profile without a key is indistinguishable from a deliberate reset.
    if initial.revision == 0 && !initial.local_ui.contains_key(KEY) {
        if let Some(app) = db.json::<Value>(KEY)? {
            if let Some(path) = app["path"].as_str().filter(|p| Path::new(p).is_absolute() && !p.contains('\0')) {
                let name = app["name"].as_str().unwrap_or(path);
                initial.local_ui.insert(KEY.into(), json!({"path": path, "name": name}));
            }
        }
    }
    initial.local_ui.insert(DONE.into(), true.into());
    Ok(())
}

#[test]
fn accepts_legacy_and_revisioned_font_sizes() {
    assert_eq!(font_size("14"), Some(14.0));
    assert_eq!(font_size("15|888|origin"), Some(15.0));
    assert_eq!(font_size(r#"{"fontSize":17.7,"version":4}"#), Some(18.0));
    assert_eq!(font_size("22|invalid"), None);
    assert_eq!(font_size("NaN"), None);
}
