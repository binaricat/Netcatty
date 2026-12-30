//! Windows folder grants are restricted to local disk paths. Open each directory
//! without following reparse points and keep it pinned until the operation ends.
use super::{parse_and_validate_relative_path, PathJailError as Error};
use std::fs::{File, Metadata, OpenOptions, ReadDir};
use std::os::windows::{
    ffi::OsStrExt,
    fs::{FileExt, MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
};

#[derive(Debug)]
pub struct RestrictedShare {
    root: Option<Pinned>,
    pub(super) read_only: bool,
}

#[derive(Debug)]
struct Pinned {
    path: PathBuf,
    handles: Vec<File>,
}

fn translate(err: std::io::Error) -> Error {
    if err.kind() == std::io::ErrorKind::NotFound {
        Error::NotFound
    } else if err.kind() == std::io::ErrorKind::AlreadyExists {
        Error::Collision
    } else {
        Error::Denied
    }
}

fn validate(file: &File) -> Result<Metadata, Error> {
    let meta = file.metadata().map_err(translate)?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Error::Denied);
    }
    if !meta.is_dir() {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns the handle; the call initializes the output synchronously.
        if !meta.is_file()
            || unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1
        {
            return Err(Error::Denied);
        }
    }
    Ok(meta)
}

// Keep the grant and every traversal pinned. Only handles returned to the
// guest may share deletion: xrdp can keep mkdir's handle open across rmdir.
fn open_directory(path: &Path, share: u32) -> Result<File, Error> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(share)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(translate)?;
    if !validate(&file)?.is_dir() {
        return Err(Error::Denied);
    }
    Ok(file)
}

fn segments(raw: &str) -> Result<Vec<String>, Error> {
    let parsed = parse_and_validate_relative_path(Some(raw))?;
    for segment in &parsed.segments {
        if segment.ends_with([' ', '.'])
            || segment.contains(['*', '?', '"', '<', '>', '|'])
            || segment.chars().any(char::is_control)
        {
            return Err(Error::Denied);
        }
    }
    Ok(parsed.segments)
}

pub(super) struct Volume {
    pub f_frsize: u64,
    pub f_blocks: u64,
    pub f_bavail: u64,
    pub f_bfree: u64,
}

impl RestrictedShare {
    pub(super) fn directory_identity(&self) -> Result<[u64; 2], Error> {
        let handle=self.root.as_ref().and_then(|p|p.handles.last()).ok_or(Error::Denied)?;
        let mut info=BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the pinned directory owns this handle throughout the call.
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
            return Err(Error::Denied);
        }
        let index=(u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        if index==0 { return Err(Error::Denied); }
        Ok([u64::from(info.dwVolumeSerialNumber),index])
    }

