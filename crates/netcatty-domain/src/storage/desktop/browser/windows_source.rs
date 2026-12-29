//! Keep the portable directories in place until the recovery plan is dropped.
use super::{invalid, source_bytes, unlocked, DomainError, BOOKMARKS};
use crate::profile_directory::{electron_directory, profile_directory};
use std::fs::{self, File};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

#[derive(Clone, Debug)]
pub(super) struct Source {
    local: PathBuf,
    root: PathBuf,
    _directories: Arc<Vec<File>>,
}

impl Source {
    pub(super) fn new(local: &Path) -> Result<Self, DomainError> {
        Self::paired(
            local,
            profile_directory().ok_or_else(invalid)?,
            electron_directory().ok_or_else(invalid)?,
        )
    }

    fn paired(local: &Path, native: PathBuf, root: PathBuf) -> Result<Self, DomainError> {
        if local != native
            || (native != root.join("netcatty-gpui") && native != root.join("native-v2"))
            || !root.is_absolute()
            || root.file_name() != Some("data".as_ref())
            || !matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            || root.components().any(|c| c == Component::ParentDir)
        {
            return Err(invalid());
        }
        // Pin parents first: a junction or a renamed ancestor must not redirect a later read.
        let mut directories = Vec::new();
        for path in native
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .skip(1)
        {
            let file = File::options()
                .access_mode(0)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(|_| invalid())?;
            let meta = file.metadata().map_err(|_| invalid())?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(invalid());
            }
            directories.push(file);
        }
        Ok(Self {
            local: native,
            root,
            _directories: Arc::new(directories),
        })
    }

    pub(super) fn check(&self, local: &Path) -> Result<(), DomainError> {
        // First-run unlocked() accepts a missing record. Explicit recovery requires
        // an existing record pinned against deletion during that check.
        let _record = super::indexed_db::open(&self.root.join("app-lock-settings.json"))
            .map_err(|_| invalid())?;
        // desktop_import_pending can resume a staged import. Preview must never do that.
        if local != self.local
            || !matches!(fs::symlink_metadata(local.join(".electron-first-window")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            || !unlocked(&self.root)?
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
mod tests {
    use super::*;

    #[test]
    fn portable_source_rechecks_without_resuming_or_writing() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = base.join("data");
        let local = root.join("netcatty-gpui");
        fs::create_dir_all(&local).unwrap();
        let path = root.join(BOOKMARKS);
        let lock = root.join("app-lock-settings.json");
        let receipt = local.join(".electron-first-window");
        fs::write(&path, b"[]").unwrap();
        assert!(Source::paired(&base, local.clone(), root.clone()).is_err());
        assert!(Source::paired(&local, local.clone(), base.join("netcatty")).is_err());
        let source = Source::paired(&local, local.clone(), root.clone()).unwrap();
        assert!(source.read(&local).is_err());
        fs::write(&lock, r#"{"enabled":false}"#).unwrap();
        assert_eq!(source.read(&local).unwrap(), b"[]");
        assert!(source.read(&base).is_err());
        assert!(fs::rename(&root, base.join("other")).is_err());
        for state in [r#"{"enabled":true}"#, "{}", "{"] {
            fs::write(&lock, state).unwrap();
            assert!(source.read(&local).is_err());
        }
        fs::write(&lock, r#"{"enabled":false}"#).unwrap();
        fs::write(&receipt, b"pending").unwrap();
        assert!(source.read(&local).is_err());
        assert_eq!(fs::read(&receipt).unwrap(), b"pending");
        fs::remove_file(receipt).unwrap();
        fs::write(&path, b"[{}]").unwrap();
        assert_eq!(source.read(&local).unwrap(), b"[{}]");
        fs::hard_link(&path, base.join("alias")).unwrap();
        assert!(source.read(&local).is_err());
        drop(source);
        assert_eq!(fs::read_dir(&local).unwrap().count(), 0);
        fs::rename(&root, base.join("other")).unwrap();
        fs::remove_dir_all(base).unwrap();
    }
}
