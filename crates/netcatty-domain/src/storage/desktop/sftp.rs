//! Import device display choices separately from preferences shared by SFTP surfaces.
mod file_display;
use super::{seed::Reader, DomainError, Value};
use crate::models::SettingsDiskEnvelope;
use serde_json::Map;
use std::path::Path;

const MODES: &str = "netcatty_sftp_host_view_modes_v1";
const DENSITY: &str = "netcatty_sftp_list_density_v1";
const TRANSFERS: &str = "netcatty_sftp_transfer_center_v1";

impl crate::FileVaultStore {
    pub fn save_desktop_sftp_transfer_center(root: &Path, raw: String) -> Result<(), DomainError> {
        super::active(root).ok_or_else(super::invalid)?.db.commit(&[(TRANSFERS, Some(raw))])
    }

    pub fn desktop_sftp_transfer_center(root: &Path) -> Result<Option<String>, DomainError> {
        match super::active(root) {
            Some(data) => data.db.read(TRANSFERS),
            None => Ok(None),
        }
    }

    /// A persisted task is not an authorization to resume it. Share the cold
    /// ID set across windows, but never store it in the Chromium profile.
    pub fn desktop_cold_transfers<'a>(root: &Path, ids: impl Iterator<Item = &'a str>)
        -> Result<std::sync::Arc<std::collections::HashSet<String>>, DomainError> {
        let data = super::active(root).ok_or_else(super::invalid)?;
        Ok(data.cold_transfers.get_or_init(|| ids.map(str::to_owned).collect::<std::collections::HashSet<_>>().into()).clone())
    }
}

fn directory(db: &dyn Reader, key: &str) -> Result<Option<String>, DomainError> {
    Ok(db
        .read(key)?
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.contains('\0') && Path::new(v).is_absolute()))
}

fn opener(entry: &Value) -> Option<&str> {
    // Older Electron builds stored a literal opener type for each extension.
    match entry
        .as_str()
        .or_else(|| entry.get("openerType")?.as_str())?
    {
        "builtin-editor" => Some("builtin-editor"),
        "system-app" => entry
            .pointer("/systemApp/path")?
            .as_str()
            .filter(|v| Path::new(v).is_absolute() && !v.chars().any(char::is_control)),
        _ => None,
    }
}

fn associations(
    db: &dyn Reader,
    settings: &mut crate::models::AppSettings,
    extras: &mut Map<String, Value>,
) -> Result<(), DomainError> {
    if let Some(default) = db.json::<Value>("netcatty_sftp_default_opener_v1")? {
        match opener(&default) {
            Some("builtin-editor") => {
                extras.insert("defaultOpener".into(), "Built-in Editor".into());
            }
            Some(path) => {
                extras.insert("defaultOpener".into(), "System Application".into());
                extras.insert("defaultAppPath".into(), path.into());
            }
            None => {}
        }
    }
    if let Some(map) = db.json::<Map<String, Value>>("netcatty_sftp_file_associations_v1")? {
        let rules: Vec<_> = map
            .iter()
            .filter_map(|(ext, entry)| {
                // A trailing dot uses the empty key. Extensionless files use "file".
                if ext.contains(['/', '\\']) || ext.chars().any(char::is_control)
                {
                    return None;
                }
                let path = opener(entry)?;
                Some(serde_json::json!({"extension":ext, "opener":path}))
            })
            .collect();
        if !rules.is_empty() {
            settings
                .extras
                .insert("fileAssociations".into(), Value::Array(rules));
        }
    }
    Ok(())
}

