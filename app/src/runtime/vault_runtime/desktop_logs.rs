use super::*;
use netcatty_domain::models::{RemoteDesktopRecordingClip, RemoteDesktopSessionEvent};
use netcatty_domain::session_log::recording_clips;

/// Update only the targeted log in the current on-disk vault. Encoding can
/// complete even after its desktop tab or main window has closed.
pub(crate) fn update_log(
    store: &FileVaultStore,
    id: &str,
    edit: impl FnOnce(&mut ConnectionLog),
) -> Result<Option<ConnectionLog>, DomainError> {
    let mut updated = None;
    store.edit_snapshot(|snapshot| {
        if let Some(log) = snapshot.connection_logs.iter_mut().find(|l| l.id == id) {
            edit(log);
            updated = Some(log.clone());
        }
        Ok(())
    })?;
    Ok(updated)
}

pub(crate) fn set_recording_clips(log: &mut ConnectionLog, clips: Vec<RemoteDesktopRecordingClip>) {
    if let Some(last) = clips.last() {
        log.recording_id = Some(last.id.clone());
        log.extras
            .insert("recordingMimeType".into(), last.mime_type.clone().into());
        log.extras.insert(
            "recordingBytes".into(),
            clips
                .iter()
                .fold(0u64, |total, c| total.saturating_add(c.bytes))
                .into(),
        );
        log.extras.insert(
            "recordingDurationMs".into(),
            clips
                .iter()
                .fold(0u64, |total, c| total.saturating_add(c.duration_ms))
                .into(),
        );
        log.extras.insert(
            "recordingHasAudio".into(),
            clips.iter().any(|c| c.has_audio).into(),
        );
        log.recordings = Some(clips);
    } else {
        log.recording_id = None;
        log.recordings = None;
        for key in [
            "recordingMimeType",
            "recordingBytes",
            "recordingDurationMs",
            "recordingHasAudio",
        ] {
            log.extras.remove(key);
        }
    }
}
pub(crate) fn add_clip(log: &mut ConnectionLog, clip: RemoteDesktopRecordingClip) {
    let mut clips = recording_clips(log);
    clips.retain(|c| c.id != clip.id);
    clips.push(clip);
    if clips.len() > 50 {
        clips.drain(..clips.len() - 50);
    }
    set_recording_clips(log, clips);
}
pub(crate) fn event(
    log: &mut ConnectionLog,
    kind: &str,
    summary: &str,
    detail: Option<&str>,
    timestamp: i64,
) {
    let events = log.remote_desktop_events.get_or_insert_with(Vec::new);
    let trim = |s: &str, max: usize| {
        let s = s.trim();
        if s.chars().count() > max {
            format!("{}…", s.chars().take(max - 1).collect::<String>())
        } else {
            s.into()
        }
    };
    events.push(RemoteDesktopSessionEvent {
        id: Uuid::new_v4().to_string(),
        timestamp,
        kind: kind.into(),
        summary: trim(summary, 200),
        detail: detail.map(|s| trim(s, 240)).filter(|s| !s.is_empty()),
    });
    if events.len() > 100 {
        events.drain(..events.len() - 100);
    }
}

impl VaultRuntime {
    pub(crate) fn update_desktop_log(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut ConnectionLog),
    ) -> Result<Option<ConnectionLogItem>, DomainError> {
        let latest = update_log(&self.store, id, edit)?;
        Ok(latest.and_then(|l| self.adopt_log(l)))
    }
    pub(crate) fn refresh_desktop_media(&mut self) -> Result<Vec<ConnectionLogItem>, DomainError> {
        let snapshot = self.store.load_snapshot()?;
        Ok(snapshot
            .connection_logs
            .into_iter()
            .filter(|l| {
                matches!(
                    l.protocol,
                    netcatty_domain::HostProtocol::BuiltIn(
                        netcatty_domain::BuiltInHostProtocol::Vnc
                            | netcatty_domain::BuiltInHostProtocol::Rdp
                    )
                )
            })
            .filter_map(|l| self.adopt_log(l))
            .collect())
    }
    pub(crate) fn refresh_desktop_log(
        &mut self,
        id: &str,
    ) -> Result<Option<ConnectionLogItem>, DomainError> {
        let snapshot = self.store.load_snapshot()?;
        Ok(snapshot
            .connection_logs
            .into_iter()
            .find(|l| l.id == id)
            .and_then(|l| self.adopt_log(l)))
    }
    fn adopt_log(&mut self, log: ConnectionLog) -> Option<ConnectionLogItem> {
        let item = connection_log_item(&log);
        let slot = self
            .snapshot
            .connection_logs
            .iter_mut()
            .find(|l| l.id == log.id)?;
        if let Some(baseline) = self
            .last_saved
            .lock()
            .connection_logs
            .iter_mut()
            .find(|l| l.id == log.id)
        {
            *baseline = log.clone();
        }
        *slot = log;
        Some(item)
    }
}

impl VaultRuntime {
    pub(crate) fn remove_desktop_clip(
        &mut self,
        log_id: &str,
        clip_id: &str,
    ) -> Result<ConnectionLogItem, String> {
        let path = crate::runtime::rdp_vnc_runtime::playback::clip_path(self.root_dir(), clip_id)?;
        let mut staged = Vec::new();
        let mut result = None;
        let edit = self.store.edit_snapshot(|snapshot| {
            let shared = snapshot
                .connection_logs
                .iter()
                .any(|l| l.id != log_id && recording_clips(l).iter().any(|c| c.id == clip_id));
            let shared_poster = shared
                || snapshot.connection_logs.iter().any(|l| {
                    l.remote_desktop_meta
                        .as_ref()
                        .and_then(|m| m.thumbnail_id.as_deref())
                        == Some(clip_id)
                });
            if let Some(log) = snapshot.connection_logs.iter_mut().find(|l| l.id == log_id) {
                let mut clips = recording_clips(log);
                if clips.iter().any(|c| c.id == clip_id) {
                    for (original, keep) in [
                        (path.clone(), shared),
                        (path.with_extension("jpg"), shared_poster),
                    ] {
                        if keep {
                            continue;
                        }
                        match std::fs::symlink_metadata(&original) {
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                            Ok(meta) if meta.file_type().is_file() => {}
                            Ok(_) => {
                                return Err(DomainError::Storage("Invalid recording file.".into()))
                            }
                            Err(e) => return Err(DomainError::Storage(e.to_string())),
                        }
                        let tombstone =
                            original.with_extension(format!("{}.deleting", uuid::Uuid::new_v4()));
                        std::fs::rename(&original, &tombstone)
                            .map_err(|e| DomainError::Storage(e.to_string()))?;
                        staged.push((original, tombstone));
                    }
                    clips.retain(|c| c.id != clip_id);
                    set_recording_clips(log, clips);
                }
                result = Some(log.clone());
            }
            Ok(())
        });
        if let Err(e) = edit {
            let mut failure = e.to_string();
            for (original, backup) in staged.iter().rev() {
                if let Err(restore) = std::fs::rename(backup, original) {
                    failure.push_str(&format!(
                        ". Could not restore {}: {restore}",
                        original.display()
                    ));
                }
            }
            return Err(failure);
        }
        for (_, backup) in staged {
            std::fs::remove_file(backup).map_err(|e| e.to_string())?;
        }
        result
            .and_then(|l| self.adopt_log(l))
            .ok_or_else(|| "The connection log has been removed.".into())
    }
}
