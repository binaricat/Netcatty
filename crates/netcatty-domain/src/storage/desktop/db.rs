//! One exclusive Google LevelDB handle per desktop profile. Updates and the
//! origin's byte count are synced in a single write batch.
use super::*;
use leveldb::{
    batch::{Batch, Writebatch},
    database::Database,
    iterator::{Iterable, LevelDBIterator},
    kv::KV,
    options::{Options, ReadOptions, WriteOptions},
};
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" { fn GetACP() -> u32; }


// A missing CURRENT can mean an interrupted upgrade, not a fresh install.
pub(super) fn installed(root: &Path) -> Result<bool, DomainError> {
    let dir = root.join("Local Storage/leveldb");
    if dir.join("CURRENT").try_exists().map_err(|_| invalid())? {
        return Ok(true);
    }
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

struct Key(Vec<u8>);
impl db_key::Key for Key {
    fn from_u8(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
    fn as_slice<T, F: Fn(&[u8]) -> T>(&self, f: F) -> T {
        f(&self.0)
    }
}
const META: &[u8] = b"META:app://netcatty";
#[cfg(any(target_os = "linux", target_os = "macos", test))]
const KEY_REQUEST: &[u8] = b"NETCATTY:pending-safe-storage-key";
const PREFIX: &[u8] = b"_app://netcatty\0";
fn key(name: &str) -> Key {
    Key(format!("_app://netcatty\0\x01{name}").into_bytes())
}

fn encode(text: &str) -> Vec<u8> {
    if text.chars().all(|c| c as u32 <= 255) {
        std::iter::once(1)
            .chain(text.chars().map(|c| c as u8))
            .collect()
    } else {
        std::iter::once(0)
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()
    }
}
fn varint(bytes: &mut &[u8]) -> Result<u64, DomainError> {
    let mut n = 0;
    for i in 0..10 {
        let (&v, tail) = bytes.split_first().ok_or_else(invalid)?;
        *bytes = tail;
        if i == 9 && v > 1 {
            return Err(invalid());
        }
        n |= ((v & 127) as u64) << (7 * i);
        if v < 128 {
            return Ok(n);
        }
    }
    Err(invalid())
}
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
// StorageAreaMetaData protobuf. Refuse unknown layouts instead of discarding fields.
fn metadata(bytes: &[u8], delta: i64) -> Result<Vec<u8>, DomainError> {
    let mut rest = bytes;
    if varint(&mut rest)? != 8 {
        return Err(invalid());
    }
    let _previous = varint(&mut rest)?;
    if varint(&mut rest)? != 16 {
        return Err(invalid());
    }
    let total = varint(&mut rest)?
        .checked_add_signed(delta)
        .ok_or_else(invalid)?;
    if !rest.is_empty() || (delta > 0 && total > 10 * 1024 * 1024) {
        return Err(invalid());
    }
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| invalid())?
        .as_micros() as u64
        + 11644473600000000;
    let mut out = vec![8];
    put(&mut out, micros);
    out.push(16);
    put(&mut out, total);
    Ok(out)
}
// A small key can share a compressed block with tens of MB of unrelated
// Electron data. Desktop already retains the decoded view.
fn read_options<'a>() -> ReadOptions<'a, Key> {
    let mut options = ReadOptions::new();
    options.verify_checksums = true;
    options.fill_cache = false;
    options
}

// Reuse the current block across startup lookups, then release it before
// showing the window. Seek only to supported keys and never copy a neighbor.
pub(super) struct Startup<'a>(leveldb::iterator::Iterator<'a, Key>);
impl Startup<'_> {
    fn lookup(&self, k: Key) -> Result<bool, DomainError> {
        self.0.seek(&k);
        // The Rust wrapper exposes valid() but not status(). A damaged block
        // must abort loading, never look like a missing key.
        let mut error = std::ptr::null();
        // SAFETY: the live iterator owns this handle, and LevelDB returns
        // either null or an allocated error that we release exactly once.
        unsafe {
            leveldb_sys::leveldb_iter_get_error(self.0.raw_iterator(), &raw mut error);
            if !error.is_null() {
                leveldb_sys::leveldb_free(error.cast_mut().cast());
                return Err(invalid());
            }
        }
        Ok(self.0.valid() && self.0.key().0 == k.0)
    }
    pub(super) fn contains(&self, name: &str) -> Result<bool, DomainError> {
        self.lookup(key(name))
    }
    // Only a malformed Chromium string is recoverable. Iterator failures are
    // still fatal, and presence must remain distinct from an absent key.
    pub(super) fn projected(&self, name: &str, partial: &mut bool) -> Result<Option<String>, DomainError> {
        if !self.contains(name)? { return Ok(None); }
        Ok(Some(decode(&self.0.value()).unwrap_or_else(|_| {
            *partial = true;
            String::new()
        })))
    }
    pub(super) fn read(&self, name: &str) -> Result<Option<String>, DomainError> {
        if self.contains(name)? {
            decode(&self.0.value()).map(Some)
        } else {
            Ok(None)
        }
    }
}