pub(super) fn seed(db: &dyn Reader, envelope: &mut SettingsDiskEnvelope) -> Result<(), DomainError> {
    let settings = &mut envelope.settings;
    // Only the Electron device fields participate. In particular, do not
    // interpret unknown properties as legacy native launch commands.
    if let Some(mut editor) = db.json::<Map<String, Value>>("netcatty_external_editor_v1")? {
        editor.retain(|key, _| matches!(key.as_str(),
            "defaultEditor" | "editors" | "terminalRequestsEnabled" | "autoSetupShellIntegration"
            | "defaultTrustPolicy" | "trustedHosts" | "connectionMode"
        ));
        if !matches!(editor.get("defaultEditor").and_then(Value::as_str),
            Some("zed" | "vscode" | "cursor" | "windsurf" | "custom"))
        {
            editor.insert("defaultEditor".into(), "zed".into());
        }
        settings.extras.insert("externalEditor".into(), Value::Object(editor));
    }
    for (key, dest) in [
        (
            "netcatty_sftp_show_hidden_files_v1",
            &mut settings.sftp_show_hidden_files,
        ),
        ("netcatty_sftp_auto_sync_v1", &mut settings.sftp_auto_sync),
        (
            "netcatty_sftp_use_packed_download_v1",
            &mut settings.sftp_use_packed_download,
        ),
        (
            "netcatty_sftp_skip_unchanged_v1",
            &mut settings.sftp_skip_unchanged,
        ),
        (
            "netcatty_sftp_auto_open_sidebar_v1",
            &mut settings.sftp_auto_open_sidebar,
        ),
        (
            "netcatty_sftp_follow_terminal_cwd_v1",
            &mut settings.sftp_follow_terminal_cwd,
        ),
    ] {
        if let Some(value) = db.flag(key)? {
            *dest = value;
        }
    }
    match db
        .read("netcatty_sftp_use_compressed_upload_v1")?
        .as_deref()
    {
        Some("ask" | "true" | "enabled") => settings.sftp_use_compressed_upload = true,
        Some("false" | "disabled") => settings.sftp_use_compressed_upload = false,
        _ => {}
    }
    for (key, dest, choices) in [
        (
            "netcatty_sftp_double_click_behavior_v1",
            &mut settings.sftp_double_click_behavior,
            ["transfer", "open"],
        ),
        (
            "netcatty_sftp_tree_double_click_behavior_v1",
            &mut settings.sftp_tree_double_click_behavior,
            ["expand", "navigate"],
        ),
        (
            "netcatty_sftp_default_view_mode_v1",
            &mut settings.sftp_default_view_mode,
            ["list", "tree"],
        ),
    ] {
        if let Some(v) = db.read(key)?.filter(|v| choices.contains(&v.as_str())) {
            *dest = v;
        }
    }
    let mut extras = Map::new();
    associations(db, settings, &mut extras)?;
    if let Some(v) = directory(db, "netcatty_sftp_default_download_dir_v1")? {
        extras.insert("downloadDir".into(), v.into());
    }
    if let Some(v) = directory(db, "netcatty_sftp_last_download_dir_v1")? {
        settings.extras.insert("lastDownloadDir".into(), v.into());
    }
    if let Some(n) = db
        .read("netcatty_sftp_transfer_concurrency_v1")?
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|n| n.fract() == 0. && (1.0..=16.0).contains(n))
    {
        extras.insert("transferConcurrency".into(), (n as u8).into());
    }
    let millis = |key| -> Result<_, DomainError> {
        Ok(db.read(key)?.and_then(|s| s.trim().parse::<u64>().ok()))
    };
    let ttl = match millis("netcatty_ssh_transport_idle_ttl_ms_v1")? {
        Some(v) => Some(v),
        None => millis("netcatty_sftp_transfer_pool_idle_ttl_ms_v1")?,
    };
    let preset = match ttl {
        Some(0) => Some("Never"),
        Some(60_000) => Some("1 minute"),
        Some(300_000) => Some("5 minutes"),
        Some(900_000) => Some("15 minutes"),
        Some(1_800_000) => Some("30 minutes"),
        _ => None,
    };
    if let Some(preset) = preset {
        extras.insert("idleTtl".into(), preset.into());
    }
    if !extras.is_empty() {
        settings
            .extras
            .insert("sftpExtras".into(), Value::Object(extras));
    }

    if let Some(density) = db
        .read(DENSITY)?
        .filter(|s| matches!(s.as_str(), "compact" | "comfortable"))
    {
        envelope.local_ui.insert(DENSITY.into(), density.into());
    }
    if let Some(mut modes) = db
        .read(MODES)?
        .and_then(|v| serde_json::from_str::<Map<String, Value>>(&v).ok())
    {
        modes.retain(|id, v| !id.is_empty() && matches!(v.as_str(), Some("tree" | "list")));
        if !modes.is_empty() {
            envelope.local_ui.insert(MODES.into(), Value::Object(modes));
        }
    }
    file_display::seed(db, envelope)
}
