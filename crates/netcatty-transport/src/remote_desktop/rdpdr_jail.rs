//! Strict RDPDR path jail (`electron/bridges/remoteDesktopRdpdrBridge.cjs`).
//!
//! Relative paths may not contain `..`, NUL, or Windows alternate-data-stream
//! colons. Existing paths and the nearest existing ancestor must canonicalize
//! inside the share root. Escaping symlinks are denied.

use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod session;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::RestrictedShare;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod platform;

pub const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
pub const STATUS_OBJECT_PATH_NOT_FOUND: u32 = 0xC000_003A;
pub const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRelativePath {
    pub segments: Vec<String>,
    pub rel_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathJailError {
    Denied,
    NotFound,
    Collision,
    Io(String),
}

impl PathJailError {
    pub fn nt_status(&self) -> u32 {
        match self {
            Self::Denied => STATUS_ACCESS_DENIED,
            Self::Collision => 0xC000_0035,
            Self::NotFound => STATUS_OBJECT_PATH_NOT_FOUND,
            Self::Io(_) => STATUS_OBJECT_NAME_NOT_FOUND,
        }
    }
}

pub fn is_path_inside_root(canonical_root: &Path, candidate: &Path) -> bool {
    if candidate == canonical_root {
        return true;
    }
    let mut prefix = canonical_root.to_path_buf();
    if !prefix.as_os_str().to_string_lossy().ends_with(std::path::MAIN_SEPARATOR) {
        prefix.push("");
    }
    let prefix = prefix.to_string_lossy();
    let candidate = candidate.to_string_lossy();
    candidate.starts_with(prefix.as_ref())
}

pub fn parse_and_validate_relative_path(raw_path: Option<&str>) -> Result<ParsedRelativePath, PathJailError> {
    let Some(raw_path) = raw_path else {
        return Ok(ParsedRelativePath {
            segments: Vec::new(),
            rel_path: String::new(),
        });
    };
    if raw_path.contains('\0') || raw_path.contains(':') {
        return Err(PathJailError::Denied);
    }
    let mut segments = Vec::new();
    for segment in raw_path.replace('\\', "/").split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(PathJailError::Denied);
        }
        segments.push(segment.to_string());
    }
    let rel_path = segments.join("/");
    Ok(ParsedRelativePath { segments, rel_path })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JailedPath {
    pub exists: bool,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub real_path: Option<PathBuf>,
}

pub fn resolve_jailed_path(canonical_root: &Path, raw_path: Option<&str>) -> Result<JailedPath, PathJailError> {
    let parsed = parse_and_validate_relative_path(raw_path)?;
    let resolved = if parsed.segments.is_empty() {
        canonical_root.to_path_buf()
    } else {
        let mut path = canonical_root.to_path_buf();
        for segment in &parsed.segments {
            path.push(segment);
        }
        path
    };
    if !is_path_inside_root(canonical_root, &resolved) {
        return Err(PathJailError::Denied);
    }
    match std::fs::symlink_metadata(&resolved) {
        Ok(meta) => {
            let real = std::fs::canonicalize(&resolved).map_err(|_| PathJailError::Denied)?;
            if !is_path_inside_root(canonical_root, &real) {
                return Err(PathJailError::Denied);
            }
            if meta.file_type().is_symlink() {
                let _ = std::fs::metadata(&real).map_err(|_| PathJailError::Denied)?;
            }
            Ok(JailedPath {
                exists: true,
                rel_path: parsed.rel_path,
                full_path: resolved,
                real_path: Some(real),
            })
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let mut ancestor = resolved
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| canonical_root.to_path_buf());
            let mut verified = false;
            while is_path_inside_root(canonical_root, &ancestor) {
                match std::fs::canonicalize(&ancestor) {
                    Ok(real_ancestor) => {
                        if !is_path_inside_root(canonical_root, &real_ancestor) {
                            return Err(PathJailError::Denied);
                        }
                        verified = true;
                        break;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {
                        let next = ancestor
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| ancestor.clone());
                        if next == ancestor {
                            break;
                        }
                        ancestor = next;
                    }
                    Err(_) => return Err(PathJailError::Denied),
                }
            }
            if !verified {
                return Err(PathJailError::Denied);
            }
            if resolved.components().any(|component| matches!(component, Component::ParentDir)) {
                return Err(PathJailError::Denied);
            }
            Ok(JailedPath {
                exists: false,
                rel_path: parsed.rel_path,
                full_path: resolved,
                real_path: None,
            })
        }
        Err(err) => Err(PathJailError::Io(err.to_string())),
    }
}

#[derive(Clone, Copy)]
enum OpenMode {
    Read,
    #[cfg(windows)]
    WriteAttributes,
    Write,
    ReadWrite,
    Create,
    CreateReadWrite,
}

