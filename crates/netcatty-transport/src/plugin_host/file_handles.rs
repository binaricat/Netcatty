//! One table per JS runtime. Pending UI requests carry a weak reference so an
//! abandoned picker cannot retain a worker, its table or any temporary grants.
pub(crate) mod filesystem_broker;
mod revocation;
mod transfer;
use revocation::PendingPicker;

use super::package;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio_util::sync::CancellationToken;
use transfer::TransferState;
pub(super) use transfer::CHUNK;

const MAX_HANDLES: usize = 16;
const TOTAL: usize = 64;
const MAX_BINDINGS: usize = 128;
const MAX_RECORD: u64 = 1 << 20;
const INVALID: &str = "File handle unavailable";
const FULL: &str = "Too many open file handles";
const STORAGE: &str = "File binding storage unavailable";
static SLOTS: Semaphore = Semaphore::const_new(TOTAL);
// Serialize file binding publication with revoke_grants, including across
// worker replacement. Only the final publication step of a transfer takes this lock.
static PUBLISH: Mutex<()> = Mutex::new(());

type Result<T> = std::result::Result<T, &'static str>;

pub struct PluginFiles {
    stop: CancellationToken,
    records: PathBuf,
    owner: String,
    handles: Mutex<BTreeMap<String, Entry>>,
    pickers: Mutex<Vec<Weak<PendingPicker>>>,
}

/// One outstanding native picker. It cannot keep its worker alive or be
/// redeemed against a replacement worker, even for the same plugin.
pub struct FilePicker {
    files: Weak<PluginFiles>,
    pending: Arc<PendingPicker>,
}

impl FilePicker {
    pub async fn revoked(&self) {
        self.pending.revoked.cancelled().await;
    }

    pub fn selected(self, path: &Path) -> Result<(Arc<PluginFiles>, String)> {
        let files = self.files.upgrade().ok_or(INVALID)?;
        if self.pending.revoked.is_cancelled() {
            return Err(INVALID);
        }
        let id = files.finish_picker(path, self.pending.generation)?;
        Ok((files, id))
    }
}

struct Entry {
    transfer: Arc<Mutex<TransferState>>,
    _slot: SemaphorePermit<'static>,
    path: PathBuf,
    binding: Arc<Binding>,
    stop: CancellationToken,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Records {
    owner: String,
    entries: BTreeMap<String, PathBuf>,
}

// A single saved-token revoke must not cancel independent file choices.
// Revoke-all removes the picker generation as well as the saved registry.
// A subsequent selection creates a new generation, never reviving old leases.
const PICKER_GENERATION: &str = ".file-picker-generation";
type Generation = [u8; 16];

fn generation(dir: &Path) -> Result<Option<Generation>> {
    let marker = dir.join(PICKER_GENERATION);
    match fs::symlink_metadata(&marker) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() => (),
        _ => return Err(STORAGE),
    }
    let bytes = package::read_bounded(&marker, 16).map_err(|_| STORAGE)?;
    Ok(Some(bytes.try_into().map_err(|_| STORAGE)?))
}

fn picker_generation(dir: &Path) -> Result<Generation> {
    let _publish = PUBLISH.lock();
    let _registry = lock_registry(dir)?;
    if let Some(current) = generation(dir)? {
        return Ok(current);
    }
    let next = uuid::Uuid::new_v4().into_bytes();
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
    std::io::Write::write_all(&mut temp, &next).map_err(|_| STORAGE)?;
    temp.persist_noclobber(dir.join(PICKER_GENERATION))
        .map_err(|_| STORAGE)?;
    Ok(next)
}

enum Source {
    Picker(Generation),
    Saved(String),
}

struct Binding {
    records: PathBuf,
    owner: String,
    source: Source,
}

impl Binding {
    fn valid(&self, path: &Path) -> bool {
        match &self.source {
            Source::Picker(expected) => self
                .records
                .parent()
                .is_some_and(|dir| generation(dir) == Ok(Some(*expected))),
            Source::Saved(key) => Records::load(&self.records, &self.owner)
                .is_ok_and(|r| r.entries.get(key).is_some_and(|saved| saved == path)),
        }
    }
}

// Registry replacement is atomic. Serialize read-modify-write operations and
// the last authorization check through publication across cooperating processes.
fn lock_registry(directory: &Path) -> Result<fs::File> {
    if !fs::symlink_metadata(directory).is_ok_and(|m| m.is_dir()) {
        return Err(STORAGE);
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join(".file-bindings.lock"))
        .map_err(|_| STORAGE)?;
    lock.try_lock().map_err(|_| STORAGE)?;
    Ok(lock)
}

