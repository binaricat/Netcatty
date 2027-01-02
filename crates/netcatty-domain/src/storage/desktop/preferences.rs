//! Read appearance and device preferences from the active profile.
use super::*;
use super::seed::Reader;
use crate::appearance::{parse_custom_accent_record, serialize_custom_accent_record, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::models::AppSettings;

fn font_size(raw: &str) -> Option<f32> {
    let mut fields = raw.trim().split('|');
    let size = fields.next()?.parse::<f32>().ok()?;
    if !fields.next()?.parse::<f64>().ok()?.is_finite()
        || fields.next()?.is_empty() || fields.next().is_some()
    {
        return None;
    }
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

pub(super) const LOG_APPLICATION: &str = "netcatty.sessionLogApplication";

// These localStorage values belong to this device, outside the synced vault.
pub(super) fn seed_local_ui(
    db: &dyn Reader,
    initial: &mut crate::models::SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    use crate::release_check::{announcement_record, cached_announcement, numeric_version};
    let local = &mut initial.local_ui;
    if let Some(app) = db.json::<Value>(LOG_APPLICATION)? {
        if app["path"].as_str().is_some_and(|p| Path::new(p).is_absolute() && !p.contains('\0')) {
            local.insert(LOG_APPLICATION.into(), app);
        }
    }
    let chrome_sizing_key = crate::chrome_sizing::UI_CHROME_SIZING_STORAGE_KEY;
    if let Some(sizing) = db.json::<crate::chrome_sizing::UiChromeSizing>(chrome_sizing_key)? {
        if let Ok(value) = serde_json::to_value(sizing.sanitized()) {
            local.insert(chrome_sizing_key.into(), value);
        }
    }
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
    if let Some(close) = prefs.get("closeToTray").cloned() {
        prefs.entry("showTrayIcon").or_insert(close);
    }
    if let Some(chord) = db.read("netcatty_toggle_window_hotkey_v1")? {
        // Missing means use the default shortcut. An empty chord unregisters it.
        if chord.is_empty() {
            prefs.insert("globalHotkeyEnabled".into(), false.into());
        } else if !chord.trim().is_empty() && chord.len() <= 128 && !chord.chars().any(char::is_control) {
            prefs.insert("globalHotkey".into(), Value::String(chord));
        }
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

#[test]
fn reads_revisioned_font_sizes() {
    assert_eq!(font_size("14"), None);
    assert_eq!(font_size("15|888|origin"), Some(15.0));
    assert_eq!(font_size(r#"{"fontSize":17.7,"version":4}"#), None);
    assert_eq!(font_size("22|invalid"), None);
    assert_eq!(font_size("NaN"), None);
}
