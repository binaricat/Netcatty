//! First-run decoding shared by the installed and read-only profile adapters.
use super::*;

/// Mirror Electron's getConnectionLogRecordingClips before typed decoding.
/// A malformed or repeated reference must not discard the entire history row
/// or prevent fallback to the legacy recordingId.
fn normalize_recording_refs(row: &mut Value) {
    if row.get("recordingId").is_some_and(|id| !id.is_string()) {
        row["recordingId"] = Value::Null;
    }
    let Some(clips) = row.get_mut("recordings") else {
        return;
    };
    let Some(entries) = clips.as_array_mut() else {
        *clips = Value::Null;
        return;
    };
    let mut seen = std::collections::HashSet::new();
    entries.retain_mut(|clip| {
        let keep = clip
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty() && seen.insert(id.to_owned()));
        if !keep {
            return false;
        }
        // Electron accepts an ID alone. Fill only unreadable metadata in the
        // imported snapshot, so the recording stays accessible by that ID.
        for field in ["startedAt", "endedAt", "durationMs", "bytes"] {
            let valid = match field {
                "startedAt" | "endedAt" => clip[field].is_i64(),
                _ => clip[field].is_u64(),
            };
            if !valid {
                clip[field] = Value::from(0);
            }
        }
        if !clip["mimeType"].is_string() {
            clip["mimeType"] = Value::from("video/webm");
        }
        if !clip["hasAudio"].is_boolean() {
            clip["hasAudio"] = Value::Bool(false);
        }
        for field in ["width", "height"] {
            if clip
                .get(field)
                .is_some_and(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()).is_none())
            {
                clip[field] = Value::Null;
            }
        }
        if clip.get("hasThumbnail").is_some_and(|v| !v.is_boolean()) {
            clip["hasThumbnail"] = Value::Null;
        }
        true
    });
}

