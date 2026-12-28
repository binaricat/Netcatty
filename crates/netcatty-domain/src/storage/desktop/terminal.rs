//! First-run, read-only adoption of Electron's TerminalSettings. Do not run
//! desktop default migrations against cloud imports or subsequent native loads.
#[cfg(any(target_os = "linux", windows, test))]
use super::Db;
use super::{DomainError, seed::Reader};
use crate::{
    models::{AppSettings, TerminalSettings},
    terminal_images::ImageOptions,
};
use serde::Deserialize;
use serde_json::{Map, Value};

const TERMINAL: &str = "netcatty_term_settings_v1";
const EXIT_MIGRATED: &str = "netcatty_term_auto_close_exit_migrated_v1";
const SHIFT_MIGRATED: &str = "netcatty_term_shift_enter_newline_migrated_v1";

pub(super) fn seed(db: &dyn Reader, settings: &mut AppSettings) -> Result<(), DomainError> {
    let Some(raw) = db.read(TERMINAL)? else { return Ok(()) };
    let Ok(mut fields) = serde_json::from_str::<Map<String, Value>>(&raw) else {
        db.malformed();
        if db.recovering() {
            if let Some(system) = settings.extras.get_mut("systemPrefs") {
                system["startupLanding"] = "vault".into();
            }
        }
        return Ok(());
    };
    if db.recovering() {
        // Treat the executable and argv as one choice. In particular never
        // transfer an orphaned command line to the system default shell.
        let shell = fields.get("localShell");
        let args = fields.get("localShellArgs");
        let valid = shell.is_none_or(|v| v.as_str().is_some_and(|s| !s.chars().any(char::is_control)))
            && args.is_none_or(|v| v.as_array().is_some_and(|a| a.is_empty() || (
                shell.and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                && a.iter().all(|arg| arg.as_str().is_some_and(|s| !s.contains('\0')))
            )));
        if !valid {
            db.malformed();
            fields.remove("localShell");
            fields.remove("localShellArgs");
            if let Some(system) = settings.extras.get_mut("systemPrefs") {
                system["startupLanding"] = "vault".into();
            }
        }
        if let Some(policy) = fields.get_mut("osc52Clipboard") {
            if !matches!(policy.as_str(), Some("off" | "write-only" | "prompt" | "read-write")) {
                db.malformed();
                *policy = "off".into();
            }
        }
        for (key, safe) in [("sshAutoReconnectEnabled", false), ("confirmBeforeMultilinePaste", true)] {
            if let Some(flag) = fields.get_mut(key).filter(|v| !v.is_boolean()) {
                db.malformed();
                *flag = safe.into();
            }
        }
        if let Some(rules) = fields.get_mut("keywordHighlightRules").and_then(Value::as_array_mut) {
            rules.retain(|rule| {
                let keep = crate::models::KeywordHighlightRule::deserialize(rule).is_ok();
                if !keep { db.malformed(); }
                keep
            });
        }
    }
    // Match settingsStateDefaults.ts. A legacy materialized default should
    // change once, while a user who chose it again keeps the explicit choice.
    if fields.get("autoCloseOnExit") == Some(&Value::Bool(true))
        && db.read(EXIT_MIGRATED)?.as_deref() != Some("true")
    {
        fields.remove("autoCloseOnExit");
    }
    if matches!(
        fields.get("shiftEnterNewlineText").and_then(Value::as_str),
        Some("\\n" | "\n")
    ) && db.read(SHIFT_MIGRATED)?.as_deref() != Some("true")
    {
        fields.remove("shiftEnterNewlineText");
    }
    for (key, min, max) in [
        ("hibernateHiddenTabsDelaySec", 5., 600.),
        ("hibernateKeepRendererCount", 0., 12.),
        ("cursorBarWidth", 1., 4.),
    ] {
        if let Some(n) = fields.get(key).and_then(Value::as_f64) {
            fields.insert(key.into(), Value::from(n.round().clamp(min, max) as u32));
        }
    }
    // On a malformed field, retry with only individually decodable entries.
    // A broken color rule must not discard a valid clipboard or keyboard policy.
    let mut raw = Value::Object(fields);
    let mut prefs = match TerminalSettings::deserialize(&raw) {
        Ok(prefs) => prefs,
        Err(_) => {
            db.malformed();
            let Some(fields) = raw.as_object_mut() else {
                return Ok(());
            };
            fields.retain(|key, value| {
                let field = serde_json::json!({(key): value});
                TerminalSettings::deserialize(&field).is_ok()
            });
            if !fields.contains_key("localShell") {
                fields.remove("localShellArgs");
            }
            let Ok(prefs) = TerminalSettings::deserialize(raw) else {
                return Ok(());
            };
            prefs
        }
    };
    normalize(&mut prefs);
    settings.terminal_settings = prefs;
    settings.auto_close_on_exit_default_migrated = true;
    Ok(())
}

