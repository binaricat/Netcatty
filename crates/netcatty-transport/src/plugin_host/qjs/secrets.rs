//! Keep the authenticated ciphertext with the plugin's private data so that
//! uninstalling with data removal also removes its secrets.
use super::super::{package::read_bounded, sync_credentials};
use super::*;
use netcatty_domain::storage::Device;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path};
use tempfile::NamedTempFile;
use zeroize::{Zeroize, Zeroizing};

const FILE_LIMIT: usize = 1 << 20;
const MAX_KEYS: usize = 512;
const MAX_SECRET_BYTES: usize = 65_536;
const BAD: &str = "Invalid secret request";
const IO: &str = "Plugin secrets unavailable";
type StoreResult<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::plugin_host) struct Record {
    pub(in crate::plugin_host) id: String,
    value: String,
    // Only the host can bind a provider. This field stays inside the encrypted
    // envelope and is not included in a plugin's reference or secret payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::plugin_host) sync_provider: Option<String>,
}

impl Record {
    pub(in crate::plugin_host) fn new(
        value: &str,
        sync_provider: Option<String>,
    ) -> StoreResult<Self> {
        if value.len() > MAX_SECRET_BYTES {
            return Err(BAD);
        }
        Ok(Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            value: value.to_owned(),
            sync_provider,
        })
    }

    pub(in crate::plugin_host) fn reference(&self, key: &str) -> Json {
        json!({ "kind": "secret", "id": self.id, "key": key })
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}

pub(in crate::plugin_host) fn valid_key(s: &str) -> bool {
    !s.is_empty() && !s.contains('\0') && s.encode_utf16().count() <= 256
}

/// One short read/modify/write transaction for a single plugin. Never hold
/// this lock across a provider invocation (which can itself request a lease).
pub(in crate::plugin_host) struct Store<'a> {
    root: &'a Path,
    owner: String,
    device: &'a Device,
    stop: &'a CancellationToken,
    pub(in crate::plugin_host) values: BTreeMap<String, Record>,
    _lock: fs::File,
}

impl<'a> Store<'a> {
    pub(in crate::plugin_host) fn open(
        root: &'a Path,
        plugin: &str,
        device: &'a Device,
        stop: &'a CancellationToken,
    ) -> StoreResult<Self> {
        if stop.is_cancelled()
            || plugin.is_empty()
            || !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir())
        {
            return Err(IO);
        }
        let path = root.join("secrets.json");
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(root.join(".secrets.lock"))
            .map_err(|_| IO)?;
        lock.try_lock().map_err(|_| IO)?;

        let owner = format!("plugin-secrets/{plugin}");
        let values = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Ok(meta) if meta.is_file() => {
                // Allow for the device envelope and base64 expansion on disk.
                let bytes = read_bounded(&path, 2 * FILE_LIMIT as u64).map_err(|_| IO)?;
                let sealed: &str = serde_json::from_slice(&bytes).map_err(|_| IO)?;
                let clear = device.reveal_private_data(&owner, sealed).map_err(|_| IO)?;
                serde_json::from_slice(&clear).map_err(|_| IO)?
            }
            _ => return Err(IO),
        };
        // The system keychain may have shown a prompt while the worker was revoked.
        if stop.is_cancelled() {
            return Err(IO);
        }
        Ok(Self {
            root,
            owner,
            device,
            stop,
            values,
            _lock: lock,
        })
    }

    pub(in crate::plugin_host) fn seal(&self) -> StoreResult<String> {
        let clear = Zeroizing::new(serde_json::to_vec(&self.values).map_err(|_| IO)?);
        if self.values.len() > MAX_KEYS || clear.len() > FILE_LIMIT {
            return Err("Plugin secrets quota exceeded");
        }
        self.device
            .protect_private_data(&self.owner, &clear)
            .map_err(|_| IO)
    }

    /// Keep an exact copy of the old ciphertext until metadata publication
    /// succeeds. Restoration must work even if keychain access is revoked.
    pub(in crate::plugin_host) fn save_with(
        &self,
        publish: impl FnOnce() -> bool,
    ) -> StoreResult<()> {
        let path = self.root.join("secrets.json");
        let backup = if path.try_exists().map_err(|_| IO)? {
            let mut file = NamedTempFile::new_in(self.root).map_err(|_| IO)?;
            let bytes = read_bounded(&path, 2 * FILE_LIMIT as u64).map_err(|_| IO)?;
            file.write_all(&bytes).map_err(|_| IO)?;
            file.flush().map_err(|_| IO)?;
            Some(file)
        } else {
            None
        };
        self.save()?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            !self.stop.is_cancelled() && publish()
        }));
        if matches!(result, Ok(true)) {
            return Ok(());
        }
        match backup {
            Some(file) => {
                file.persist(path).map_err(|_| IO)?;
            }
            None if path.try_exists().map_err(|_| IO)? => fs::remove_file(path).map_err(|_| IO)?,
            None => {}
        }
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        Err("Sync connection could not be saved")
    }

    pub(in crate::plugin_host) fn save(&self) -> StoreResult<()> {
        if self.stop.is_cancelled() {
            return Err(IO);
        }
        let path = self.root.join("secrets.json");
        if self.values.is_empty() {
            return fs::remove_file(path).map_err(|_| IO);
        }
        let sealed = self.seal()?;
        let mut temp = NamedTempFile::new_in(self.root).map_err(|_| IO)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| IO)?;
        }
        serde_json::to_writer(&mut temp, &sealed).map_err(|_| IO)?;
        temp.flush().map_err(|_| IO)?;
        if self.stop.is_cancelled() {
            return Err(IO);
        }
        temp.persist(path).map_err(|_| IO)?;
        Ok(())
    }
}