pub(super) fn clear(directory: &Path) -> std::result::Result<(), String> {
    let _lock = PUBLISH.lock();
    if !directory.try_exists().map_err(|_| STORAGE)? {
        return Ok(());
    }
    let _registry = lock_registry(directory)?;
    let remove = |name: &str| match fs::remove_file(directory.join(name)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(String::from(STORAGE)),
    };
    remove(PICKER_GENERATION).and(remove("file_bindings.json"))
}

impl Records {
    fn load(path: &Path, owner: &str) -> Result<Self> {
        let empty = || Records {
            owner: owner.to_owned(),
            ..Default::default()
        };
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(empty()),
            Ok(meta) if meta.is_file() => (),
            _ => return Err(STORAGE),
        }
        let bytes = package::read_bounded(path, MAX_RECORD).map_err(|_| STORAGE)?;
        let records: Records = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
        if records.entries.len() > MAX_BINDINGS {
            return Err(STORAGE);
        }
        Ok(if records.owner == owner {
            records
        } else {
            empty()
        })
    }
}

impl PluginFiles {
    pub const MAX_FILE_BYTES: u64 = transfer::MAX_FILE_BYTES;
    pub(super) fn new(
        directory: &Path,
        plugin: &str,
        generation: &str,
        stop: CancellationToken,
    ) -> Self {
        Self {
            stop,
            owner: format!("{plugin}/{generation}"),
            records: directory.join("file_bindings.json"),
            handles: Mutex::default(),
            pickers: Mutex::default(),
        }
    }

    fn active(&self) -> Result<()> {
        if self.stop.is_cancelled() {
            Err(INVALID)
        } else {
            Ok(())
        }
    }

    fn register(&self, path: PathBuf, source: Source) -> Result<String> {
        let mut handles = self.handles.lock();
        self.active()?;
        if !path.is_absolute() {
            return Err(INVALID);
        }
        handles.retain(|_, entry| !entry.stop.is_cancelled());
        if handles.len() >= MAX_HANDLES {
            let current = self.load()?;
            let picker = generation(self.records.parent().ok_or(STORAGE)?)?;
            handles.retain(|_, e| match &e.binding.source {
                Source::Picker(expected) => picker == Some(*expected),
                Source::Saved(key) => current.entries.get(key) == Some(&e.path),
            });
        }
        if handles.len() >= MAX_HANDLES {
            return Err(FULL);
        }
        let slot = SLOTS.try_acquire().map_err(|_| FULL)?;
        let id = format!("fh_{}", uuid::Uuid::new_v4().simple());
        handles.insert(
            id.clone(),
            Entry {
                transfer: Arc::default(),
                _slot: slot,
                path,
                binding: Arc::new(Binding {
                    source,
                    owner: self.owner.clone(),
                    records: self.records.clone(),
                }),
                stop: self.stop.child_token(),
            },
        );
        Ok(id)
    }

    /// Capture authority on the IO executor before displaying the dialog.
    pub fn prepare_picker(self: &Arc<Self>) -> Result<FilePicker> {
        self.active()?;
        let generation = picker_generation(self.records.parent().ok_or(STORAGE)?)?;
        self.active()?;
        let pending = Arc::new(PendingPicker {
            generation,
            revoked: self.stop.child_token(),
        });
        let mut pickers = self.pickers.lock();
        pickers.retain(|p| p.strong_count() != 0);
        pickers.push(Arc::downgrade(&pending));
        Ok(FilePicker {
            files: Arc::downgrade(self),
            pending,
        })
    }

    #[cfg(test)]
    fn selected(&self, path: &Path) -> Result<String> {
        self.active()?;
        let current = picker_generation(self.records.parent().ok_or(STORAGE)?)?;
        self.finish_picker(path, current)
    }

    fn finish_picker(&self, path: &Path, expected: Generation) -> Result<String> {
        self.active()?;
        let directory = self.records.parent().ok_or(STORAGE)?;
        if generation(directory)? != Some(expected) {
            return Err(INVALID);
        }
        let parent = path
            .parent()
            .ok_or(INVALID)?
            .canonicalize()
            .map_err(|_| INVALID)?;
        let selected = parent.join(path.file_name().ok_or(INVALID)?);
        let path = match fs::symlink_metadata(&selected) {
            Ok(_) if selected.is_file() => selected.canonicalize().map_err(|_| INVALID)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => selected,
            _ => return Err(INVALID),
        };
        // Never hold publication locks while the user chooses or while
        // canonicalizing a path that may reside on a network volume.
        let _publish = PUBLISH.lock();
        let _registry = lock_registry(directory)?;
        if generation(directory)? != Some(expected) {
            return Err(INVALID);
        }
        self.register(path, Source::Picker(expected))
    }