fn normalize(prefs: &mut TerminalSettings) {
    let images = ImageOptions::read(&prefs.extras);
    let middle = prefs.middle_click_action();
    prefs.middle_click_behavior = middle.into();
    // Unknown origin fields stay in the original desktop blob. Only carry
    // extensions consumed by native settings into the syncable preferences.
    prefs.extras.retain(|key, _| {
        matches!(
            key.as_str(),
            "contextChipsEnabled"
                | "linkBrowser"
                | "rightClickLongPressMenu"
                | "systemManagerProcessRefreshInterval"
                | "systemManagerTmuxRefreshInterval"
                | "systemManagerDockerListRefreshInterval"
                | "systemManagerDockerStatsRefreshInterval"
                | "autocompleteHistoryScope"
                | "autocompleteShowSnippets"
                | "autocompleteSkipPathCompletion"
                | "autocompleteDebounceMs"
                | "autocompleteMinChars"
                | "autocompleteMaxSuggestions"
        )
    });
    images.write(&mut prefs.extras);
    prefs
        .extras
        .insert("middleClickPaste".into(), (middle == "paste").into());
    if prefs.autocomplete_popup_menu {
        prefs.autocomplete_ghost_text = false;
    }
    if prefs
        .extras
        .get("autocompleteMaxSuggestions")
        .and_then(Value::as_u64)
        == Some(8)
    {
        prefs
            .extras
            .insert("autocompleteMaxSuggestions".into(), 50.into());
    }
    for (field, allowed) in [
        (
            &mut prefs.dynamic_tab_title_mode,
            &["agent", "all", "off"][..],
        ),
        (
            &mut prefs.tab_double_click_behavior,
            &["duplicate", "copy", "disabled"],
        ),
        (&mut prefs.host_info_bar_title_mode, &["address", "label"]),
        (
            &mut prefs.password_prompt_assist,
            &["hint", "picker", "off"],
        ),
        (
            &mut prefs.osc_notifications,
            &["always", "unfocused", "off"],
        ),
        (&mut prefs.disconnected_notice_mode, &["terminal", "dialog"]),
    ] {
        if !allowed.contains(&field.as_str()) {
            *field = allowed[0].into();
        }
    }
}

#[cfg(test)]
mod tests;

pub(super) fn seed_toolbar(
    db: &dyn Reader,
    initial: &mut crate::models::SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    const DIRECTORY: &str = "netcatty_terminal_ymodem_send_dir_v1";
    if let Some(dir) = db
        .read(DIRECTORY)?
        .filter(|dir| !dir.contains('\0') && std::path::Path::new(dir).is_absolute())
    {
        initial.local_ui.insert(DIRECTORY.into(), dir.into());
    }
    const CONTAINERS: &str = "netcatty_container_runtime_v1";
    if let Some(saved) = db.json::<Map<String, Value>>(CONTAINERS)? {
        let mut preferences = Map::new();
        for (host, entry) in saved {
            if host.is_empty()
                || !matches!(
                    entry["source"].as_str(),
                    Some("docker" | "podman" | "nerdctl" | "kubernetes")
                )
            {
                continue;
            }
            let mut row = serde_json::json!({"source":entry["source"]});
            if matches!(
                entry["engine"].as_str(),
                Some("docker" | "podman" | "nerdctl")
            ) {
                row["engine"] = entry["engine"].clone();
            }
            for key in ["context", "namespace"] {
                if let Some(value) = entry[key]
                    .as_str()
                    .filter(|s| !s.chars().any(char::is_control))
                {
                    row[key] = value.into();
                }
            }
            preferences.insert(host, row);
        }
        initial
            .local_ui
            .insert(CONTAINERS.into(), Value::Object(preferences));
    }
    // The focus sidebar is another per-device workspace control, independent of
    // the terminal settings blob. FocusSidebarWidth parses the same integer prefix
    // as Electron and clamps to 160..480 on first display.
    const WIDTH: &str = "netcatty_workspace_focus_sidebar_width";
    if let Some(raw) = db.read(WIDTH)?.filter(|value| value.len() <= 64) {
        initial.local_ui.insert(WIDTH.into(), Value::String(raw));
    }
    const KEY: &str = "netcatty_terminal_toolbar_layout_v1";
    if let Some(layout) = db.json::<Value>(KEY)?
        .filter(|v| v.is_object() || v.is_array())
    {
        initial.local_ui.insert(KEY.into(), layout);
    }
    Ok(())
}

