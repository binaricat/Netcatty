//! Identity of the local file whose replacement was authorised. A directory
//! entry has no file ID and only millisecond timestamps.
use super::TransportError;
use std::{io, path::Path, time::SystemTime};

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub(super) struct LocalIdentity {
    volume: u64,
    file: u64,
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    created: u64,
    #[cfg(windows)]
    links: u32,
}

impl LocalIdentity {
    pub(super) async fn read(path: &str) -> Result<Self, TransportError> {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || Self::capture(Path::new(&path)))
            .await
            .map_err(|error| TransportError::Io(error.to_string()))?
            .map_err(TransportError::from)
    }

    pub(super) fn capture(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        use std::os::windows::fs::OpenOptionsExt;
        #[cfg(windows)]
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        };
        #[cfg(windows)]
        let handle = std::fs::File::options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        #[cfg(windows)]
        let meta = handle.metadata()?;
        #[cfg(not(windows))]
        let meta = std::fs::symlink_metadata(path)?;
        Self::from_meta(
            meta,
            #[cfg(windows)]
            &handle,
        )
    }

    pub(super) fn stage_key(
        handle: &std::fs::File,
        path: &Path,
    ) -> io::Result<(u64, u64, Option<u128>)> {
        let meta = handle.metadata()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(io::Error::other("Unexpected links to partial download."));
            }
        }
        // APFS can move birthtime backwards when we restore an older source
        // mtime before publication. Use the inode generation on macOS.
        #[cfg(target_os = "macos")]
        let generation = {
            use std::os::macos::fs::MetadataExt;
            Some(u128::from(meta.st_gen()))
        };
        #[cfg(not(target_os = "macos"))]
        let generation = meta.created().ok().and_then(|time| {
            time.duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_nanos())
        });
        let opened = Self::from_meta(
            meta,
            #[cfg(windows)]
            handle,
        )?;
        #[cfg(windows)]
        if opened.links != 1 {
            return Err(io::Error::other("Unexpected links to partial download."));
        }
        if opened != Self::capture(path)? {
            return Err(io::Error::other("The partial download changed."));
        }
        Ok((opened.volume, opened.file, generation))
    }

    fn from_meta(
        meta: std::fs::Metadata,
        #[cfg(windows)] handle: &std::fs::File,
    ) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
        #[cfg(windows)]
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
        };

        if !meta.is_file() {
            return Err(io::Error::other("The local destination changed type."));
        }
        #[cfg(unix)]
        let key = (meta.dev(), meta.ino());
        #[cfg(windows)]
        let key = {
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::Error::other("The local destination changed type."));
            }
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: handle remains open and info points to writable storage.
            if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
                return Err(io::Error::last_os_error());
            }
            (
                u64::from(info.dwVolumeSerialNumber),
                u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
                info.nNumberOfLinks,
            )
        };
        #[cfg(not(any(unix, windows)))]
        let key = (0, 0);
        Ok(Self {
            volume: key.0,
            file: key.1,
            len: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
            #[cfg(windows)]
            created: meta.creation_time(),
            #[cfg(windows)]
            links: key.2,
        })
    }

    pub(super) fn moved_identity(&self) -> (u64, u64, u64, SystemTime) {
        (self.volume, self.file, self.len, self.modified)
    }

    pub(super) async fn verify(&self, path: &str, moved: bool) -> Result<(), TransportError> {
        let current = Self::read(path).await?;
        // A rename changes ctime. Compare the stable ID and size afterwards,
        // as in transferBridge.promoteLocalTransfer.
        let valid = if moved {
            self.moved_identity() == current.moved_identity()
        } else {
            self == &current
        };
        if valid {
            Ok(())
        } else {
            Err(TransportError::Io(
                "The local destination changed during replacement.".into(),
            ))
        }
    }
}