pub(super) fn invoke(
    root: &Path,
    plugin: &str,
    device: Option<&Device>,
    method: &str,
    args: &Json,
    stop: &CancellationToken,
) -> rpc::Outcome {
    invoke_pending(None, root, plugin, device, method, args, stop)
}

pub(in crate::plugin_host) fn invoke_pending(
    pending: Option<&sync_credentials::SyncPending>,
    root: &Path,
    plugin: &str,
    device: Option<&Device>,
    method: &str,
    args: &Json,
    stop: &CancellationToken,
) -> rpc::Outcome {
    let key = args[0].as_str().filter(|s| valid_key(s)).ok_or(BAD)?;
    let device = device.ok_or(IO)?;
    let mut store = Store::open(root, plugin, device, stop)?;
    let staged = pending
        .map(|p| p.record(plugin, key, &store))
        .transpose()?
        .flatten();
    let values = &mut store.values;
    if let Some(staged) = staged {
        if matches!(method, "secrets.delete" | "secrets.set" | "secrets.setIfAbsent") {
            return Err(IO);
        }
        // Never persist a temporary value as a side effect of an unrelated write.
        values.insert(key.to_owned(), staged);
    }
    apply_request(store, key, method, args)
}

// Host preferences only. The revision is a rotating record ID, never the
// password. Compare and commit under the same per-plugin store lock.
pub(super) fn change_setting(
    root: &Path,
    plugin: &str,
    device: Option<&Device>,
    method: &str,
    args: &Json,
    stop: &CancellationToken,
    expected: &Json,
) -> rpc::Outcome {
    if !matches!(method, "secrets.set" | "secrets.delete") {
        return Err(BAD);
    }
    let key = args[0].as_str().filter(|s| valid_key(s)).ok_or(BAD)?;
    let store = Store::open(root, plugin, device.ok_or(IO)?, stop)?;
    let current = store.values.get(key).map(|r| r.id.as_str());
    if expected != &json!(current) {
        return Err(storage::CONFLICT);
    }
    apply_request(store, key, method, args)
}

fn apply_request(mut store: Store<'_>, key: &str, method: &str, args: &Json) -> rpc::Outcome {
    let values = &mut store.values;
    let reply = match method {
        "resolveReference" => {
            let record = values.get(key).filter(|r| r.id == args[1]).ok_or(BAD)?;
            return Ok(Some(Json::String(record.value.clone())));
        }
        "secrets.get" => return Ok(values.get(key).map(|record| record.reference(key))),
        "secrets.getPlaintext" | "secrets.readOwn" => {
            return Ok(values
                .get(key)
                .map(|record| Json::String(record.value.clone())));
        }
        "secrets.delete" => {
            if values.remove(key).is_none() {
                return Ok(None);
            }
            None
        }
        "secrets.setIfAbsent" => {
            // Never replace a secret created while the caller was waiting for approval.
            let [_, value] = args.as_array().ok_or(BAD)?.as_slice() else {
                return Err(BAD);
            };
            let record = Record::new(value.as_str().ok_or(BAD)?, None)?;
            if values.contains_key(key) {
                return Ok(Some(Json::Bool(false)));
            }
            values.insert(key.to_owned(), record);
            Some(Json::Bool(true))
        }
        "secrets.set" => {
            let owner = values.get(key).and_then(|r| r.sync_provider.clone());
            let record = Record::new(args[1].as_str().ok_or(BAD)?, owner)?;
            let reference = record.reference(key);
            values.insert(key.to_owned(), record);
            Some(reference)
        }
        _ => return Err(BAD),
    };
    store.save()?;
    Ok(reply)
}

#[cfg(test)]
mod tests;
