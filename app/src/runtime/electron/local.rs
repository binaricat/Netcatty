//! Read only the installed Netcatty origin from a stable, memory-only copy.
//! Opening the user's DB directly would create a lock, log and manifest.
use super::*;
use netcatty_domain::storage::electron::{AI, COLLECTIONS, HISTORY, PREFERENCES};
use std::{collections::BTreeMap, io::Read, time::SystemTime};

fn files(root: &Path) -> Result<BTreeMap<String, (u64, SystemTime)>> {
    let mut files = BTreeMap::new();
    let mut total = 0u64;
    for entry in fs::read_dir(root).map_err(|_| Error::Source)? {
        let entry = entry.map_err(|_| Error::Source)?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let numbered = name
            .split_once('.')
            .is_some_and(|(n, s)| matches!(s, "ldb" | "log" | "sst") && n.parse::<u64>().is_ok());
        if name != "CURRENT"
            && !numbered
            && !name
                .strip_prefix("MANIFEST-")
                .is_some_and(|n| n.parse::<u64>().is_ok())
        {
            continue;
        }
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            return Err(Error::Source);
        }
        let meta = entry.metadata().map_err(|_| Error::Source)?;
        total = total.saturating_add(meta.len());
        if total > 128 * 1024 * 1024 || files.len() >= 2048 {
            return Err(Error::Source);
        }
        files.insert(
            name,
            (meta.len(), meta.modified().map_err(|_| Error::Source)?),
        );
    }
    if !files.contains_key("CURRENT") {
        return Err(Error::Source);
    }
    Ok(files)
}

pub(super) fn decode(raw: &[u8]) -> Result<String> {
    match raw.split_first() {
        Some((1, data)) => Ok(data.iter().copied().map(char::from).collect()),
        Some((0, data)) if data.len() % 2 == 0 => char::decode_utf16(
            data.chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]])),
        )
        .collect::<std::result::Result<String, _>>()
        .map_err(|_| Error::Source),
        _ => Err(Error::Source),
    }
}

pub(super) fn open(root: &Path, mut options: rusty_leveldb::Options) -> Result<rusty_leveldb::DB> {
    let path = root.join("Local Storage/leveldb");
    let files_before = files(&path)?;
    options.create_if_missing = false;
    options.paranoid_checks = true;
    let db_path = Path::new("old");
    options.env.mkdir(db_path).map_err(|_| Error::Source)?;
    for (name, (size, _)) in &files_before {
        let mut from = fs::File::open(path.join(name))
            .map_err(|_| Error::Source)?
            .take(*size + 1);
        let mut to = options
            .env
            .open_writable_file(&db_path.join(name))
            .map_err(|_| Error::Source)?;
        if std::io::copy(&mut from, &mut to).map_err(|_| Error::Source)? != *size {
            return Err(Error::Source);
        }
    }
    if files(&path)? != files_before {
        return Err(Error::Source);
    }
    rusty_leveldb::DB::open(db_path, options).map_err(|_| Error::Source)
}

fn read(root: &Path) -> Result<Value> {
    let mut db = open(root, rusty_leveldb::in_memory())?;
    let snap = db.get_snapshot();
    let mut get = |name: &str| -> Result<Option<String>> {
        let key = format!("_app://netcatty\0\x01{name}");
        db.get_at(&snap, key.as_bytes())
            .map_err(|_| Error::Source)?
            .map(|raw| decode(&raw))
            .transpose()
    };
    let mut doc = json!({"payload":{}});
    for (keys, dest) in [(COLLECTIONS, "payload"), (HISTORY, "")] {
        for &(name, field) in keys {
            if let Some(raw) = get(name)? {
                let v: Value = serde_json::from_str(&raw).map_err(|_| Error::Source)?;
                if !v.is_array() {
                    return Err(Error::Source);
                }
                if dest.is_empty() {
                    doc[field] = v;
                } else {
                    doc[dest][field] = v;
                }
            }
        }
    }
    for &(name, field) in PREFERENCES {
        if let Some(raw) = get(name)? {
            doc["payload"]["settings"][field] = match field {
                "terminalSettings"
                | "customKeyBindings"
                | "terminalFontSize"
                | "followAppTerminalTheme" => {
                    serde_json::from_str(&raw).map_err(|_| Error::Source)?
                }
                _ => serde_json::from_str::<String>(&raw).unwrap_or(raw).into(),
            };
        }
    }
    for &(name, field) in AI {
        if let Some(raw) = get(name)? {
            doc["payload"]["settings"]["ai"][field] =
                serde_json::from_str(&raw).map_err(|_| Error::Source)?;
        }
    }
    if let Some(rows) = crate::runtime::vault_runtime::chat_mirror::latest(root) {
        doc["payload"]["aiSessions"] = Value::Array(rows);
    }
    Ok(doc)
}

pub(super) fn directory(root: &Path) -> Result<Option<DesktopProfile>> {
    let lock_path = root.join("app-lock-settings.json");
    let lock = match fs::read(&lock_path) {
        Ok(bytes) if bytes.len() < 8192 => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        _ => return Err(Error::Source),
    };
    let mut old_lock = None;
    if let Some(raw) = &lock {
        let record: Value = serde_json::from_slice(raw).map_err(|_| Error::Source)?;
        if record["enabled"].as_bool().ok_or(Error::Source)? {
            let verifier: AppLockVerifier =
                serde_json::from_value(record["passwordVerifier"].clone())
                    .map_err(|_| Error::Source)?;
            if !verifier.valid() {
                return Err(Error::Source);
            }
            old_lock = Some((verifier, timeout(&record)));
        }
    }
    let doc = std::panic::catch_unwind(|| read(root)).map_err(|_| Error::Source)??;
    if fs::read(&lock_path).ok() != lock {
        return Err(Error::Source);
    }
    checked(doc, old_lock)
}
