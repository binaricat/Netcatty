//! OS-backed secure directory handle (`O_RDONLY | O_DIRECTORY | O_NOFOLLOW`) and file identity types.

use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::types::TransportError;
#[cfg(unix)]
use crate::plugin_host::package::invalid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectoryEntryKind {
    File,
    Directory,
    Other,
}

impl DirectoryEntryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub name: String,
    pub kind: DirectoryEntryKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    pub is_file: bool,
    pub is_dir: bool,
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub modified_ms: u64,
}

impl FileIdentity {
    pub fn from_metadata(meta: &fs::Metadata) -> Self {
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        #[cfg(unix)]
        let (dev, ino) = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        #[cfg(not(unix))]
        let (dev, ino) = (0, 0);
        Self {
            is_file: meta.is_file(),
            is_dir: meta.is_dir(),
            dev,
            ino,
            len: meta.len(),
            modified_ms,
        }
    }
}

/// Handle to an opened directory opened without following symlinks (`O_DIRECTORY | O_NOFOLLOW`).
pub trait SecureDirectoryHandle: Send {
    fn stat(&self) -> Result<FileIdentity, TransportError>;
    fn read_entries(&self, max_entries: usize) -> Result<Vec<DirectoryEntry>, TransportError>;
}

/// Host adapter that opens secure directory handles; `filesystem.directory-enumeration`
/// is only available when a broker is configured with an adapter.
pub trait SecureDirectoryAdapter: Send + Sync {
    fn open_directory(
        &self,
        canonical_path: &Path,
    ) -> Result<Box<dyn SecureDirectoryHandle>, TransportError>;
}

/// OS-backed directory handle using `O_RDONLY | O_DIRECTORY | O_NOFOLLOW` on Unix.
pub struct OsSecureDirectoryAdapter;

impl SecureDirectoryAdapter for OsSecureDirectoryAdapter {
    fn open_directory(
        &self,
        canonical_path: &Path,
    ) -> Result<Box<dyn SecureDirectoryHandle>, TransportError> {
        #[cfg(unix)]
        {
            Ok(Box::new(UnixDirectoryHandle::open(canonical_path)?))
        }
        #[cfg(not(unix))]
        {
            Ok(Box::new(FallbackDirectoryHandle::open(canonical_path)?))
        }
    }
}

#[cfg(unix)]
struct UnixDirectoryHandle {
    fd: libc::c_int,
}

