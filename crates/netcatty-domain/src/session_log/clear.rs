use super::ACTIVE_FILES;
use regex::Regex;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ClearLogCounts {
    pub deleted: usize,
    pub failed: usize,
}

static OFFICIAL_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A(?:[^\r\n\x{2028}\x{2029}]+_)?[0-9]{4}-[0-9]{2}-[0-9]{2}(?i:T)[0-9]{2}-[0-9]{2}-[0-9]{2}\.(?i:txt|log|html)\z").unwrap()
});
static NUMBERED_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}-[0-9]{2}-[0-9]{2}-([1-9][0-9]*)\.(?:txt|log|html)\z").unwrap()
});

fn is_artifact(name: &OsStr, in_host: bool) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    OFFICIAL_NAME.is_match(name)
        || in_host
            && NUMBERED_NAME
                .captures(name)
                .is_some_and(|c| c[1].parse::<u64>().is_ok_and(|n| n >= 2))
}

/// Removes inactive artifacts in the configured directory and direct host directories.
/// A pure host counts once. Mixed hosts count each deleted file individually.
pub fn clear_inactive_logs(directory: &Path) -> io::Result<ClearLogCounts> {
    if directory.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "No session log directory specified",
        ));
    }
    let active = ACTIVE_FILES.lock().expect("session log target lock");
    let root = match directory.canonicalize() {
        Ok(path) => path,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ClearLogCounts::default()),
        Err(e) => return Err(e),
    };
    let entries = platform::Directory::open(&root)?;
    let active_ids = platform::identities(&active)?;
    let mut counts = ClearLogCounts::default();
    for name in entries.names()? {
        let result = match entries.kind(&name) {
            Ok(Kind::Directory) => {
                let keep_host = active.values().any(|parent| *parent == root.join(&name));
                clear_host(&entries, &name, keep_host, &active_ids, &mut counts)
            }
            Ok(Kind::File) if is_artifact(&name, false) => entries
                .remove_inactive(&name, &active_ids)
                .map(|removed| counts.deleted += usize::from(removed)),
            _ => continue,
        };
        if result.is_err() {
            counts.failed += 1;
        }
    }
    Ok(counts)
}

