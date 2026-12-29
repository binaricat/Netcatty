//! Chromium owns the base. Native writes replace only the changed keys in
//! one atomic overlay. A null entry hides a key, including after rollback.
use super::*;

#[cfg(any(test, feature = "desktop-fixtures"))]
#[path = "test_db.rs"]
mod fixture;
#[cfg(any(test, feature = "desktop-fixtures"))]
pub(super) fn install_fixture(root: &Path, values: &[(&str, &str)]) {
    fixture::install_fixture(root, values);
}

const OVERLAY: &str = "desktop-overrides.json";

pub(super) fn installed(root: &Path, local: &Path) -> Result<bool, DomainError> {
    let dir = root.join("Local Storage/leveldb");
    if dir.join("CURRENT").try_exists().map_err(|_| invalid())? {
        return Ok(true);
    }
    require_unattached(local)?;
    match fs::read_dir(dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(invalid());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
        _ => return Err(invalid()),
    }
    Ok(false)
}

pub(super) fn require_unattached(local: &Path) -> Result<(), DomainError> {
    if attached(local)? {
        return Err(DomainError::MissingDesktopProfile);
    }
    Ok(())
}

pub(super) fn attached(local: &Path) -> Result<bool, DomainError> {
    let mut found = false;
    for name in [
        "desktop-state.json",
        "desktop-state.pending",
        "desktop-selected",
        OVERLAY,
    ] {
        match fs::symlink_metadata(local.join(name)) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Ok(meta) if name == "desktop-selected" => {
                if !meta.is_file()
                    || meta.len() != 9
                    || fs::read(local.join(name)).map_err(|_| invalid())? != b"electron\n"
                {
                    return Err(invalid());
                }
                found = true;
            }
            Ok(meta) if meta.is_file() => found = true,
            _ => return Err(invalid()),
        }
    }
    Ok(found)
}

type Overrides = BTreeMap<String, Option<String>>;
pub(super) struct Db {
    rows: BTreeMap<Vec<u8>, Vec<u8>>,
    path: PathBuf,
    changes: Mutex<Overrides>,
    directory: same_file::Handle,
    _writer: File,
}

pub(super) struct Startup<'a>(&'a Db);
impl Startup<'_> {
    pub(super) fn contains(&self, name: &str) -> Result<bool, DomainError> {
        Ok(self
            .0
            .read_optional(name, || Some(String::new()))?
            .is_some())
    }
    pub(super) fn projected(
        &self,
        name: &str,
        partial: &mut bool,
    ) -> Result<Option<String>, DomainError> {
        self.0.read_optional(name, || {
            *partial = true;
            Some(String::new())
        })
    }
    pub(super) fn read(&self, name: &str) -> Result<Option<String>, DomainError> {
        self.0.read(name)
    }
}

impl Db {
    #[cfg(test)]
    pub(super) fn open(root: &Path) -> Result<Self, DomainError> {
        Self::open_at(root, &root.join("native"))
    }

    pub(super) fn open_at(root: &Path, local: &Path) -> Result<Self, DomainError> {
        // macOS exposes its own temporary directory as /var/folders, a link
        // to /private/var/folders. Keep no-follow on every profile component.
        let resolved = root
            .strip_prefix("/var/folders")
            .ok()
            .map(|tail| Path::new("/private/var/folders").join(tail));
        let root = resolved.as_deref().unwrap_or(root);
        indexed_db::wait_for_handoff(root, false).map_err(|_| invalid())?;
        // Serialize native windows without creating a lock or log in Chromium.
        let writer = File::open(root).map_err(|_| invalid())?;
        writer.try_lock().map_err(|_| invalid())?;
        let directory = same_file::Handle::from_path(root.join("Local Storage/leveldb"))
            .map_err(|_| invalid())?;
        let (_source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
        let path = local.join(OVERLAY);
        let changes: Overrides = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| invalid())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            _ => return Err(invalid()),
        };
        Ok(Self {
            rows,
            path,
            changes: Mutex::new(changes),
            directory,
            _writer: writer,
        })
    }

    pub(super) fn same_directory(&self, root: &Path) -> Result<bool, DomainError> {
        let path = root.join("Local Storage/leveldb");
        Ok(path.join("CURRENT").is_file()
            && self.directory == same_file::Handle::from_path(path).map_err(|_| invalid())?)
    }
    pub(super) fn startup(&self) -> Result<Startup<'_>, DomainError> {
        Ok(Startup(self))
    }
    pub(super) fn read_optional(
        &self,
        name: &str,
        malformed: impl FnOnce() -> Option<String>,
    ) -> Result<Option<String>, DomainError> {
        if name != APPLY_IN_PROGRESS {
            if let Some(value) = self.changes.lock().map_err(|_| invalid())?.get(name) {
                return Ok(value.clone());
            }
        }
        let key = format!("_app://netcatty\0\x01{name}");
        let Some(bytes) = self.rows.get(key.as_bytes()) else {
            return Ok(None);
        };
        Ok(decode(bytes).map(Some).unwrap_or_else(|_| malformed()))
    }
    pub(super) fn read(&self, name: &str) -> Result<Option<String>, DomainError> {
        let mut broken = false;
        let value = self.read_optional(name, || {
            broken = true;
            None
        })?;
        if broken {
            return Err(invalid());
        }
        Ok(value)
    }
    pub(super) fn commit(&self, updates: &[(&str, Option<String>)]) -> Result<(), DomainError> {
        let mut changes = self.changes.lock().map_err(|_| invalid())?;
        let mut next = changes.clone();
        for (name, value) in updates {
            next.insert((*name).into(), value.clone());
        }
        if next != *changes {
            FileVaultStore::write_atomic(
                &self.path,
                &serde_json::to_vec(&next).map_err(|_| invalid())?,
            )?;
            *changes = next;
        }
        Ok(())
    }
}