    pub fn new(path: &Path, read_only: bool) -> Result<Self, Error> {
        if !path.is_absolute()
            || path.parent().is_none()
            || path.components().any(|c| c == Component::ParentDir)
        {
            return Err(Error::Denied);
        }
        // Verbatim disk paths disable DOS device and trailing-dot rewriting.
        let drive = match path.components().next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => char::from(d),
                _ => return Err(Error::Denied),
            },
            _ => return Err(Error::Denied),
        };
        let mut pinned = Pinned {
            path: PathBuf::from(format!(r"\\?\{drive}:\")),
            handles: Vec::new(),
        };
        let root = wide(&pinned.path);
        // SAFETY: root is NUL terminated. Allow removable, fixed and RAM disks
        // only. A normal drive letter may also refer to a mapped network drive.
        let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) };
        if !matches!(kind, 2 | 3 | 6) {
            return Err(Error::Denied);
        }
        for component in path.components() {
            if let Component::Normal(name) = component {
                pinned.path.push(name);
                pinned.handles.push(open_directory(&pinned.path, FILE_SHARE_READ)?);
            }
        }
        if pinned.handles.is_empty() {
            return Err(Error::Denied);
        }
        Ok(Self {
            root: Some(pinned),
            read_only,
        })
    }

    pub fn revoke(&mut self) {
        self.root = None;
    }

    fn pin(&self, parts: &[String]) -> Result<Pinned, Error> {
        let mut current = Pinned {
            path: self.root.as_ref().ok_or(Error::Denied)?.path.clone(),
            handles: Vec::new(),
        };
        for part in parts {
            current.path.push(part);
            current.handles.push(open_directory(&current.path, FILE_SHARE_READ)?);
        }
        Ok(current)
    }

    fn leaf(&self, raw: &str) -> Result<Pinned, Error> {
        let parts = segments(raw)?;
        let (name, parents) = parts.split_last().ok_or(Error::Denied)?;
        let mut parent = self.pin(parents)?;
        parent.path.push(name);
        Ok(parent)
    }

    pub(super) fn open(&self, raw: &str, create: bool) -> Result<File, Error> {
        use super::OpenMode;
        self.open_file(raw, if create { OpenMode::Create } else { OpenMode::Read })
    }

    pub(super) fn create_dir(&self, raw: &str) -> Result<File, Error> {
        if self.read_only {
            return Err(Error::Denied);
        }
        let leaf = self.leaf(raw)?;
        std::fs::create_dir(&leaf.path).map_err(translate)?;
        open_directory(&leaf.path, FILE_SHARE_READ | FILE_SHARE_DELETE)
    }

    pub(super) fn open_file(&self, raw: &str, access: super::OpenMode) -> Result<File, Error> {
        use super::OpenMode;
        let write = !matches!(access, OpenMode::Read);
        if write && self.read_only {
            return Err(Error::Denied);
        }
        let leaf = self.leaf(raw)?;
        let mut options = OpenOptions::new();
        if matches!(access, OpenMode::WriteAttributes) {
            options.access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES);
        }
        let file = options
            .read(matches!(access, OpenMode::Read | OpenMode::ReadWrite | OpenMode::CreateReadWrite))
            .write(write)
            .create_new(matches!(access, OpenMode::Create | OpenMode::CreateReadWrite))
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&leaf.path)
            .map_err(translate)?;
        if !validate(&file)?.is_file() {
            return Err(Error::Denied);
        }
        Ok(file)
    }
    pub(super) fn open_dir(&self, raw: &str) -> Result<File, Error> {
        let pinned = self.pin(&segments(raw)?)?;
        open_directory(&pinned.path, FILE_SHARE_READ | FILE_SHARE_DELETE)
    }
    pub(super) fn entries(&self, raw: &str) -> Result<ReadDir, Error> {
        let pinned = self.pin(&segments(raw)?)?;
        std::fs::read_dir(&pinned.path).map_err(translate)
    }
    pub(super) fn stat_entry(&self, raw: &str) -> Result<Metadata, Error> {
        let leaf = self.leaf(raw)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&leaf.path)
            .map_err(translate)?;
        validate(&file)
    }
    pub(super) fn rename_entry(
        &self,
        old: &str,
        new: &str,
        replace: bool,
    ) -> Result<String, Error> {
        if self.read_only {
            return Err(Error::Denied);
        }
        let source = self.leaf(old)?;
        let dest = self.leaf(new)?;
        if source.path.parent() == dest.path.parent() {
            use windows_sys::Wdk::Storage::FileSystem::{
                FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
            };
            use windows_sys::Win32::Foundation::GENERIC_READ;
            use windows_sys::Win32::Storage::FileSystem::DELETE;
            use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

            // A full destination path reopens the pinned parent for writing on
            // Windows. Rename within that parent using just the validated leaf.
            let name: Vec<u16> = dest.path.file_name().ok_or(Error::Denied)?
                .encode_wide().collect();
            let file = OpenOptions::new()
                .access_mode(GENERIC_READ | DELETE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&source.path)
                .map_err(translate)?;
            validate(&file)?;

            let bytes = std::mem::size_of_val(name.as_slice());
            let size = std::mem::size_of::<FILE_RENAME_INFORMATION>() + bytes;
            let size = u32::try_from(size).map_err(|_| Error::Denied)?;
            let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
            let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
            let mut status = IO_STATUS_BLOCK::default();
            // SAFETY: the pointer-aligned buffer holds the header and all UTF-16
            // bytes. RootDirectory stays null. The handle is synchronous and
            // both buffers live until the operation completes.
            let result = unsafe {
                (*info).Anonymous.ReplaceIfExists = replace;
                (*info).FileNameLength = bytes as u32;
                std::ptr::copy_nonoverlapping(
                    name.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast(), name.len(),
                );
                NtSetInformationFile(
                    file.as_raw_handle(),
                    &mut status,
                    info.cast(),
                    size,
                    FileRenameInformation,
                )
            };
            if result != 0 {
                return Err(Error::Denied);
            }
            return Ok(segments(new)?.join("/"));
        }
        self.stat_entry(old)?;
        if replace {
            std::fs::rename(&source.path, &dest.path).map_err(translate)?;
        } else {
            use windows_sys::Win32::Storage::FileSystem::MoveFileW;
            let from = wide(&source.path);
            let to = wide(&dest.path);
            // SAFETY: both vectors are NUL-terminated and live across this call.
            if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
                return Err(Error::Denied);
            }
        }
        Ok(segments(new)?.join("/"))
    }
    pub(super) fn unlink_entry(&self, path: &str) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::Denied);
        }
        let leaf = self.leaf(path)?;
        if self.stat_entry(path)?.is_dir() {
            std::fs::remove_dir(&leaf.path).map_err(translate)
        } else {
            std::fs::remove_file(&leaf.path).map_err(translate)
        }
    }
    pub(super) fn statvfs(&self) -> Result<Volume, Error> {
        let name = wide(&self.root.as_ref().ok_or(Error::Denied)?.path);
        let (mut avail, mut total, mut free) = (0, 0, 0);
        // SAFETY: the root path is NUL-terminated and all output pointers are writable.
        if unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
            return Err(Error::Denied);
        }
        Ok(Volume {
            f_frsize: 4096,
            f_bavail: avail / 4096,
            f_blocks: total / 4096,
            f_bfree: free / 4096,
        })
    }
    pub fn read(&self, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        self.open(path, false)?
            .seek_read(buf, offset)
            .map_err(translate)
    }
    pub fn create(&self, path: &str, bytes: &[u8]) -> Result<(), Error> {
        use std::io::Write;
        self.open(path, true)?.write_all(bytes).map_err(translate)
    }
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[test]
fn local_rename_keeps_the_parent_pinned_and_respects_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source"), b"new").unwrap();
    let target = "\u{6587}\u{4ef6}.txt";
    std::fs::write(root.join(target), b"old").unwrap();
    let ro = RestrictedShare::new(&root, true).unwrap();
    assert!(ro.rename_entry("source", target, true).is_err());
    let rw = RestrictedShare::new(&root, false).unwrap();
    assert!(rw.rename_entry("source", "../outside", true).is_err());
    assert!(rw.rename_entry("source", target, false).is_err());
    assert_eq!(std::fs::read(root.join(target)).unwrap(), b"old");
    assert_eq!(rw.rename_entry("source", target, true).unwrap(), target);
    assert_eq!(std::fs::read(root.join(target)).unwrap(), b"new");
    assert!(!root.join("source").try_exists().unwrap());
    drop(ro);
    assert!(std::fs::rename(&root, tmp.path().join("moved")).is_err());
    drop(rw);
    std::fs::rename(&root, tmp.path().join("moved")).unwrap();
}
