//! Private per-package storage. Preserve the existing JSON-of-JSON encoding,
//! but never keep an additional copy of the whole database in an idle worker.
use super::super::package::read_bounded;
use super::*;
use std::{collections::BTreeMap, fs, io::Write, path::Path};
use tempfile::NamedTempFile;

const FILE_LIMIT: u64 = 4 << 20;
const MAX_KEYS: usize = 4096;
const BAD: &str = "Invalid storage request";
const IO: &str = "Private storage unavailable";
type Outcome = std::result::Result<Option<Json>, &'static str>;

fn valid(s: &str, max: usize) -> bool {
    !s.contains('\0') && s.encode_utf16().count() <= max
}

// The QuickJS worker and background settings editors can touch the same
// profile. A single busy lock must not look like a missing saved value.
// Bound contention well below a worker slice, including during shutdown.
fn acquire(lock: &fs::File, stop: &CancellationToken) -> std::result::Result<(), &'static str> {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_millis(200);
    let mut pause = Duration::from_millis(1);
    while !stop.is_cancelled() {
        match lock.try_lock() {
            Ok(()) if !stop.is_cancelled() => return Ok(()),
            Err(fs::TryLockError::WouldBlock) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                std::thread::sleep(pause.min(remaining));
                pause = (pause * 2).min(Duration::from_millis(8));
            }
            _ => break,
        }
    }
    Err(IO)
}

pub(super) fn invoke(root: &Path, method: &str, args: &Json, stop: &CancellationToken) -> Outcome {
    invoke_checked(root, method, args, stop, None)
}

pub(super) const CONFLICT: &str = "Setting changed elsewhere";