/// One session grant. File descriptors never escape a request.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Debug)]
pub struct RestrictedShare {
    root: Option<std::os::fd::OwnedFd>,
    read_only: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl RestrictedShare {
    pub fn new(root: &Path, read_only: bool) -> Result<Self, PathJailError> {
        if !root.is_absolute() || root.parent().is_none() || root.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(PathJailError::Denied);
        }
        let fd = platform::open_root(root)?;
        Ok(Self { root: Some(fd), read_only })
    }

    pub fn revoke(&mut self) {
        self.root = None;
    }

    fn open(&self, path: &str, create: bool) -> Result<std::fs::File, PathJailError> {
        self.open_file(path, if create { OpenMode::Create } else { OpenMode::Read })
    }

    fn create_dir(&self, path: &str) -> Result<std::fs::File, PathJailError> {
        use rustix::fs::{mkdirat, Mode, OFlags};
        if self.read_only {
            return Err(PathJailError::Denied);
        }
        let relative = parse_and_validate_relative_path(Some(path))?;
        let (parent, name) = self.parent_and_name(&relative.rel_path)?;
        mkdirat(&parent, name, Mode::RWXU).map_err(|err| match err {
            rustix::io::Errno::EXIST => PathJailError::Collision,
            _ => PathJailError::Denied,
        })?;
        platform::open_child(&parent, name, OFlags::DIRECTORY | OFlags::RDONLY, Mode::empty())
            .map(std::fs::File::from)
    }