pub(super) struct Db {
    database: Database<Key>,
    directory: same_file::Handle,
    settings_modified: Mutex<SystemTime>,
    commit_lock: Mutex<()>,
}
impl Db {
    pub(super) fn settings_modified(&self) -> SystemTime { *self.settings_modified.lock().unwrap() }
    pub(super) fn same_directory(&self, root: &Path) -> Result<bool, DomainError> {
        let path = root.join("Local Storage/leveldb");
        Ok(path.join("CURRENT").is_file() && self.directory == same_file::Handle::from_path(path).map_err(|_| invalid())?)
    }

    pub(super) fn open(root: &Path) -> Result<Self, DomainError> {
        #[cfg(all(any(target_os = "linux", target_os = "macos"), not(test)))]
        let request_key = crate::profile_directory::profile_directory().as_deref() == Some(root);
        #[cfg(any(not(any(target_os = "linux", target_os = "macos")), test))]
        let request_key = false;
        Self::open_profile(root, request_key)
    }

    fn open_profile(root: &Path, _request_key: bool) -> Result<Self, DomainError> {
        let path = root.join("Local Storage/leveldb");
        let _name = path.to_str().ok_or_else(invalid)?;
        #[cfg(windows)]
        if !_name.is_ascii() && unsafe { GetACP() } != 65001 {
            return Err(invalid());
        }
        let fresh = !installed(root)?;
        if fresh {
            fs::create_dir_all(&path).map_err(|_| invalid())?;
        }
        let mut options = Options::new();
        options.create_if_missing = fresh;
        options.error_if_exists = fresh;
        options.paranoid_checks = true;
        let directory = same_file::Handle::from_path(&path).map_err(|_| invalid())?;
        let db = Self {
            database: Database::open(&path, options).map_err(|_| {
                DomainError::Storage(
                    "Close the other Netcatty window and check the original profile.".into(),
                )
            })?,
            directory,
            settings_modified: Mutex::new(SystemTime::now()),
            commit_lock: Mutex::new(()),
        };
        if fresh {
            let mut batch = Writebatch::new();
            batch.put(Key(b"VERSION".to_vec()), b"1");
            batch.put(Key(META.to_vec()), &[8, 1, 16, 0]);
            // Only the exclusive creator can request a first key. Keep the request
            // outside Chromium's origin so no preference or export can grant it.
            #[cfg(any(target_os = "linux", target_os = "macos", test))]
            if _request_key && !root.join("Local State").try_exists().unwrap_or(true) {
                batch.put(Key(KEY_REQUEST.to_vec()), b"pending");
            }
            let mut options = WriteOptions::new();
            options.sync = true;
            db.database.write(options, &batch).map_err(|_| invalid())?;
        }
        Ok(db)
    }
    #[cfg(any(target_os = "linux", target_os = "macos", test))]
    pub(super) fn key_request_pending(&self) -> Result<bool, DomainError> {
        Ok(self.raw(Key(KEY_REQUEST.to_vec()))?.as_deref() == Some(b"pending"))
    }
    #[cfg(any(target_os = "linux", target_os = "macos", test))]
    pub(super) fn finish_key_request(&self, root: &Path, provision: impl FnOnce() -> Result<(), DomainError>) -> Result<(), DomainError> {
        if !self.key_request_pending()? {
            return Ok(());
        }
        // Electron may have taken ownership since the last unsuccessful attempt.
        if !root.join("Local State").try_exists().map_err(|_| invalid())? {
            provision()?;
        }
        let mut options = WriteOptions::new();
        options.sync = true;
        self.database.delete(options, Key(KEY_REQUEST.to_vec())).map_err(|_| invalid())
    }
    pub(super) fn startup(&self) -> Result<Startup<'_>, DomainError> {
        let reader = Startup(self.database.iter(read_options()));
        if !reader.lookup(Key(b"VERSION".to_vec()))? || reader.0.value() != b"1" {
            return Err(invalid());
        }
        Ok(reader)
    }
    fn raw(&self, k: Key) -> Result<Option<Vec<u8>>, DomainError> {
        self.database.get(read_options(), k).map_err(|_| invalid())
    }
    pub(super) fn read_optional(&self, name: &str, malformed: impl FnOnce() -> Option<String>) -> Result<Option<String>, DomainError> {
        let Some(bytes) = self.raw(key(name))? else { return Ok(None) };
        Ok(decode(&bytes).map(Some).unwrap_or_else(|_| malformed()))
    }
    pub(super) fn read(&self, name: &str) -> Result<Option<String>, DomainError> {
        self.raw(key(name))?.map(|bytes| decode(&bytes)).transpose()
    }
    pub(super) fn commit(&self, updates: &[(&str, Option<String>)]) -> Result<(), DomainError> {
        // A batch alone does not serialize the read-modify-write of the origin byte count.
        let _commit = self.commit_lock.lock().map_err(|_| invalid())?;
        let mut batch = Writebatch::new();
        let mut delta = 0i64;
        let mut changed = false;
        for (name, value) in updates {
            let old = self.raw(key(name))?;
            let Some(value) = value else {
                if let Some(old) = old {
                    let k = key(name);
                    delta -= (old.len() + k.0.len() - PREFIX.len()) as i64;
                    batch.delete(k);
                    changed = true;
                }
                continue;
            };
            let bytes = encode(value);
            if old.as_deref() == Some(bytes.as_slice()) {
                continue;
            }
            let k = key(name);
            delta += bytes.len() as i64 - old.as_ref().map_or(0, |s| s.len()) as i64;
            if old.is_none() {
                delta += (k.0.len() - PREFIX.len()) as i64
            }
            batch.put(k, &bytes);
            changed = true;
        }
        if !changed {
            return Ok(());
        }
        let meta = self.raw(Key(META.to_vec()))?.ok_or_else(invalid)?;
        batch.put(Key(META.to_vec()), &metadata(&meta, delta)?);
        let mut options = WriteOptions::new();
        options.sync = true;
        self.database.write(options, &batch).map_err(|_| invalid())?;
        // This handle excludes Electron writers. Notify other GPUI windows only
        // after the settings batch or provider change is durable.
        if updates.iter().any(|(key, _)| {
            *key == "netcatty_settings_revision_v1"
                || key.starts_with("netcatty_provider_")
                || *key == "netcatty_convergent_sync_config_v2"
                || electron::AI.iter().any(|(name, _)| name == key)
        }) {
            *self.settings_modified.lock().map_err(|_| invalid())? = SystemTime::now();
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn fixture_temp_dir() -> std::path::PathBuf {
    // LevelDB appends forward slashes, invalid with Windows verbatim paths.
    let root = std::env::temp_dir();
    #[cfg(not(windows))]
    let root = root.canonicalize().unwrap();
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn locked_profile_returns_storage_error_and_reopens_after_release() {
        let root = fixture_temp_dir().join(uuid::Uuid::new_v4().to_string());
        install_fixture(&root, &[("hosts", "original")]);
        let db = Db::open(&root).unwrap();
        assert!(matches!(Db::open(&root), Err(DomainError::Storage(_))));
        drop(db);
        {
            let db = Db::open(&root).unwrap();
            assert_eq!(db.startup().unwrap().read("hosts").unwrap().as_deref(), Some("original"));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires dbus-run-session and gnome-keyring-daemon"]
    fn linux_refresh_leaves_first_key_for_the_first_write() {
        const CHILD: &str = "NETCATTY_TEST_FRESH_KEYRING";
        if std::env::var_os(CHILD).is_none() {
            let home = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
            let status = std::process::Command::new("dbus-run-session")
                .args(["--", "sh", "-ec", r#"
                    umask 077
                    printf fixture | gnome-keyring-daemon --unlock --components=secrets
                    gnome-keyring-daemon --start --components=secrets
                    exec "$1" linux_refresh_leaves_first_key --ignored
                "#, "sh"])
                .arg(std::env::current_exe().unwrap())
                .current_dir(&home).env_clear().env("PATH", "/usr/bin:/bin")
                .env("HOME", &home).env("XDG_RUNTIME_DIR", &home).env(CHILD, "1")
                .status().unwrap();
            fs::remove_dir_all(home).unwrap();
            assert!(status.success());
            return;
        }
        let root = std::env::current_dir().unwrap().join("profile");
        drop(Db::open_profile(&root, true).unwrap());
        let store = Arc::new(MemorySecretStore::default());
        let data = Desktop::mount(root.clone(), store.clone(), store).unwrap();
        assert_eq!(data.protection_available(false), None);
        assert_eq!(data.protection_available(true), Some(true));
        let settings = json!({"ai":{"providers":[]}});
        provider_fields::verify_local_restore(None, Some(&settings), &*data, |_| panic!()).unwrap();
        assert!(data.db.key_request_pending().unwrap());
        fs::write(root.join("Local State"), "{}").unwrap();
        assert_eq!(data.protection_available(true), Some(false));
        fs::remove_file(root.join("Local State")).unwrap();
        let sealed = data.fields.seal("fixture").unwrap();
        assert!(!data.db.key_request_pending().unwrap());
        assert_eq!(data.protection_available(true), Some(true));
        let payload = SyncPayload {
            raw_settings_json: Some(json!({"ai":{"providers":[{"id":"lab","apiKey":sealed}]}})),
            ..Default::default()
        };
        let path = data.write_backup(&payload, "before_restore", Default::default(), None).unwrap();
        let vault = FileVaultStore { desktop: Some(data.clone()), device: None, root_dir: root };
        vault.restore_with_settings(&path, None, None, || panic!(), 2, Default::default(), |_| Ok(()), |_, next| {
            assert_eq!(next.payload.raw_settings_json, payload.raw_settings_json);
            provider_fields::verify_local_restore(None, next.payload.raw_settings_json.as_ref(), &*data, |_| panic!())
        }).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn first_write_can_create_a_key_but_reopening_never_replaces_it() {
        use super::super::{Desktop, MemorySecretStore, SecretStore, ELECTRON_KEYCHAIN_ACCOUNT};
        use std::sync::Arc;
        for existing in [false, true] {
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            drop(Db::open_profile(&root, true).unwrap());
            let store = Arc::new(MemorySecretStore::default());
            if existing { store.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "original").unwrap(); }
            let mount = || Desktop::mount(root.clone(), store.clone(), Arc::new(MemorySecretStore::default())).unwrap();
            let desktop = mount();
            assert_eq!(desktop.fields.protection_available(true), existing.then_some(true));
            assert!(desktop.db.key_request_pending().unwrap());
            assert_eq!(store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT).unwrap().is_some(), existing);
            let sealed = desktop.fields.seal("fixture").unwrap();
            assert!(sealed.starts_with("enc:v1:"));
            drop(desktop);
            assert_eq!(mount().fields.open(&sealed).unwrap(), "fixture");
            if existing { assert_eq!(store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT).unwrap().unwrap(), "original"); }
            store.delete_secret(ELECTRON_KEYCHAIN_ACCOUNT).unwrap();
            assert_eq!(mount().fields.protection_available(true), Some(false));
            assert!(mount().fields.seal("replacement").is_err());
            assert!(store.get_secret(ELECTRON_KEYCHAIN_ACCOUNT).unwrap().is_none());
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn only_an_unfinished_first_key_request_survives_reopening() {
        for electron in [false, true] {
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            let db = Db::open_profile(&root, true).unwrap();
            assert!(db.finish_key_request(&root, || Err(invalid())).is_err());
            db.commit(&[("theme", Some("dark".into()))]).unwrap();
            drop(db);
            if electron { fs::write(root.join("Local State"), "{}").unwrap(); }
            let db = Db::open_profile(&root, true).unwrap();
            assert_eq!(db.read("theme").unwrap().as_deref(), Some("dark"));
            let mut created = false;
            db.finish_key_request(&root, || { created = true; Ok(()) }).unwrap();
            assert_eq!(created, !electron);
            drop(db);
            if electron { fs::remove_file(root.join("Local State")).unwrap(); }
            Db::open_profile(&root, true).unwrap().finish_key_request(&root, || panic!("replaced key")).unwrap();
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn startup_skips_large_neighbors_and_rejects_corrupt_blocks() {
        use leveldb::compaction::Compaction;
        let root = fixture_temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = root.join("Local Storage/leveldb");
        fs::create_dir_all(&path).unwrap();
        let mut options = Options::new();
        options.create_if_missing = true;
        let db = Database::<Key>::open(&path, options).unwrap();
        let version = Key(b"VERSION".to_vec());
        db.put(WriteOptions::new(), &version, b"1").unwrap();
        db.put(WriteOptions::new(), key("hosts"), &encode("猫"))
            .unwrap();
        db.put(WriteOptions::new(), key("netcatty_theme_v1"), &encode("dark")).unwrap();
        db.put(WriteOptions::new(), key("unknown"), &vec![9; 1024 * 1024])
            .unwrap();
        db.compact(&version, &key("z"));
        drop(db);

        {
            let (_source, rows) = super::super::indexed_db::local_storage(&root).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows.get(&key("netcatty_theme_v1").0), Some(&encode("dark")));
        }
        assert!(!read_options().fill_cache);
        {
            let db = Db::open(&root).unwrap();
            let reader = db.startup().unwrap();
            assert!(reader.read("missing").unwrap().is_none());
            assert_eq!(reader.read("hosts").unwrap().as_deref(), Some("猫"));
            assert!(reader.read("zz").unwrap().is_none());
            assert!(reader.read("hosts").unwrap().is_some());
        }

        let table = fs::read_dir(&path)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "ldb"))
            .unwrap();
        let mut bytes = fs::read(&table).unwrap();
        bytes[0] ^= 1;
        fs::write(table, bytes).unwrap();
        assert!(super::super::indexed_db::local_storage(&root).is_err());
        {
            let db = Db::open(&root).unwrap();
            assert!(db.startup().is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn counts_latin_and_wide_text_and_rejects_unknown_metadata() {
        for s in ["abc", "éå", "秘密 🐈"] {
            assert_eq!(decode(&encode(s)).unwrap(), s);
        }
        let updated = metadata(&[8, 7, 16, 12], -4).unwrap();
        let mut rest = updated.as_slice();
        assert_eq!(varint(&mut rest).unwrap(), 8);
        varint(&mut rest).unwrap();
        assert_eq!(rest, [16, 8]);
        assert!(metadata(&[8, 7, 16, 12, 20, 1], 0).is_err());
        assert!(metadata(&[8, 7, 16, 12], -13).is_err());
        assert!(metadata(&[8, 7, 16, 12], 11 * 1024 * 1024).is_err());
    }
}

#[cfg(any(test, feature = "desktop-fixtures"))]
pub(super) fn install_fixture(root: &Path, values: &[(&str, &str)]) {
    let path = root.join("Local Storage/leveldb");
    fs::create_dir_all(&path).unwrap();
    let mut options = Options::new();
    options.create_if_missing = true;
    options.error_if_exists = true;
    let db = Database::<Key>::open(&path, options).unwrap();
    db.put(WriteOptions::new(), Key(b"VERSION".to_vec()), b"1")
        .unwrap();
    db.put(WriteOptions::new(), Key(META.to_vec()), &[8, 1, 16, 0])
        .unwrap();
    drop(db);
    Db::open(root)
        .unwrap()
        .commit(
            &values
                .iter()
                .map(|&(k, v)| (k, Some(v.to_owned())))
                .collect::<Vec<_>>(),
        )
        .unwrap();
}
