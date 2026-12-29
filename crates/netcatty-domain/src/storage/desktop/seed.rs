//! Local Storage history and preference decoding.
use super::*;

// Strict callers use Db directly. Only the detached snapshot has already
// completed all storage I/O and validated the LevelDB before reading keys.
pub(super) trait Reader {
    fn read(&self, key: &str) -> Result<Option<String>, DomainError>;
    fn malformed(&self) {}
    fn recovering(&self) -> bool {
        false
    }

    fn flag(&self, key: &str) -> Result<Option<bool>, DomainError> {
        Ok(self
            .read(key)?
            .and_then(|v| v.parse().inspect_err(|_| self.malformed()).ok()))
    }
}

impl dyn Reader + '_ {
    pub(super) fn json<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
    ) -> Result<Option<T>, DomainError> {
        Ok(self.read(key)?.and_then(|raw| {
            serde_json::from_str(&raw)
                .inspect_err(|_| self.malformed())
                .ok()
        }))
    }
}

impl Reader for Db {
    fn read(&self, key: &str) -> Result<Option<String>, DomainError> {
        Db::read(self, key)
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
pub(super) struct Recovery<'a>(pub(super) &'a Db, pub(super) &'a std::cell::Cell<bool>);

#[cfg(all(test, any(windows, target_os = "linux")))]
impl Reader for Recovery<'_> {
    fn malformed(&self) {
        self.1.set(true);
    }
    fn recovering(&self) -> bool {
        true
    }

    fn read(&self, key: &str) -> Result<Option<String>, DomainError> {
        let malformed = || {
            self.malformed();
            // An unreadable marker must not resurrect old history or
            // override a quarantine. Keep presence distinct from absence.
            match key {
                completions::CLEARED | completions::LOCAL_SEEDED => Some("true".into()),
                "netcatty_restore_previous_session_v1"
                | "netcatty_ssh_deep_link_enabled_v1"
                | "netcatty_jms_deep_link_enabled_v1" => Some("false".into()),
                "netcatty_connection_log_terminal_data_rev_v1"
                | "netcatty_ai_sessions_idb_recovery_v1"
                | "netcatty_ai_privacy_v1"
                | "netcatty_ai_external_mcp_redaction_v1"
                | "netcatty_ai_command_blocklist_v1"
                | "netcatty_term_settings_v1"
                | "netcatty_ai_active_session_map_v1" => Some(String::new()),
                _ => None,
            }
        };
        self.0.read_optional(key, malformed)
    }
}

/// Mirror Electron's getConnectionLogRecordingClips before typed decoding.
/// A malformed or repeated reference must not discard the entire history row
/// or prevent fallback to the legacy recordingId.
pub(super) fn normalize_recording_refs(row: &mut Value) {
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

// Do not guess required identifiers, protocol, or timestamps: replay and
// recordings are joined by id. Only discard invalid optional metadata.
pub(super) fn repair_log(row: &mut Value) -> bool {
    use crate::models::*;
    let Some(fields) = row.as_object_mut() else {
        return false;
    };
    fields.retain(|key, value| {
        value.is_null()
            || match key.as_str() {
                "sessionId"
                | "hostOs"
                | "hostDistro"
                | "hostIconColorCustom"
                | "terminalData"
                | "themeId" => value.is_string(),
                "hostIconMode" => HostIconMode::deserialize(&*value).is_ok(),
                "hostIconId" => HostIconId::deserialize(&*value).is_ok(),
                "hostIconColorMode" => HostIconColorMode::deserialize(&*value).is_ok(),
                "hostIconColor" => HostIconColorId::deserialize(&*value).is_ok(),
                "endTime" => value.is_i64(),
                "fontSize" => value.as_f64().is_some_and(|n| (n as f32).is_finite()),
                "remoteDesktopMeta" => value.as_object_mut().is_some_and(|meta| {
                    meta.retain(|k, v| {
                        RemoteDesktopSessionMetadata::deserialize(json!({(k): v})).is_ok()
                    });
                    true
                }),
                "remoteDesktopEvents" => value.as_array_mut().is_some_and(|events| {
                    events.retain_mut(|event| {
                        if event.get("detail").is_some_and(|v| !v.is_string()) {
                            event["detail"] = Value::Null;
                        }
                        RemoteDesktopSessionEvent::deserialize(&*event).is_ok()
                    });
                    true
                }),
                _ => true,
            }
    });
    ConnectionLog::deserialize(&*row).is_ok()
}

const SHELL: &str = "netcatty_shell_history_v1";

fn shell_row(row: &Value) -> bool {
    row["id"].as_str().is_some_and(|id| !id.trim().is_empty())
        && crate::models::ShellHistoryEntry::deserialize(row).is_ok()
}

impl Desktop {
    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn recover_history(
        &self,
        doc: &mut Value,
        partial: &mut bool,
    ) -> Result<(), DomainError> {
        let db = Recovery(&self.db, std::cell::Cell::from_mut(partial));
        self.local_history(&db, doc)?;
        indexed_db::seed(self, &db, doc, false)?;
        browser::seed(&self.root, doc);
        Ok(())
    }

    pub(super) fn read_history(&self, doc: &mut Value) -> Result<bool, DomainError> {
        doc["connectionLogs"] = self.read_replay_logs()?;
        let mut found = doc["connectionLogs"].as_array().is_some_and(|rows| !rows.is_empty());
        let mut rows = (self as &dyn Reader).json::<Vec<Value>>(SHELL)?.unwrap_or_default();
        let count = rows.len();
        rows.retain(shell_row);
        if rows.len() != count { self.malformed(); }
        found |= !rows.is_empty();
        doc["shellHistory"] = Value::Array(rows);
        Ok(completions::seed(self, doc)? || found)
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    fn local_history(&self, db: &dyn Reader, doc: &mut Value) -> Result<bool, DomainError> {
        let mut found = false;
        for &(name, field) in electron::HISTORY {
            doc[field] = json!([]);
            let Some(raw) = db.read(name)? else {
                continue;
            };
            let Ok(original) = serde_json::from_str::<Vec<Value>>(&raw) else {
                db.malformed();
                continue;
            };
            found = true;
            let mut rows = original;
            let count = rows.len();
            rows.retain_mut(|row| {
                if field == "shellHistory" { return shell_row(row); }
                if !row["id"].as_str().is_some_and(|id| !id.trim().is_empty()) { return false; }
                normalize_recording_refs(row);
                if crate::models::ConnectionLog::deserialize(&*row).is_ok() { return true; }
                db.malformed();
                repair_log(row)
            });
            if rows.len() != count {
                db.malformed();
            }
            if field == "connectionLogs" {
                // Older releases stored a separate id -> terminal output map in
                // localStorage. Never apply a stale map after IndexedDB migration.
                if db
                    .read("netcatty_connection_log_terminal_data_rev_v1")?
                    .is_none()
                {
                    if let Some(replay) =
                        db.json::<Value>("netcatty_connection_log_terminal_data_v1")?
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
        Ok(completions::seed(db, doc)? || found)
    }

    pub(super) fn stage_history(
        &self,
        doc: &mut Value,
        updates: &mut Vec<(&'static str, Option<String>)>,
        seeded: &mut Vec<String>,
    ) -> Result<std::collections::BTreeMap<String, Option<String>>, DomainError> {
        completions::stage(self, doc, updates, seeded)?;
        if let Some(value) = doc.as_object_mut().ok_or_else(invalid)?.remove("shellHistory") {
            let Value::Array(mut next) = value else { return Err(invalid()) };
            let raw = match self.db.read_optional(SHELL, || Some(String::new()))? {
                Some(text) => match serde_json::from_str::<Vec<Value>>(&text) {
                    Ok(rows) => rows,
                    Err(_) if next.is_empty() => Vec::new(),
                    Err(_) => return Err(invalid()),
                },
                None => Vec::new(),
            };
            // ShellHistoryEntry flattens unknown fields. Keep opaque siblings that
            // could not be represented in the editable snapshot as well.
            let (visible, hidden): (Vec<_>, Vec<_>) = raw.into_iter().partition(shell_row);
            if next != visible {
                next.extend(hidden);
                updates.push((SHELL, Some(Value::Array(next).to_string())));
            }
        }
        self.stage_replay_logs(doc, updates)
    }
}
impl FileVaultStore {
    /// Read a count only. Never prune backups as a side effect of opening the profile.
    pub fn desktop_backup_retention(&self) -> Result<Option<usize>, DomainError> {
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(INITIAL_SETTINGS
                .get()
                .filter(|(root, _)| root == self.root_dir())
                .and_then(|(_, initial)| count(&initial.local_ui))),
            Err(_) => Err(invalid()),
        }
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn recover_preferences(
        db: &Db,
        local: &Path,
        partial: &mut bool,
    ) -> Result<Box<SettingsDiskEnvelope>, DomainError> {
        Self::standalone_preferences(&Recovery(db, std::cell::Cell::from_mut(partial)), local)
    }

    pub(super) fn standalone_preferences(
        db: &dyn Reader,
        local: &Path,
    ) -> Result<Box<SettingsDiskEnvelope>, DomainError> {
        let mut initial = Box::<SettingsDiskEnvelope>::default();
        FileVaultStore::seed_from_db(db, &mut initial)?;
        use crate::side_panel::{preset, SIDE_PANEL_POSITION_KEY};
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
        db: &dyn Reader,
        initial: &mut SettingsDiskEnvelope,
    ) -> Result<(), DomainError> {
        chat::seed(db, initial)?;
        // Device preferences have their own defaults. A discarded layout or
        // appearance option does not mean a vault record is missing.
        struct Preferences<'a>(&'a dyn Reader);
        impl Reader for Preferences<'_> {
            fn read(&self, key: &str) -> Result<Option<String>, DomainError> {
                self.0.read(key)
            }
            fn recovering(&self) -> bool { self.0.recovering() }
        }
        let db = &Preferences(db);
        preferences::seed_announcements(db, initial)?;
        display::seed(db, initial)?;
        terminal::seed_toolbar(db, initial)?;
        hosts::seed(db, initial)?;
        sftp::seed(db, initial)?;
        let settings = &mut initial.settings;
        preferences::seed(db, settings)?;
        shortcuts::seed(db, settings)?;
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
        settings.terminal_side_panel_auto_open = db
            .flag("netcatty_terminal_side_panel_auto_open_v1")?
            .unwrap_or(false);
        settings.terminal_side_panel_auto_open_tab =
            read_tab("netcatty_terminal_side_panel_auto_open_tab_v1")?;
        settings.local_shell_side_panel_auto_open = db
            .flag("netcatty_local_shell_side_panel_auto_open_v1")?
            .unwrap_or(false);
        settings.local_shell_side_panel_auto_open_tab =
            read_tab("netcatty_local_shell_side_panel_auto_open_tab_v1")?;
        terminal::seed(db, settings)
    }

    pub(super) fn read_retention(db: &dyn Reader) -> Result<Option<usize>, DomainError> {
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
