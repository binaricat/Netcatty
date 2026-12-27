//! A transfer is tied to one already approved operation on one handle. The SDK
//! exchanges at most one chunk at a time. No per-chunk filesystem path or dialog.
use super::*;
use crate::atomic_file::AtomicFile;
use sha2::{Digest, Sha256};
use std::io::Read;

pub const MAX_FILE_BYTES: u64 = 64 << 20;
pub const CHUNK: usize = 2 << 20;
const BUSY: &str = "File transfer already in progress";
const IO: &str = "Could not transfer selected file";
const SIZE: &str = "Selected file exceeds size limit";

const CHANGED: &str = "File changed on disk. Reload it or save a copy.";
// Serialize only the final check and replacement across handles in this process.
static COMMIT: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub(super) struct TransferState {
    active: Option<Transfer>,
    // Only a complete read or successful publication advances this revision.
    revision: Option<[u8; 32]>,
    sqlite: bool,
}

#[derive(PartialEq)]
struct Stamp {
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Stamp {
    fn new(meta: &fs::Metadata) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: meta.len(),
            modified: meta.modified().map_err(|_| IO)?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn at(path: &Path) -> Result<Option<Self>> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => Self::new(&meta).map(Some),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(INVALID),
        }
    }
}

fn check_content(path: &Path, expected: &[u8; 32]) -> Result<()> {
    let file = fs::File::open(path).map_err(|_| CHANGED)?;
    let mut reader = file.take(MAX_FILE_BYTES + 1);
    let mut digest = Sha256::new();
    let mut buf = [0; 32 * 1024];
    loop {
        let len = reader.read(&mut buf).map_err(|_| IO)?;
        if len == 0 {
            break;
        }
        digest.update(&buf[..len]);
    }
    if reader.limit() == 0 || digest.finalize().as_slice() != expected {
        return Err(CHANGED);
    }
    Ok(())
}

// A file grant covers only the selected file. Do not read, follow links to,
// or remove SQLite sidecars. A single-file transfer cannot merge WAL pages
// or undo dirty pages spilled by a rollback-mode writer. PERSIST journals
// can remain nonempty after commit; do not inspect their ungranted headers.
fn sqlite_standalone(path: &Path, writing: bool) -> Result<()> {
    let error = if writing {
        "SQLite database is in use. Close other connections or save a copy."
    } else {
        "SQLite journal is active. Close other connections or open a standalone backup."
    };
    for suffix in ["-wal", "-shm", "-journal"] {
        if !writing && suffix == "-shm" {
            continue;
        }
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match fs::symlink_metadata(name) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            // TRUNCATE mode leaves an empty rollback journal after commit.
            Ok(m) if (!writing || suffix == "-journal") && m.is_file() && m.len() == 0 => {}
            _ => return Err(error),
        }
    }
    Ok(())
}

enum Direction {
    Read(fs::File),
    Write(AtomicFile),
}

struct Transfer {
    sqlite: Option<bool>,
    stamp: Option<Stamp>,
    digest: Sha256,
    token: String,
    remaining: u64,
    direction: Direction,
}

impl FileAccess {
    pub fn begin_read(&self, max_bytes: u64) -> Result<(String, u64)> {
        if !self.valid() {
            return Err(INVALID);
        }
        let file = fs::File::open(&self.path).map_err(|_| INVALID)?;
        let meta = file.metadata().map_err(|_| INVALID)?;
        if !meta.is_file() {
            return Err(INVALID);
        }
        if meta.len() > max_bytes.min(MAX_FILE_BYTES) {
            return Err(SIZE);
        }
        let token = self.start(meta.len(), Direction::Read(file), Some(Stamp::new(&meta)?))?;
        Ok((token, meta.len()))
    }

    pub fn begin_write(&self, size: u64) -> Result<String> {
        if size > MAX_FILE_BYTES {
            return Err(SIZE);
        }
        if !self.valid() {
            return Err(INVALID);
        }
        let writer = AtomicFile::new(&self.path).map_err(|_| IO)?;
        self.start(size, Direction::Write(writer), Stamp::at(&self.path)?)
    }

