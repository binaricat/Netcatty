//! A per-user, per-profile primary window. Only the owner accepts requests. No TCP listener.
//! Writers serialize with startup so a stale batch cannot replay after a crash.
use super::requests::Request;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

pub(super) struct Inbox {
    _lease: File,
    directory: PathBuf,
}
const QUEUE: &str = "terminal-requests.json";
const MAX_BYTES: u64 = 1024 * 1024;
fn file(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}
fn guard(dir: &Path) -> io::Result<File> {
    let guard = file(&dir.join("requests.lock"))?;
    guard.lock()?;
    Ok(guard)
}
fn read(dir: &Path) -> io::Result<Vec<Vec<Request>>> {
    let path = dir.join(QUEUE);
    let data = match fs::symlink_metadata(&path) {
        Ok(info) if info.is_file() && !info.is_symlink() && info.len() <= MAX_BYTES => {
            fs::read(path)?
        }
        Ok(_) => return Err(io::Error::other("Invalid Explorer request queue")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    serde_json::from_slice(&data).map_err(io::Error::other)
}

impl Inbox {
    /// None means an existing process accepted the batch (empty requests only raise the window).
    pub(super) fn start(dir: &Path, requests: Vec<Request>) -> io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let _guard = guard(dir)?;
        let lease = file(&dir.join("primary.lock"))?;
        match lease.try_lock() {
            Ok(()) => {
                if let Err(e) = fs::remove_file(dir.join(QUEUE)) {
                    if e.kind() != io::ErrorKind::NotFound {
                        return Err(e);
                    }
                }
                Ok(Some(Self {
                    _lease: lease,
                    directory: dir.into(),
                }))
            }
            Err(fs::TryLockError::WouldBlock) => {
                let mut queue = read(dir)?;
                queue.push(requests);
                let bytes = serde_json::to_vec(&queue).map_err(io::Error::other)?;
                if bytes.len() as u64 > MAX_BYTES {
                    return Err(io::Error::other("Too many pending Explorer requests"));
                }
                crate::runtime::settings_runtime::write_atomic(&dir.join(QUEUE), &bytes)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                Ok(None)
            }
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    #[cfg(windows)]
    pub(super) fn listen(self, send: impl FnMut(Vec<Request>) -> bool) -> io::Result<()> {
        // Register first, then drain the queue. A writer between startup and
        // registration leaves a file that the first drain will pick up.
        let changes = changes::Watch::new(&self.directory)?;
        self.deliver(send, || changes.wait_and_rearm())
    }

    #[cfg(any(windows, test))]
    fn deliver(
        &self,
        mut send: impl FnMut(Vec<Request>) -> bool,
        mut wait_and_rearm: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        loop {
            match self.take() {
                Ok(batches) => {
                    for batch in batches {
                        if !send(batch) {
                            return Ok(());
                        }
                    }
                }
                Err(e) => eprintln!("Read Explorer requests: {e}"),
            }
            // Rearm before reading. Events may coalesce and deleting the queue
            // produces a notification too, so an empty drain is normal.
            wait_and_rearm()?;
        }
    }

    pub(super) fn take(&self) -> io::Result<Vec<Vec<Request>>> {
        let path = self.directory.join(QUEUE);
        if !path.try_exists()? {
            return Ok(vec![]);
        }
        let _guard = guard(&self.directory)?;
        let items = read(&self.directory);
        fs::remove_file(path)?;
        items
    }
}

#[cfg(windows)]
mod changes {
    use std::{io, os::windows::ffi::OsStrExt, path::Path};
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
            FILE_NOTIFY_CHANGE_FILE_NAME,
        },
        System::Threading::{WaitForSingleObject, INFINITE},
    };

    pub(super) struct Watch(HANDLE);

    impl Watch {
        pub(super) fn new(path: &Path) -> io::Result<Self> {
            let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: path is NUL-terminated and lives through this call. Only this
            // thread owns the notification handle, closed in Drop.
            let handle = unsafe {
                FindFirstChangeNotificationW(path.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME)
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }

        pub(super) fn wait_and_rearm(&self) -> io::Result<()> {
            // SAFETY: both calls use the live change notification returned above.
            unsafe {
                if WaitForSingleObject(self.0, INFINITE) != WAIT_OBJECT_0
                    || FindNextChangeNotification(self.0) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: this is the unique owner of a valid notification handle.
            unsafe {
                FindCloseChangeNotification(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_inbox_drains_before_wait_and_handles_coalesced_events() {
        let root = tempfile::tempdir().unwrap();
        let owner = Inbox::start(root.path(), vec![]).unwrap().unwrap();
        let push = |shell: &str| {
            assert!(Inbox::start(
                root.path(),
                vec![Request {
                    shell: Some(shell.into()),
                    path: None,
                }]
            )
            .unwrap()
            .is_none());
        };
        push("early");
        let mut delivered = vec![];
        let mut waits = 0;
        owner
            .deliver(
                |batch| {
                    delivered.push(batch[0].shell.clone().unwrap());
                    delivered.len() < 3
                },
                || {
                    waits += 1;
                    match waits {
                        1 => assert!(!root.path().join(QUEUE).exists()),
                        2 => {
                            push("one");
                            push("two");
                        }
                        _ => panic!("unexpected idle poll"),
                    }
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(delivered, ["early", "one", "two"]);
        assert_eq!(waits, 2);
    }

    #[test]
    fn explorer_inbox_forwards_in_order_once_and_discards_stale_batches() {
        let root = tempfile::tempdir().unwrap();
        let start = |batch| Inbox::start(root.path(), batch).unwrap();
        let first = start(vec![]).unwrap();
        let batch = vec![Request {
            path: Some(root.path().into()),
            shell: None,
        }];
        assert!(start(batch.clone()).is_none());
        assert!(start(vec![]).is_none());
        assert_eq!(first.take().unwrap(), vec![batch.clone(), vec![]]);
        assert!(first.take().unwrap().is_empty());
        assert!(start(batch).is_none());
        drop(first);
        let next = start(vec![]).unwrap();
        assert!(next.take().unwrap().is_empty());
    }
}