#[cfg(unix)]
impl UnixDirectoryHandle {
    fn open(path: &Path) -> Result<Self, TransportError> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| invalid("Plugin filesystem path contains NUL"))?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = unsafe { libc::open(c_path.as_ptr(), flags) };
        if fd < 0 {
            return Err(TransportError::Io(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        Ok(Self { fd })
    }
}

#[cfg(unix)]
impl Drop for UnixDirectoryHandle {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

#[cfg(unix)]
impl SecureDirectoryHandle for UnixDirectoryHandle {
    fn stat(&self) -> Result<FileIdentity, TransportError> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(self.fd, &mut st) } != 0 {
            return Err(TransportError::Io(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        let file_type = st.st_mode & libc::S_IFMT;
        let modified_ms = u64::try_from(st.st_mtime).unwrap_or(0).saturating_mul(1000);
        Ok(FileIdentity {
            is_file: file_type == libc::S_IFREG,
            is_dir: file_type == libc::S_IFDIR,
            dev: st.st_dev as u64,
            ino: st.st_ino as u64,
            len: u64::try_from(st.st_size).unwrap_or(0),
            modified_ms,
        })
    }

    fn read_entries(&self, max_entries: usize) -> Result<Vec<DirectoryEntry>, TransportError> {
        use std::ffi::CStr;
        let dup_fd = unsafe { libc::fcntl(self.fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(TransportError::Io(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        let dir = unsafe { libc::fdopendir(dup_fd) };
        if dir.is_null() {
            unsafe { libc::close(dup_fd) };
            return Err(TransportError::Io(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        struct DirGuard(*mut libc::DIR);
        impl Drop for DirGuard {
            fn drop(&mut self) {
                unsafe {
                    libc::closedir(self.0);
                }
            }
        }
        let guard = DirGuard(dir);
        unsafe { libc::rewinddir(guard.0) };
        let mut entries = Vec::new();
        loop {
            #[cfg(target_os = "macos")]
            unsafe {
                *libc::__error() = 0;
            }
            #[cfg(target_os = "linux")]
            unsafe {
                *libc::__errno_location() = 0;
            }
            let ptr = unsafe { libc::readdir(guard.0) };
            if ptr.is_null() {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error().unwrap_or(0) != 0 {
                    return Err(TransportError::Io(err.to_string()));
                }
                break;
            }
            let c_name = unsafe { CStr::from_ptr((*ptr).d_name.as_ptr()) };
            let name_bytes = c_name.to_bytes();
            if name_bytes == b"." || name_bytes == b".." {
                continue;
            }
            let d_type = unsafe { (*ptr).d_type };
            let kind = match d_type {
                libc::DT_REG => DirectoryEntryKind::File,
                libc::DT_DIR => DirectoryEntryKind::Directory,
                libc::DT_UNKNOWN => {
                    let mut child_st: libc::stat = unsafe { std::mem::zeroed() };
                    let rc = unsafe {
                        libc::fstatat(
                            self.fd,
                            c_name.as_ptr(),
                            &mut child_st,
                            libc::AT_SYMLINK_NOFOLLOW,
                        )
                    };
                    if rc == 0 {
                        match child_st.st_mode & libc::S_IFMT {
                            libc::S_IFREG => DirectoryEntryKind::File,
                            libc::S_IFDIR => DirectoryEntryKind::Directory,
                            _ => DirectoryEntryKind::Other,
                        }
                    } else {
                        DirectoryEntryKind::Other
                    }
                }
                _ => DirectoryEntryKind::Other,
            };
            entries.push(DirectoryEntry {
                name: String::from_utf8_lossy(name_bytes).into_owned(),
                kind,
            });
            if entries.len() > max_entries {
                return Err(TransportError::Protocol(
                    "Plugin filesystem directory has too many entries".into(),
                ));
            }
        }
        Ok(entries)
    }
}

#[cfg(not(unix))]
struct FallbackDirectoryHandle {
    path: std::path::PathBuf,
}

#[cfg(not(unix))]
impl FallbackDirectoryHandle {
    fn open(path: &Path) -> Result<Self, TransportError> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(crate::plugin_host::package::invalid(
                "Plugin filesystem directory target is not a directory",
            ));
        }
        Ok(Self {
            path: path.to_path_buf(),
        })
    }
}

#[cfg(not(unix))]
impl SecureDirectoryHandle for FallbackDirectoryHandle {
    fn stat(&self) -> Result<FileIdentity, TransportError> {
        let meta = fs::symlink_metadata(&self.path)?;
        Ok(FileIdentity::from_metadata(&meta))
    }

    fn read_entries(&self, max_entries: usize) -> Result<Vec<DirectoryEntry>, TransportError> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.path)? {
            let item = item?;
            let ft = item.file_type()?;
            let kind = if ft.is_symlink() {
                DirectoryEntryKind::Other
            } else if ft.is_file() {
                DirectoryEntryKind::File
            } else if ft.is_dir() {
                DirectoryEntryKind::Directory
            } else {
                DirectoryEntryKind::Other
            };
            entries.push(DirectoryEntry {
                name: item.file_name().to_string_lossy().into_owned(),
                kind,
            });
            if entries.len() > max_entries {
                return Err(TransportError::Protocol(
                    "Plugin filesystem directory has too many entries".into(),
                ));
            }
        }
        Ok(entries)
    }
}