impl Desktop {
    pub(super) fn read_history(&self, doc: &mut Value) -> Result<bool, DomainError> {
        // Only on first load without a sidecar. Never re-import cleared history
        // or mutate Electron's IndexedDB replay data and associated references.
        for &(name, field) in electron::HISTORY {
            let Some(raw) = self.db.read(name)? else {
                continue;
            };
            let Ok(mut rows) = serde_json::from_str::<Vec<Value>>(&raw) else {
                continue;
            };
            rows.retain_mut(|row| match field {
                "shellHistory" => crate::models::ShellHistoryEntry::deserialize(&*row).is_ok(),
                "connectionLogs" => {
                    normalize_recording_refs(row);
                    crate::models::ConnectionLog::deserialize(&*row).is_ok()
                }
                _ => false,
            });
            if field == "connectionLogs" {
                // Older releases stored a separate id -> terminal output map in
                // localStorage. Never apply a stale map after IndexedDB migration.
                if self
                    .db
                    .read("netcatty_connection_log_terminal_data_rev_v1")?
                    .is_none()
                {
                    if let Some(replay) = self
                        .db
                        .read("netcatty_connection_log_terminal_data_v1")?
                        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                    {
                        for row in &mut rows {
                            if row["terminalData"].as_str().is_some_and(|s| !s.is_empty()) {
                                continue;
                            }
                            if let Some(text) = row["id"]
                                .as_str()
                                .and_then(|id| replay.get(id))
                                .and_then(Value::as_str)
                            {
                                row["terminalData"] = text.into();
                            }
                        }
                    }
                }
            }
            doc[field] = Value::Array(rows);
        }
        let completions = completions::seed(&self.db, doc)?;
        let history = indexed_db::seed(self, doc)?;
        Ok(browser::seed(&self.root, doc) || history || completions)
    }
}
impl FileVaultStore {
    /// Read a count only. Never prune backups as a side effect of opening the profile.
    pub fn desktop_backup_retention(&self) -> Result<Option<usize>, DomainError> {
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            return Self::read_retention(&data.db);
        }
        // Read only the device-local count, without loading credentials or
        // reopening the Electron database after detaching.
        #[derive(serde::Deserialize)]
        struct Local {
            #[serde(rename = "localUi", default)]
            ui: std::collections::BTreeMap<String, Value>,
        }
        let count = |ui: &std::collections::BTreeMap<String, Value>| {
            ui.get(RETENTION)?
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
        };
        match fs::read(self.root_dir().join(SETTINGS_FILE_NAME)) {
            Ok(raw) => Ok(serde_json::from_slice::<Local>(&raw)
                .ok()
                .and_then(|s| count(&s.ui))),
            #[cfg(any(target_os = "linux", windows))]
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            #[cfg(target_os = "macos")]
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(INITIAL_SETTINGS
                .get()
                .filter(|(root, _)| root == self.root_dir())
                .and_then(|(_, initial)| count(&initial.local_ui))),
            Err(_) => Err(invalid()),
        }
    }

    pub(super) fn standalone_preferences(
        db: &Db,
        local: &Path,
    ) -> Result<Box<SettingsDiskEnvelope>, DomainError> {
        let mut initial = Box::<SettingsDiskEnvelope>::default();
        FileVaultStore::seed_from_db(db, &mut initial)?;
        use crate::side_panel::{SIDE_PANEL_POSITION_KEY, preset};
        if let Some(position) = db
            .read(SIDE_PANEL_POSITION_KEY)?
            .filter(|p| matches!(p.as_str(), "left" | "right" | "bottom"))
        {
            initial
                .local_ui
                .insert(SIDE_PANEL_POSITION_KEY.into(), position.into());
        }
        if let Some(raw) = db
            .read(preset::PRESET_KEY)?
            .as_deref()
            .and_then(preset::decode)
            .as_ref()
            .and_then(preset::encode)
        {
            initial
                .local_ui
                .insert(preset::PRESET_KEY.into(), raw.into());
        }
        // Never lower the retention of an existing native backup collection.
        if !local
            .join(BACKUPS_DIR_NAME)
            .try_exists()
            .map_err(|_| invalid())?
        {
            if let Some(count) = FileVaultStore::read_retention(db)? {
                initial.local_ui.insert(RETENTION.into(), count.into());
            }
        }
        Ok(initial)
    }
    pub(super) fn seed_from_db(
        db: &Db,
        initial: &mut SettingsDiskEnvelope,
    ) -> Result<(), DomainError> {
        preferences::seed_announcements(db, initial)?;
        chat::seed(db, initial)?;
        display::seed(db, initial)?;
        terminal::seed_toolbar(db, initial)?;
        hosts::seed(db, initial)?;
        sftp::seed(db, initial)?;
        let settings = &mut initial.settings;
        preferences::seed(db, settings)?;
        shortcuts::seed(db, settings)?;
        let read_flag =
            |key| -> Result<bool, DomainError> { Ok(db.read(key)?.as_deref() == Some("true")) };
        let read_tab = |key| -> Result<Option<String>, DomainError> {
            Ok(db.read(key)?.filter(|value| {
                matches!(
                    value.as_str(),
                    "sftp"
                        | "browser"
                        | "scripts"
                        | "history"
                        | "theme"
                        | "system"
                        | "notes"
                        | "ai"
                )
            }))
        };
        settings.terminal_side_panel_auto_open =
            read_flag("netcatty_terminal_side_panel_auto_open_v1")?;
        settings.terminal_side_panel_auto_open_tab =
            read_tab("netcatty_terminal_side_panel_auto_open_tab_v1")?;
        settings.local_shell_side_panel_auto_open =
            read_flag("netcatty_local_shell_side_panel_auto_open_v1")?;
        settings.local_shell_side_panel_auto_open_tab =
            read_tab("netcatty_local_shell_side_panel_auto_open_tab_v1")?;
        terminal::seed(db, settings)
    }

    pub(super) fn read_retention(db: &Db) -> Result<Option<usize>, DomainError> {
        Ok(db
            .read(RETENTION)?
            .as_deref()
            .and_then(Self::parse_retention))
    }

    pub(super) fn parse_retention(raw: &str) -> Option<usize> {
        // localStorageAdapter.readNumber uses parseInt(value, 10) before clamping.
        let raw = raw.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        let sign = usize::from(raw.starts_with(['+', '-']));
        let digits = raw[sign..].bytes().take_while(u8::is_ascii_digit).count();
        let n = raw[..sign + digits].parse::<f64>().ok()?;
        n.is_finite().then(|| n.clamp(1., 100.) as usize)
    }
}