    fn start(&self, remaining: u64, direction: Direction, stamp: Option<Stamp>) -> Result<String> {
        let state = self.transfer.upgrade().ok_or(INVALID)?;
        let mut guard = state.try_lock().ok_or(BUSY)?;
        if guard.active.is_some() {
            return Err(BUSY);
        }
        if !self.valid() {
            return Err(INVALID);
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        guard.active = Some(Transfer {
            sqlite: None,
            stamp,
            digest: Sha256::new(),
            remaining,
            token: token.clone(),
            direction,
        });
        Ok(token)
    }

    pub fn abort_transfer(&self, token: &str) {
        if let Some(state) = self.transfer.upgrade() {
            let mut guard = state.lock();
            if guard
                .active
                .as_ref()
                .is_some_and(|active| active.token == token)
            {
                guard.active = None;
            }
        }
    }

    /// A malformed chunk consumes the transfer but cannot overwrite the target.
    /// Dropping the owning runtime, closing the handle or cancellation also
    /// unlinks any staging file even if the SDK never sends its final chunk.
    pub fn chunk(&self, token: &str, bytes: Option<&[u8]>) -> Result<Option<Vec<u8>>> {
        let state = self.transfer.upgrade().ok_or(INVALID)?;
        let mut guard = state.try_lock().ok_or(BUSY)?;
        if !guard
            .active
            .as_ref()
            .is_some_and(|active| active.token == token)
        {
            return Err(INVALID);
        }
        let mut current = guard.active.take().ok_or(INVALID)?;
        if !self.valid() {
            return Err(INVALID);
        }
        let length = current.remaining.min(CHUNK as u64) as usize;
        let reply = match (&mut current.direction, bytes) {
            (Direction::Read(reader), None) => {
                let mut chunk = vec![0; length];
                reader.read_exact(&mut chunk).map_err(|_| IO)?;
                if current.sqlite.is_none() {
                    current.sqlite = Some(chunk.starts_with(b"SQLite format 3\0"));
                }
                current.digest.update(&chunk);
                Some(chunk)
            }
            (Direction::Write(writer), Some(data)) if data.len() == length => {
                writer.append(data).map_err(|_| IO)?;
                if current.sqlite.is_none() {
                    current.sqlite = Some(data.starts_with(b"SQLite format 3\0"));
                }
                current.digest.update(data);
                None
            }
            _ => return Err(INVALID),
        };
        if !self.valid() {
            return Err(INVALID);
        }
        let sqlite = current.sqlite == Some(true);
        if sqlite && matches!(current.direction, Direction::Read(_)) {
            sqlite_standalone(&self.path, false)?;
        }
        current.remaining -= length as u64;
        if current.remaining > 0 {
            guard.active = Some(current);
        } else {
            if Stamp::at(&self.path)? != current.stamp {
                return Err(CHANGED);
            }
            if let Direction::Write(writer) = current.direction {
                let protect = sqlite || guard.sqlite;
                if protect {
                    sqlite_standalone(&self.path, true)?;
                }
                if let Some(expected) = &guard.revision {
                    check_content(&self.path, expected)?;
                }
                // sync_all happens before the callback. Keep the lock through
                // rename, not while hashing or waiting for the device to sync.
                let mut publication = None;
                let mut binding_lock = None;
                let mut error = IO;
                let result = writer.publish(|| {
                    publication = Some(COMMIT.lock());
                    {
                        let binding = &self.binding;
                        let local = PUBLISH.lock();
                        let Some(lock) = binding
                            .records
                            .parent()
                            .and_then(|dir| lock_registry(dir).ok())
                        else {
                            error = STORAGE;
                            return false;
                        };
                        binding_lock = Some((local, lock));
                    }
                    if !self.valid() {
                        error = INVALID;
                        return false;
                    }
                    if protect {
                        if let Err(reason) = sqlite_standalone(&self.path, true) {
                            error = reason;
                            return false;
                        }
                    }
                    if !matches!(Stamp::at(&self.path), Ok(now) if now == current.stamp) {
                        error = CHANGED;
                        return false;
                    }
                    true
                });
                result.map_err(|_| error)?;
            }
            guard.sqlite = sqlite;
            guard.revision = Some(current.digest.finalize().into());
        }
        Ok(reply)
    }
}
