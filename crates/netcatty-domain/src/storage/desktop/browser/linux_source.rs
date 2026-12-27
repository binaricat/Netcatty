//! Late recovery requires explicit evidence that the Electron profile is unlocked.
use super::{invalid, source_bytes, DomainError, BOOKMARKS};
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(super) struct Source {
    local: PathBuf,
    root: PathBuf,
    directories: Arc<[File; 2]>,
}

fn directory(path: &Path) -> Result<File, DomainError> {
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let file = File::from(
        openat2(CWD, path, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS)
            .map_err(|_| invalid())?,
    );
    let meta = file.metadata().map_err(|_| invalid())?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o022 != 0 {
        return Err(invalid());
    }
    Ok(file)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lock {
    enabled: bool,
    #[serde(default)]
    system_unlock_enabled: bool,
    #[serde(default)]
    system_unlock_auto_prompt_enabled: bool,
    password_verifier: Option<()>,
    timeout_minutes: Option<u64>,
}

impl Source {
    pub(super) fn new(local: &Path) -> Result<Self, DomainError> {
        let native = crate::profile_directory::profile_directory().ok_or_else(invalid)?;
        let root = dirs::config_dir()
            .ok_or_else(invalid)?
            .join(super::super::ELECTRON_NAME);
        Self::paired(local, native, root)
    }

    fn paired(local: &Path, native: PathBuf, root: PathBuf) -> Result<Self, DomainError> {
        if local != native || !native.is_absolute() || !root.is_absolute() || root == local {
            return Err(invalid());
        }
        let directories = Arc::new([directory(local)?, directory(&root)?]);
        Ok(Self {
            local: native,
            root,
            directories,
        })
    }

    pub(super) fn check(&self, local: &Path) -> Result<(), DomainError> {
        if local != self.local
            || !matches!(fs::symlink_metadata(local.join(".electron-first-window")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(invalid());
        }
        for (path, pinned) in [local, &self.root].into_iter().zip(self.directories.iter()) {
            let now = directory(path)?.metadata().map_err(|_| invalid())?;
            let original = pinned.metadata().map_err(|_| invalid())?;
            if (now.dev(), now.ino()) != (original.dev(), original.ino()) {
                return Err(invalid());
            }
        }
        // First-run lock_record treats a missing file as disabled. That fallback
        // cannot authorize a preview in an already populated native profile.
        let file = super::super::indexed_db::open(&self.root.join("app-lock-settings.json"))
            .map_err(|_| invalid())?;
        let mut bytes = Vec::new();
        file.take(8192)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        let lock: Lock = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if bytes.len() >= 8192
            || lock.enabled
            || lock.system_unlock_enabled
            || lock.system_unlock_auto_prompt_enabled
            || lock.password_verifier.is_some()
            || !matches!(lock.timeout_minutes, None | Some(0 | 1 | 5 | 15 | 30 | 60))
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn read(&self, local: &Path) -> Result<Vec<u8>, DomainError> {
        self.check(local)?;
        let bytes = source_bytes(&self.root, BOOKMARKS).ok_or_else(invalid)?;
        self.check(local)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
