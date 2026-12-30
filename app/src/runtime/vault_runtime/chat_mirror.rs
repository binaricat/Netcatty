//! Protective backup generations before replacing or evicting local chat history.
use super::{
    DomainError, FileVaultStore, VaultSnapshot,
    chat_sessions::ChatSessionStore,
};
use parking_lot::Mutex;
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_GENERATIONS: usize = 5;
static WRITER: Mutex<()> = Mutex::new(());

fn generations(root: &Path) -> Vec<PathBuf> {
    let mut files = std::fs::read_dir(root.join("ai-sessions-backup"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| {
            f.file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("ai-sessions-") && s.ends_with(".json"))
        })
        .map(|f| f.path())
        .collect::<Vec<_>>();
    files.sort_unstable_by(|a, b| b.cmp(a));
    files
}
fn write_generation(root: &Path, records: &[Value]) -> Result<(), DomainError> {
    if FileVaultStore::desktop_profile_attached(root) {
        return Ok(());
    }
    let bytes = serde_json::to_vec(records).map_err(|e| DomainError::Storage(e.to_string()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(DomainError::Storage("Chat backup exceeds 64 MiB".into()));
    }
    if let Some(last) = generations(root).first() {
        if last.metadata().is_ok_and(|m| m.len() == bytes.len() as u64)
            && std::fs::read(last).is_ok_and(|old| old == bytes)
        {
            return Ok(());
        }
    }
    let dir = root.join("ai-sessions-backup");
    let mut timestamp = chrono::Utc::now();
    let destination = loop {
        let path = dir.join(format!(
            "ai-sessions-{}.json",
            timestamp.format("%Y%m%dT%H%M%S-%3fZ")
        ));
        if !path.exists() {
            break path;
        }
        timestamp += chrono::Duration::milliseconds(1);
    };
    crate::runtime::settings_runtime::write_atomic(&destination, &bytes)?;
    for file in generations(root).into_iter().skip(MAX_GENERATIONS) {
        let _ = std::fs::remove_file(file);
    }
    Ok(())
}

pub(super) fn before_replacement(root: &Path, records: &[Value]) -> Result<(), DomainError> {
    let _writer = WRITER.lock();
    write_generation(root, records)
}

pub(super) fn before_eviction(root: &Path, records: &[Value]) {
    let _writer = WRITER.lock();
    let _ = write_generation(root, records);
}

impl ChatSessionStore {
    pub(super) fn edit_chats(
        &self,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        self.0.edit_chats_if_changed(|snapshot| edit(snapshot).map(|_| true))?;
        Ok(())
    }
}