// Read just the selected host. Do not enumerate Electron storage or copy
// host-specific keys to the synced settings blob during startup.
#[cfg(target_os = "macos")]
impl crate::FileVaultStore {
    pub fn desktop_network_device_tip_seen(root: &std::path::Path, id: &str) -> Result<bool, DomainError> {
        let Some(data) = super::active(root) else { return Ok(false) };
        read_device_tip(&data.db,id)
    }

    pub fn desktop_terminal_encoding(
        root: &std::path::Path,
        key: &str,
    ) -> Result<Option<String>, DomainError> {
        if !key.starts_with(crate::terminal_encoding::ENCODING_KEY_PREFIX) {
            return Ok(None);
        }
        let Some(data) = super::active(root) else {
            return Ok(None);
        };
        read_encoding(&data.db, key)
    }
}

fn read_device_tip(db: &dyn Reader, id: &str) -> Result<bool, DomainError> {
    let key = format!("{}{id}", crate::protocol::NETWORK_DEVICE_TIP_PREFIX);
    Ok(db.flag(&key)?.unwrap_or(false))
}

fn read_encoding(db: &dyn Reader, key: &str) -> Result<Option<String>, DomainError> {
    Ok(db.read(key)?.filter(|s| {
        let valid = matches!(s.as_str(), "utf-8" | "gb18030");
        if !valid { db.malformed(); }
        valid
    }))
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn recover_host_preferences(
    db: &Db,
    hosts: &[crate::models::Host],
    initial: &mut crate::models::SettingsDiskEnvelope,
    partial: &mut bool,
) -> Result<(), DomainError> {
    seed_host_preferences(&super::seed::Recovery(db, std::cell::Cell::from_mut(partial)), hosts, initial)
}

/// Snapshot adapters cannot consult Electron on the next attach. Read only
/// keys for imported hosts, leaving the syncable host charset untouched.
#[cfg(any(target_os = "linux", windows, test))]
pub(super) fn seed_host_preferences(
    db: &dyn Reader,
    hosts: &[crate::models::Host],
    initial: &mut crate::models::SettingsDiskEnvelope,
) -> Result<(), DomainError> {
    use crate::protocol::NETWORK_DEVICE_TIP_PREFIX;
    use crate::terminal_encoding::{
        create_terminal_encoding_storage_key, should_sync_terminal_encoding_on_attach,
    };

    let mut encodings = Map::new();
    for host in hosts {
        let protocol = host.protocol.as_ref().map(|p| p.as_str());
        if should_sync_terminal_encoding_on_attach(protocol) {
            let key = create_terminal_encoding_storage_key(
                Some(&host.id),
                protocol,
                Some(&host.hostname),
                host.port,
                Some(&host.username),
            );
            if let Some(encoding) = read_encoding(db, &key)? {
                encodings.insert(key, Value::String(encoding));
            }
        }
        if matches!(protocol, None | Some("ssh")) && read_device_tip(db, &host.id)? {
            initial.local_ui.insert(
                format!("{NETWORK_DEVICE_TIP_PREFIX}{}", host.id),
                Value::Bool(true),
            );
        }
    }
    if !encodings.is_empty() {
        initial.local_ui.insert(
            "netcatty_terminal_encoding_by_host_v1".into(),
            Value::Object(encodings),
        );
    }
    Ok(())
}