    pub fn close(&self, id: &str) {
        self.handles.lock().remove(id);
    }

    pub fn access(&self, id: &str) -> Result<FileAccess> {
        let handles = self.handles.lock();
        self.active()?;
        let entry = handles.get(id).ok_or(INVALID)?;
        Ok(FileAccess {
            transfer: Arc::downgrade(&entry.transfer),
            binding: entry.binding.clone(),
            path: entry.path.clone(),
            stop: entry.stop.clone(),
        })
    }

    fn load(&self) -> Result<Records> {
        self.active()?;
        Records::load(&self.records, &self.owner)
    }

    fn save(&self, records: &Records) -> Result<()> {
        let dir = self.records.parent().ok_or(STORAGE)?;
        if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            return Err(STORAGE);
        }
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| STORAGE)?;
        serde_json::to_writer(&mut temp, records).map_err(|_| STORAGE)?;
        if temp.as_file().metadata().map_err(|_| STORAGE)?.len() > MAX_RECORD {
            return Err(STORAGE);
        }
        self.active()?;
        temp.persist(&self.records).map_err(|_| STORAGE)?;
        Ok(())
    }

    pub fn bind(&self, id: &str) -> Result<(String, String)> {
        let _publish = PUBLISH.lock();
        let _registry = lock_registry(self.records.parent().ok_or(STORAGE)?)?;
        let mut records = self.load()?;
        let handles = self.handles.lock();
        let entry = handles.get(id).ok_or(INVALID)?;
        let authorized = match &entry.binding.source {
            Source::Saved(key) => records.entries.get(key) == Some(&entry.path),
            Source::Picker(_) => entry.binding.valid(&entry.path),
        };
        if entry.stop.is_cancelled() || !authorized {
            return Err(INVALID);
        }
        if records.entries.len() >= MAX_BINDINGS {
            return Err("Too many file bindings");
        }
        let token = format!("fb_{}", uuid::Uuid::new_v4().simple());
        let name = entry
            .path
            .file_name()
            .ok_or(INVALID)?
            .to_string_lossy()
            .into_owned();
        records
            .entries
            .insert(package::hash(token.as_bytes()), entry.path.clone());
        self.save(&records)?;
        Ok((token, name))
    }

    pub fn reopen(&self, token: &str) -> Result<Option<String>> {
        let _publish = PUBLISH.lock();
        let key = package::hash(token.as_bytes());
        let Some(path) = self.load()?.entries.remove(&key) else {
            return Ok(None);
        };
        self.register(path, Source::Saved(key)).map(Some)
    }

    pub fn revoke(&self, token: &str) -> Result<bool> {
        let _publish = PUBLISH.lock();
        let _registry = lock_registry(self.records.parent().ok_or(STORAGE)?)?;
        let mut records = self.load()?;
        let key = package::hash(token.as_bytes());
        if records.entries.remove(&key).is_none() {
            return Ok(false);
        }
        self.save(&records)?;
        self.handles
            .lock()
            .retain(|_, e| !matches!(&e.binding.source, Source::Saved(k) if k == &key));
        Ok(true)
    }
}

/// A lease held by background IO is cancelled on explicit close, revocation,
/// worker cancellation or table destruction. It cannot keep the table alive.
pub struct FileAccess {
    binding: Arc<Binding>,
    transfer: Weak<Mutex<TransferState>>,
    path: PathBuf,
    stop: CancellationToken,
}

impl FileAccess {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn valid(&self) -> bool {
        if self.stop.is_cancelled() {
            return false;
        }
        if !self.binding.valid(&self.path) {
            self.stop.cancel();
            return false;
        }
        let Some(parent) = self.path.parent() else {
            return false;
        };
        if !parent.canonicalize().is_ok_and(|p| p == parent) {
            return false;
        }
        let regular_file = match fs::symlink_metadata(&self.path) {
            Ok(m) => m.is_file(),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        regular_file && !self.stop.is_cancelled()
    }

    #[cfg(test)]
    pub(super) fn read(&self, max_bytes: u64) -> Result<Vec<u8>> {
        let (token, size) = self.begin_read(max_bytes)?;
        let mut bytes = Vec::new();
        loop {
            let chunk = self.chunk(&token, None)?.ok_or(INVALID)?;
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 == size {
                return Ok(bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests;