    fn open_file(&self, path: &str, access: OpenMode) -> Result<std::fs::File, PathJailError> {
        use rustix::fs::{Mode, OFlags};
        use std::os::unix::fs::MetadataExt;
        let root = self.root.as_ref().ok_or(PathJailError::Denied)?;
        let relative = parse_and_validate_relative_path(Some(path))?;
        let (flags, mode) = match access {
            OpenMode::Read => (OFlags::RDONLY, Mode::empty()),
            _ if self.read_only => return Err(PathJailError::Denied),
            OpenMode::Write => (OFlags::WRONLY, Mode::empty()),
            OpenMode::ReadWrite => (OFlags::RDWR, Mode::empty()),
            OpenMode::CreateReadWrite => (OFlags::CREATE | OFlags::EXCL | OFlags::RDWR, Mode::RUSR | Mode::WUSR),
            OpenMode::Create => (OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY, Mode::RUSR | Mode::WUSR),
        };
        let fd = if matches!(access, OpenMode::Create | OpenMode::CreateReadWrite) {
            let (parent, name) = self.parent_and_name(&relative.rel_path)?;
            platform::open_child(&parent, name, flags, mode)?
        } else {
            platform::open_child(root, &relative.rel_path, flags, mode)?
        };
        let file = std::fs::File::from(fd);
        let meta = file.metadata().map_err(|_| PathJailError::Denied)?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(PathJailError::Denied);
        }
        Ok(file)
    }

    pub(super) fn open_dir(&self, path: &str) -> Result<std::fs::File, PathJailError> {
        use rustix::fs::{Mode, OFlags};
        let root = self.root.as_ref().ok_or(PathJailError::Denied)?;
        let trimmed = path.trim_matches(['/', '\\']);
        let rel = if trimmed.is_empty() {
            ".".to_owned()
        } else {
            parse_and_validate_relative_path(Some(trimmed))?.rel_path
        };
        let fd = platform::open_child(root, &rel, OFlags::DIRECTORY | OFlags::RDONLY, Mode::empty())?;
        Ok(std::fs::File::from(fd))
    }

    pub(super) fn stat_entry(&self, path: &str) -> Result<std::fs::Metadata, PathJailError> {
        use rustix::fs::{Mode, OFlags};
        use std::os::unix::fs::MetadataExt;
        let root = self.root.as_ref().ok_or(PathJailError::Denied)?;
        let relative = parse_and_validate_relative_path(Some(path))?;
        let fd = platform::open_child(root, &relative.rel_path, OFlags::RDONLY, Mode::empty())?;
        let file = std::fs::File::from(fd);
        let meta = file.metadata().map_err(|_| PathJailError::Denied)?;
        if meta.is_dir() || (meta.is_file() && meta.nlink() == 1) {
            Ok(meta)
        } else {
            Err(PathJailError::Denied)
        }
    }

    // Pin validated parent directories for mutations. Relative path strings
    // passed to renameat/unlinkat must consist of one leaf name only.
    fn parent_and_name<'a>(&self, rel: &'a str) -> Result<(std::fs::File, &'a str), PathJailError> {
        let (parent, name) = rel.rsplit_once('/').unwrap_or(("", rel));
        if name.is_empty() {
            return Err(PathJailError::Denied);
        }
        Ok((self.open_dir(parent)?, name))
    }

    pub(super) fn rename_entry(
        &self,
        old_path: &str,
        new_path: &str,
        replace_if_exists: bool,
    ) -> Result<String, PathJailError> {
        use rustix::fs::{renameat_with, RenameFlags};
        if self.read_only {
            return Err(PathJailError::Denied);
        }
        let old_rel = parse_and_validate_relative_path(Some(old_path))?;
        let new_rel = parse_and_validate_relative_path(Some(new_path))?;
        let flags = if replace_if_exists {
            RenameFlags::empty()
        } else {
            RenameFlags::NOREPLACE
        };
        let (source, old_name) = self.parent_and_name(&old_rel.rel_path)?;
        let (destination, new_name) = self.parent_and_name(&new_rel.rel_path)?;
        renameat_with(&source, old_name, &destination, new_name, flags)
            .map_err(|_| PathJailError::Denied)?;
        Ok(new_rel.rel_path)
    }

    pub(super) fn unlink_entry(&self, path: &str) -> Result<(), PathJailError> {
        use rustix::fs::{unlinkat, AtFlags};
        if self.read_only {
            return Err(PathJailError::Denied);
        }
        let rel = parse_and_validate_relative_path(Some(path))?;
        let (parent, name) = self.parent_and_name(&rel.rel_path)?;
        match unlinkat(&parent, name, AtFlags::empty()) {
            Ok(()) => Ok(()),
            Err(rustix::io::Errno::ISDIR | rustix::io::Errno::PERM) => {
                unlinkat(&parent, name, AtFlags::REMOVEDIR).map_err(|_| PathJailError::Denied)
            }
            Err(_) => Err(PathJailError::Denied),
        }
    }

    pub(super) fn statvfs(&self) -> Result<rustix::fs::StatVfs, PathJailError> {
        let root = self.root.as_ref().ok_or(PathJailError::Denied)?;
        rustix::fs::fstatvfs(root).map_err(|_| PathJailError::Denied)
    }

    pub fn read(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize, PathJailError> {
        use std::os::unix::fs::FileExt;
        self.open(path, false)?.read_at(buf, offset).map_err(|err| PathJailError::Io(err.to_string()))
    }

    pub fn create(&self, path: &str, bytes: &[u8]) -> Result<(), PathJailError> {
        use std::io::Write;
        self.open(path, true)?.write_all(bytes).map_err(|err| PathJailError::Io(err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_nul_and_ads_and_allows_internal_paths() {
        assert_eq!(
            parse_and_validate_relative_path(Some("a/../../etc/passwd")).unwrap_err().nt_status(),
            STATUS_ACCESS_DENIED
        );
        assert!(parse_and_validate_relative_path(Some("a/\0b")).is_err());
        assert!(parse_and_validate_relative_path(Some("file.txt:secret")).is_err());
        let parsed = parse_and_validate_relative_path(Some(r"docs\.\notes.txt")).unwrap();
        assert_eq!(parsed.rel_path, "docs/notes.txt");

        let root = std::env::temp_dir().join(format!("nct-rdpdr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/notes.txt"), b"hello").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("docs/notes.txt"), root.join("docs/alias.txt")).unwrap();
            std::os::unix::fs::symlink("/etc/passwd", root.join("escape")).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let inside = resolve_jailed_path(&root, Some("docs/notes.txt")).unwrap();
        assert!(inside.exists);
        assert!(is_path_inside_root(&root, inside.real_path.as_ref().unwrap()));
        let created_parent = resolve_jailed_path(&root, Some("docs/new/file.txt")).unwrap();
        assert!(!created_parent.exists);
        #[cfg(unix)]
        {
            assert!(resolve_jailed_path(&root, Some("docs/alias.txt")).unwrap().exists);
            assert_eq!(resolve_jailed_path(&root, Some("escape")).unwrap_err().nt_status(), STATUS_ACCESS_DENIED);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn session_grants_pin_the_directory_and_revoke_independently() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("selected");
        std::fs::create_dir(&root).unwrap();
        let mut rw = RestrictedShare::new(&root, false).unwrap();
        let ro = RestrictedShare::new(&root, true).unwrap();
        rw.create("seed", b"abcdef").unwrap();
        assert!(rw.create("seed", b"replace").is_err());
        assert!(ro.create("new", b"x").is_err());
        assert!(!root.join("new").exists());
        std::os::unix::fs::symlink(tmp.path(), root.join("link")).unwrap();
        assert!(rw.create("link/out", b"x").is_err());
        assert!(!tmp.path().join("out").exists());
        std::fs::rename(&root, tmp.path().join("original")).unwrap();
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("seed"), b"replacement").unwrap();
        let mut buf = [0; 3];
        assert_eq!(rw.read("seed", 2, &mut buf).unwrap(), 3);
        assert_eq!(&buf, b"cde");
        rw.revoke();
        assert!(rw.read("seed", 0, &mut buf).is_err());
        assert!(rw.create("later", b"x").is_err());
        assert_eq!(ro.read("seed", 0, &mut buf).unwrap(), 3);
        assert_eq!(&buf, b"abc");
    }
}