pub(super) fn invoke_checked(
    root: &Path,
    method: &str,
    args: &Json,
    stop: &CancellationToken,
    expected: Option<(&Json, &Json)>,
) -> Outcome {
    let view = method.starts_with("views.");
    let listing = method == "storage.keys";
    let batch = method == "storage.compareAndSetMany";
    let key = if batch {
        String::new()
    } else if listing {
        match args.pointer("/0/prefix") {
            Some(value) => value.as_str().filter(|s| valid(s, 256)).ok_or(BAD)?.into(),
            None if args[0].is_null() || args[0].is_object() => String::new(),
            _ => return Err(BAD),
        }
    } else if view {
        let scope = args[1]
            .as_str()
            .filter(|s| !s.is_empty() && valid(s, 256))
            .ok_or(BAD)?;
        serde_json::to_string(&(&args[0], scope)).map_err(|_| BAD)?
    } else {
        args[0]
            .as_str()
            .filter(|s| !s.is_empty() && valid(s, 256))
            .ok_or(BAD)?
            .to_owned()
    };
    if stop.is_cancelled() {
        return Err(IO);
    }
    // Directories are provisioned by the host and never named by the plugin.
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
        return Err(IO);
    }
    let path = root.join(if method.starts_with("settings.") {
        "settings.json"
    } else if view {
        "view-state.json"
    } else {
        "storage.json"
    });
    // Each file is published by atomic replacement below. A reader opening
    // the published path sees a complete commit even while another writer
    // stages its update. Never read a temporary file or bypass the lock for
    // a conditional write: its comparison and publication must stay together.
    let _writer = if matches!(
        method,
        "storage.get" | "storage.keys" | "settings.get" | "views.getState"
    ) {
        None
    } else {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(root.join(".storage.lock"))
            .map_err(|_| IO)?;
        acquire(&lock, stop)?;
        Some(lock)
    };
    let mut values: BTreeMap<String, String> = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Ok(meta) if meta.is_file() => {
            serde_json::from_slice(&read_bounded(&path, FILE_LIMIT).map_err(|_| IO)?)
                .map_err(|_| IO)?
        }
        _ => return Err(IO),
    };
    if stop.is_cancelled() {
        return Err(IO);
    }
    // Compare the effective value under the same lock as the replacement.
    // An absent key reads as the manifest default, including after reset.
    if let Some((before, default)) = expected {
        if !matches!(method, "settings.update" | "settings.reset") {
            return Err(BAD);
        }
        let stored = values
            .get(&key)
            .map(|s| serde_json::from_str::<Json>(s).map_err(|_| IO))
            .transpose()?;
        if stored.as_ref().unwrap_or(default) != before {
            return Err(CONFLICT);
        }
    }
    match method {
        "storage.keys" => {
            return Ok(Some(Json::Array(
                values
                    .into_keys()
                    .filter(|s| s.starts_with(&key))
                    .map(Json::String)
                    .collect(),
            )));
        }
        "storage.get" | "settings.get" | "views.getState" => {
            return values
                .get(&key)
                .map(|s| serde_json::from_str(s).map_err(|_| IO))
                .transpose();
        }
        "storage.delete" | "settings.reset" => {
            if values.remove(&key).is_none() {
                return Ok(None);
            }
        }
        "storage.compareAndSetMany" => {
            // Omitted expected means absent. Omitted value is a check only.
            let [changes] = args.as_array().ok_or(BAD)?.as_slice() else {
                return Err(BAD);
            };
            let changes = changes.as_array().filter(|c| (1..=64).contains(&c.len())).ok_or(BAD)?;
            let mut seen = std::collections::BTreeSet::new();
            let mut writes = Vec::new();
            for change in changes {
                let fields = change.as_object().ok_or(BAD)?;
                if fields.keys().any(|k| !matches!(k.as_str(), "key" | "expected" | "value")) {
                    return Err(BAD);
                }
                let name = change["key"].as_str()
                    .filter(|s| !s.is_empty() && valid(s, 256)).ok_or(BAD)?;
                if !seen.insert(name) {
                    return Err(BAD);
                }
                if let Some(value) = fields.get("value") {
                    writes.push((name, value));
                }
            }
            if writes.is_empty() {
                return Err(BAD);
            }
            for change in changes {
                let current = values.get(change["key"].as_str().ok_or(BAD)?)
                    .map(|raw| serde_json::from_str::<Json>(raw).map_err(|_| IO))
                    .transpose()?;
                if current.as_ref() != change.get("expected") {
                    return Ok(Some(Json::Bool(false)));
                }
            }
            for (name, value) in writes {
                values.insert(name.to_owned(), value.to_string());
            }
        }
        "storage.setIfAbsent" => {
            let [_, next] = args.as_array().ok_or(BAD)?.as_slice() else {
                return Err(BAD);
            };
            if values.contains_key(&key) {
                return Ok(Some(Json::Bool(false)));
            }
            values.insert(key, next.to_string());
        }
        "storage.compareAndSet" => {
            // Compare a present JSON value and replace it under .storage.lock.
            // A missing key is distinct from an explicitly stored null.
            let [_, before, next] = args.as_array().ok_or(BAD)?.as_slice() else {
                return Err(BAD);
            };
            let current = values.get(&key)
                .map(|raw| serde_json::from_str::<Json>(raw).map_err(|_| IO))
                .transpose()?;
            if current.as_ref() != Some(before) {
                return Ok(Some(Json::Bool(false)));
            }
            values.insert(key, next.to_string());
        }
        "storage.set" | "settings.update" | "views.setState" => {
            let value = args.get(if view { 2 } else { 1 }).ok_or(BAD)?;
            values.insert(key, value.to_string());
        }
        _ => return Err(BAD),
    }
    let mut temp = NamedTempFile::new_in(root).map_err(|_| IO)?;
    serde_json::to_writer(&mut temp, &values).map_err(|_| IO)?;
    temp.flush().map_err(|_| IO)?;
    if values.len() > MAX_KEYS || temp.as_file().metadata().map_err(|_| IO)?.len() > FILE_LIMIT {
        return Err("Plugin storage quota exceeded");
    }
    if stop.is_cancelled() {
        return Err(IO);
    }
    temp.persist(path).map_err(|_| IO)?;
    Ok((batch || matches!(method, "storage.compareAndSet" | "storage.setIfAbsent")).then_some(Json::Bool(true)))
}

