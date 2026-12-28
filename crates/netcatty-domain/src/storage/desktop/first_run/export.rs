//! One-shot Linux vault export. Never open an installed Chromium database for writing.
use super::*;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn write_profile(root: &Path, payload: SyncPayload) -> Result<(), DomainError> {
    write_profile_with(root, payload, credentials::seal)
}

pub(super) fn write_profile_with(
    root: &Path,
    mut payload: SyncPayload,
    seal: impl FnOnce(&mut Value) -> Result<(), DomainError>,
) -> Result<(), DomainError> {
    credentials::validate(&payload)?;
    // Never transfer launch or reconnect consent to another application.
    let rules = std::mem::take(&mut payload.port_forwarding_rules);
    if rules
        .iter()
        .any(|rule| rule.auto_start != Some(false) || rule.auto_reconnect != Some(false))
    {
        return Err(invalid());
    }
    let rows = rules
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    if address_book::forwards::transfer(&mut payload, rows, |_| false) != 0
        || payload.port_forwarding_rules != rules
    {
        return Err(invalid());
    }
    let hosts: std::collections::HashSet<_> = payload.hosts.iter().map(|h| &h.id).collect();
    let proxies: std::collections::HashSet<_> =
        payload.proxy_profiles.iter().map(|p| &p.id).collect();
    if hosts.len() != payload.hosts.len()
        || proxies.len() != payload.proxy_profiles.len()
        || payload.hosts.iter().any(|h| {
            h.id.trim().is_empty()
                || h.host_chain
                    .as_ref()
                    .is_some_and(|c| c.host_ids.iter().any(|id| !hosts.contains(id)))
                || h.proxy_profile_id
                    .as_ref()
                    .is_some_and(|id| !proxies.contains(id))
        })
        || payload.convergent_sync.is_some()
        || payload.raw_settings_json.is_some()
        || payload.sync_meta.is_some()
    {
        return Err(invalid());
    }
    if payload
        .keys
        .iter()
        .any(|k| k.save_passphrase == Some(true) && k.passphrase.is_none())
        || !payload.extras.is_empty()
        || payload.plugin_sidecars.is_some()
        || !payload.remote_desktop_certs.is_empty()
        || payload.settings.is_some()
        || payload
            .browser_bookmarks
            .as_ref()
            .is_some_and(|v| !v.is_empty())
        || payload.ai_sessions.as_ref().is_some_and(|v| !v.is_empty())
        || payload
            .monitor_panels
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    {
        return Err(invalid());
    }
    let mut doc = serde_json::to_value(&payload).map_err(|_| invalid())?;
    seal(&mut doc)?;
    let mut rows = BTreeMap::new();
    let mut size = 0;
    for &(name, field) in electron::COLLECTIONS {
        let Some(value) = doc.get(field).filter(|v| !v.is_null()) else {
            continue;
        };
        if !value.is_array() {
            return Err(invalid());
        }
        let text = serde_json::to_string(value).map_err(|_| invalid())?;
        if text.contains("enc:gpui:") {
            return Err(invalid());
        }
        let key = format!("_app://netcatty\0\x01{name}").into_bytes();
        let encoded: Vec<u8> = if text.is_ascii() {
            std::iter::once(1).chain(text.bytes()).collect()
        } else {
            std::iter::once(0)
                .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
                .collect()
        };
        size += name.len() + 1 + encoded.len();
        if size > 10 * 1024 * 1024 {
            return Err(invalid());
        }
        rows.insert(key, encoded);
    }
    let mut meta = vec![8];
    put(
        &mut meta,
        chrono::Utc::now().timestamp_micros() as u64 + 11644473600000000,
    );
    meta.push(16);
    put(&mut meta, size as u64);
    let options = rusty_leveldb::in_memory();
    let env = options.env.clone();
    let path = Path::new("export");
    let mut db = rusty_leveldb::DB::open(path, options).map_err(|_| invalid())?;
    db.put(b"VERSION", b"1").map_err(|_| invalid())?;
    db.put(b"META:app://netcatty", &meta)
        .map_err(|_| invalid())?;
    for (key, value) in &rows {
        db.put(key, value).map_err(|_| invalid())?;
    }
    db.close().map_err(|_| invalid())?;
    drop(db);
    let dir = root.join("Local Storage/leveldb");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|_| invalid())?;
    let mut private = File::options();
    private.write(true).create_new(true).mode(0o600);
    for name in env.children(path).map_err(|_| invalid())? {
        if name == Path::new("LOCK") || name == Path::new("LOG") {
            continue;
        }
        let mut input = env
            .open_sequential_file(&path.join(&name))
            .map_err(|_| invalid())?;
        let mut file = private.open(dir.join(name)).map_err(|_| invalid())?;
        std::io::copy(&mut input, &mut file).map_err(|_| invalid())?;
        file.sync_all().map_err(|_| invalid())?;
    }
    private.open(dir.join("LOCK")).map_err(|_| invalid())?;
    for folder in [&dir, &root.join("Local Storage"), root] {
        File::open(folder)
            .and_then(|f| f.sync_all())
            .map_err(|_| invalid())?;
    }
    // Independently follow CURRENT, the manifest and live WAL, just like first run.
    let (_lock, actual) = indexed_db::local_storage(root).map_err(|_| invalid())?;
    if actual != rows {
        return Err(invalid());
    }
    Ok(())
}

impl FileVaultStore {
    pub fn export_electron_vault(
        &self,
        payload: SyncPayload,
        revision: &[u8],
    ) -> Result<PathBuf, DomainError> {
        let home = dirs::home_dir().ok_or_else(invalid)?;
        self.export_electron_vault_to(&home, payload, revision, write_profile)
    }

    fn export_electron_vault_to(
        &self,
        home: &Path,
        payload: SyncPayload,
        revision: &[u8],
        write: impl FnOnce(&Path, SyncPayload) -> Result<(), DomainError>,
    ) -> Result<PathBuf, DomainError> {
        // An unknown local collection must not silently disappear in a typed round trip.
        let original = self.read_json(revision)?;
        if original.get("localStorage").is_some() {
            return Err(invalid());
        }
        let meta = home.symlink_metadata().map_err(|_| invalid())?;
        if !meta.is_dir()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o022 != 0
            || home.canonicalize().ok().as_ref() != Some(&home.to_path_buf())
        {
            return Err(invalid());
        }
        let target = home.join("Netcatty-Electron-Export");
        if target.try_exists().map_err(|_| invalid())? {
            return Err(invalid());
        }
        let stage = home.join(format!(".netcatty-export-{}", Uuid::new_v4()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&stage)
            .map_err(|_| invalid())?;
        let result = (|| {
            write(&stage, payload)?;
            let _guard = self.write_lock()?;
            if Self::desktop_import_incomplete(&self.root_dir) || self
                .root_dir
                .join(health::RECEIPT)
                .try_exists()
                .map_err(|_| invalid())?
                || fs::read(self.vault_file_path()).map_err(|_| invalid())? != revision
            {
                return Err(invalid());
            }
            health::move_new(&stage, &target)?;
            File::open(home)
                .and_then(|f| f.sync_all())
                .map_err(|_| invalid())?;
            Ok(target)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(stage);
        }
        result
    }
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod export_tests;
