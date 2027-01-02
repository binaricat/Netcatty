//! Local Storage history and preference decoding.
use super::*;

// Strict callers use Db directly. Only the detached snapshot has already
// completed all storage I/O and validated the LevelDB before reading keys.
pub(super) trait Reader {
    // Detached imports and snapshots never authorize a command.
    fn verified_version(&self, _row: &Value) -> Result<Option<String>, DomainError> {
        Ok(None)
    }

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

// A recoverable preference field does not mean a vault record is missing.
pub(super) struct Preferences<'a>(pub(super) &'a dyn Reader);

impl Reader for Preferences<'_> {
    fn read(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.0.read(key)
    }

    fn recovering(&self) -> bool {
        self.0.recovering()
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
    pub(super) fn read_history(&self, doc: &mut Value) -> Result<(), DomainError> {
        doc["connectionLogs"] = self.read_replay_logs()?;
        self.read_commands(doc)
    }

    fn read_commands(&self, doc: &mut Value) -> Result<(), DomainError> {
        let mut rows = (self as &dyn Reader).json::<Vec<Value>>(SHELL)?.unwrap_or_default();
        let count = rows.len();
        rows.retain(shell_row);
        if rows.len() != count { self.malformed(); }
        doc["shellHistory"] = Value::Array(rows);
        completions::seed(self, doc)?;
        Ok(())
    }

    fn command_history_snapshot(&self) -> Result<VaultSnapshot, DomainError> {
        let mut doc = json!({});
        self.read_commands(&mut doc)?;
        serde_json::from_value(doc).map_err(|_| invalid())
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
    /// Record a command against the current history, without round-tripping
    /// connection logs or writing a stale window's vault back to the profile.
    pub fn edit_desktop_commands(
        &self,
        cleared: bool,
        update: impl FnOnce(&mut Vec<crate::models::ShellHistoryEntry>, &mut Vec<crate::completion_history::Entry>),
    ) -> Result<VaultSnapshot, DomainError> {
        let data = self.desktop.as_ref().ok_or_else(invalid)?;
        let _lock = self.write_lock()?;
        let mut snapshot = data.command_history_snapshot()?;
        snapshot.completion_history_cleared |= cleared;
        update(&mut snapshot.shell_history, &mut snapshot.completion_history);
        let mut commands = json!({
            "shellHistory": snapshot.shell_history,
            "completionHistory": snapshot.completion_history,
            "completionHistoryCleared": snapshot.completion_history_cleared,
        });
        let mut updates = Vec::new();
        data.stage_history(&mut commands, &mut updates, &mut Vec::new())?;
        data.db.commit(&updates)?;
        Ok(snapshot)
    }

    /// Import local shell history only once, while serializing with a history clear.
    pub fn seed_desktop_completions(
        &self,
        host: String,
        commands: Vec<String>,
    ) -> Result<VaultSnapshot, DomainError> {
        let data = self.desktop.as_ref().ok_or_else(invalid)?;
        let _lock = self.write_lock()?;
        let mut snapshot = data.command_history_snapshot()?;
        if commands.is_empty() || snapshot.completion_history_cleared
            || completions::was_seeded(data.as_ref(), &host)?
        {
            return Ok(snapshot);
        }

        let now = chrono::Utc::now().timestamp_millis();
        for command in commands.iter().rev() {
            crate::completion_history::record(
                &mut snapshot.completion_history, command, &host, std::env::consts::OS, now,
            );
        }
        let mut doc = json!({
            "completionHistory": snapshot.completion_history,
            "completionSeededHosts": [&host],
        });
        let mut updates = Vec::new();
        let mut seeded = Vec::new();
        completions::stage(data, &mut doc, &mut updates, &mut seeded)?;
        let mut updates: Vec<(&str, _)> = updates;
        updates.extend(seeded.iter().map(|key| (key.as_str(), Some("true".into()))));
        data.db.commit(&updates)?;
        snapshot.completion_seeded_hosts.push(host);
        Ok(snapshot)
    }

    /// Read a count only. Never prune backups as a side effect of opening the profile.
    pub fn desktop_backup_retention(&self) -> Result<Option<usize>, DomainError> {
        Self::read_retention(self.desktop.as_ref().ok_or_else(invalid)?.db.as_ref())
    }

    pub fn set_desktop_backup_retention(&self, count: usize) -> Result<(), DomainError> {
        self.desktop.as_ref().ok_or_else(invalid)?.db.commit(&[(RETENTION, Some(count.to_string()))])
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn recover_preferences(
        db: &Db,
        local: &Path,
        partial: &mut bool,
    ) -> Result<Box<SettingsDiskEnvelope>, DomainError> {
        Self::standalone_preferences(&Recovery(db, std::cell::Cell::from_mut(partial)), local)
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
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
        let db = &Preferences(db);
        preferences::seed_local_ui(db, initial)?;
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