#[cfg(test)]
mod contention {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn hold(root: &Path) -> fs::File {
        let file = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join(".storage.lock"))
            .unwrap();
        file.try_lock().unwrap();
        file
    }

    #[test]
    fn readers_see_published_versions_while_a_writer_stages_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stop = CancellationToken::new();
        let call = |method, args: Json| invoke(root, method, &args, &stop).unwrap();
        call("storage.set", json!(["panel", "saved"]));
        call("settings.update", json!(["limit", 10]));
        call("views.setState", json!(["view", "scope", {"line": 5}]));
        let _writer = hold(root);
        let mut staged = NamedTempFile::new_in(root).unwrap();
        staged.write_all(br#"{"panel":"2","#).unwrap();
        assert_eq!(call("storage.get", json!(["panel"])), Some(json!("saved")));
        assert_eq!(call("storage.keys", json!([])), Some(json!(["panel"])));
        assert_eq!(call("settings.get", json!(["limit"])), Some(json!(10)));
        assert_eq!(
            call("views.getState", json!(["view", "scope"])),
            Some(json!({"line": 5}))
        );
        staged.write_all(br#""other":"true"}"#).unwrap();
        staged.persist(root.join("storage.json")).unwrap();
        assert_eq!(call("storage.get", json!(["panel"])), Some(json!(2)));
        assert_eq!(
            call("storage.keys", json!([])),
            Some(json!(["other", "panel"]))
        );
        stop.cancel();
        assert_eq!(
            invoke(root, "storage.get", &json!(["panel"]), &stop),
            Err(IO)
        );
    }

    #[test]
    fn malformed_published_snapshot_is_not_an_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stop = CancellationToken::new();
        let path = root.join("storage.json");
        fs::write(&path, b"{").unwrap();
        assert_eq!(
            invoke(root, "storage.get", &json!(["panel"]), &stop),
            Err(IO)
        );
        assert_eq!(invoke(root, "storage.keys", &json!([]), &stop), Err(IO));
        assert_eq!(
            invoke(root, "storage.set", &json!(["panel", 2]), &stop),
            Err(IO)
        );
        assert_eq!(fs::read(&path).unwrap(), b"{");
    }

    #[test]
    fn waiting_compare_and_set_sees_the_other_writers_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stop = CancellationToken::new();
        let lock = hold(root);
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(40));
                fs::write(root.join("storage.json"), br#"{"panel":"2","other":"42"}"#).unwrap();
                drop(lock);
            });
            let args = json!(["panel", 1, 3]);
            assert_eq!(
                invoke(root, "storage.compareAndSet", &args, &stop),
                Ok(Some(json!(false)))
            );
            writer.join().unwrap();
        });
        assert_eq!(
            invoke(root, "storage.get", &json!(["panel"]), &stop),
            Ok(Some(json!(2)))
        );
        assert_eq!(
            invoke(root, "storage.get", &json!(["other"]), &stop),
            Ok(Some(json!(42)))
        );
    }

    #[test]
    fn cancellation_and_long_contention_never_publish_a_late_write() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let lock = hold(root);
        let stop = CancellationToken::new();
        let write = || invoke(root, "storage.set", &json!(["panel", 1]), &stop);
        let start = Instant::now();
        assert_eq!(write(), Err(IO));
        assert!(start.elapsed() >= Duration::from_millis(180));
        assert!(start.elapsed() < Duration::from_secs(2));
        std::thread::scope(|scope| {
            let pending = scope.spawn(write);
            std::thread::sleep(Duration::from_millis(20));
            stop.cancel();
            drop(lock);
            assert_eq!(pending.join().unwrap(), Err(IO));
        });
        assert!(!root.join("storage.json").exists());
    }
}