fn clear_host(
    root: &platform::Directory,
    name: &OsStr,
    mut mixed: bool,
    active: &platform::Identities,
    counts: &mut ClearLogCounts,
) -> io::Result<()> {
    let host = root.child(name)?;
    let mut logs = Vec::new();
    for child in host.names()? {
        if matches!(host.kind(&child), Ok(Kind::File)) && is_artifact(&child, true) {
            logs.push(child);
        } else {
            mixed = true;
        }
    }
    if logs.is_empty() {
        return Ok(());
    }

    let mut deleted = 0;
    let mut failed = 0;
    for child in logs {
        match host.remove_inactive(&child, active) {
            Ok(true) => deleted += 1,
            Ok(false) => mixed = true,
            Err(_) => failed += 1,
        }
    }
    if mixed {
        counts.deleted += deleted;
        counts.failed += failed;
    } else if failed > 0 {
        counts.failed += 1;
    } else {
        match root.remove_empty_child(name, host) {
            Ok(true) => counts.deleted += 1,
            Ok(false) => counts.deleted += deleted,
            // A concurrent addition turned this into a mixed host. Preserve it.
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => counts.deleted += deleted,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Other,
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::fs::{openat, statat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags};
    use std::collections::HashSet;
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

    pub(super) type Identities = HashSet<(u64, u64)>;
    pub(super) fn identities(active: &super::super::ActiveFiles) -> io::Result<Identities> {
        active
            .keys()
            .map(|handle| {
                let stat = handle.as_file().metadata()?;
                Ok((stat.dev(), stat.ino()))
            })
            .collect()
    }

    // Anchor child operations to the open directory, including if its pathname is replaced.
    pub(super) struct Directory(fs::File);
    impl Directory {
        pub fn open(path: &Path) -> io::Result<Self> {
            Ok(Self(
                openat(
                    rustix::fs::CWD,
                    path,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?
                .into(),
            ))
        }
        pub fn child(&self, name: &OsStr) -> io::Result<Self> {
            Ok(Self(
                openat(
                    &self.0,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?
                .into(),
            ))
        }
        pub fn names(&self) -> io::Result<Vec<OsString>> {
            let mut names = Vec::new();
            for entry in Dir::read_from(&self.0)? {
                let entry = entry?;
                let bytes = entry.file_name().to_bytes();
                if bytes != b"." && bytes != b".." {
                    names.push(OsStr::from_bytes(bytes).to_owned());
                }
            }
            Ok(names)
        }
        pub fn kind(&self, name: &OsStr) -> io::Result<Kind> {
            let st = statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            Ok(match FileType::from_raw_mode(st.st_mode) {
                FileType::RegularFile => Kind::File,
                FileType::Directory => Kind::Directory,
                _ => Kind::Other,
            })
        }
        pub fn remove_inactive(&self, name: &OsStr, active: &Identities) -> io::Result<bool> {
            let st = statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
                || active.contains(&(st.st_dev as u64, st.st_ino as u64))
            {
                return Ok(false);
            }
            unlinkat(&self.0, name, AtFlags::empty())?;
            Ok(true)
        }
        pub fn remove_empty_child(&self, name: &OsStr, child: Self) -> io::Result<bool> {
            let current = statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            let opened = rustix::fs::fstat(&child.0)?;
            if (current.st_dev, current.st_ino) != (opened.st_dev, opened.st_ino) {
                return Ok(false);
            }
            unlinkat(&self.0, name, AtFlags::REMOVEDIR)?;
            Ok(true)
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::PathBuf;
    use std::sync::Arc;

    pub(super) type Identities = std::collections::HashSet<Arc<same_file::Handle>>;
    pub(super) fn identities(active: &super::super::ActiveFiles) -> io::Result<Identities> {
        Ok(active.keys().cloned().collect())
    }

    // No FILE_SHARE_DELETE: while inspecting the directory its pathname cannot be replaced.
    pub(super) struct Directory {
        path: PathBuf,
        _guard: fs::File,
    }
    impl Directory {
        pub fn open(path: &Path) -> io::Result<Self> {
            const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            let file = fs::OpenOptions::new()
                .read(true)
                .share_mode(1 | 2)
                .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
                .open(path)?;
            let meta = file.metadata()?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other(
                    "Session log directory is not a regular directory",
                ));
            }
            Ok(Self {
                path: path.to_owned(),
                _guard: file,
            })
        }
        pub fn child(&self, name: &OsStr) -> io::Result<Self> {
            Self::open(&self.path.join(name))
        }
        pub fn names(&self) -> io::Result<Vec<OsString>> {
            fs::read_dir(&self.path)?
                .map(|e| e.map(|e| e.file_name()))
                .collect()
        }
        pub fn kind(&self, name: &OsStr) -> io::Result<Kind> {
            let meta = fs::symlink_metadata(self.path.join(name))?;
            Ok(if meta.file_attributes() & 0x400 != 0 {
                Kind::Other
            } else if meta.is_dir() {
                Kind::Directory
            } else if meta.is_file() {
                Kind::File
            } else {
                Kind::Other
            })
        }
        pub fn remove_inactive(&self, name: &OsStr, active: &Identities) -> io::Result<bool> {
            let path = self.path.join(name);
            if self.kind(name)? != Kind::File
                || active.contains(&same_file::Handle::from_path(&path)?)
            {
                return Ok(false);
            }
            fs::remove_file(path)?;
            Ok(true)
        }
        pub fn remove_empty_child(&self, name: &OsStr, child: Self) -> io::Result<bool> {
            drop(child);
            fs::remove_dir(self.path.join(name))?;
            Ok(true)
        }
    }
}

#[cfg(test)]
#[path = "clear_tests.rs"]
mod tests;
