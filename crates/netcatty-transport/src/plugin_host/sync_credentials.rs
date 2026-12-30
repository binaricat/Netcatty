//! Sync is a host-managed writer to the existing plugin secret store. Until a
//! successful connect, replacements exist only in memory. Cancelling a future
//! or quitting mid-connect cannot invalidate the last saved reference.
use super::{
    package::invalid,
    qjs::secrets::{self, Record, Store},
    *,
};
use netcatty_domain::{
    models::is_plugin_cloud_provider_id,
    plugin_sync::{split_sync_configuration, valid_durable_reference, valid_sync_configuration},
    storage::Device,
};
use parking_lot::Mutex;
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        atomic::{AtomicU8, Ordering},
        Weak,
    },
};

type Outcome<T> = Result<T, TransportError>;
const UNAVAILABLE: &str = "Sync provider credential unavailable";

/// One temporary lease per plugin, owned by this host pool. Worker links hold
/// only the index, never the secrets or the stage handle.
#[derive(Default)]
pub(super) struct SyncPending(Mutex<HashMap<String, Weak<Pending>>>);

const IDLE: u8 = 0;
const RESERVED: u8 = 1;
const AUTHORIZED: u8 = 2;
const COMMITTING: u8 = 3;
struct Pending {
    root: PathBuf,
    device: Arc<Device>,
    plugin: String,
    provider: String,
    previous: BTreeMap<String, Option<String>>,
    records: BTreeMap<String, Record>,
    primary: Value,
    stop: CancellationToken,
    state: AtomicU8,
}

impl Pending {
    fn current(&self, store: &Store<'_>) -> bool {
        !self.stop.is_cancelled()
            && self
                .previous
                .iter()
                .all(|(k, id)| store.values.get(k).map(|r| &r.id) == id.as_ref())
    }

    fn open(&self) -> Outcome<Store<'_>> {
        let store =
            Store::open(&self.root, &self.plugin, &self.device, &self.stop).map_err(invalid)?;
        if !self.current(&store) {
            return Err(invalid(UNAVAILABLE));
        }
        Ok(store)
    }
}

impl SyncPending {
    fn get(&self, plugin: &str) -> Option<Arc<Pending>> {
        self.0
            .lock()
            .get(plugin)
            .and_then(Weak::upgrade)
            .filter(|p| !p.stop.is_cancelled())
    }

    pub(super) fn record(
        &self,
        plugin: &str,
        key: &str,
        store: &Store<'_>,
    ) -> Result<Option<Record>, &'static str> {
        let Some(p) = self.get(plugin) else {
            return Ok(None);
        };
        if p.state.load(Ordering::Acquire) != AUTHORIZED || !p.records.contains_key(key) {
            return Ok(None);
        }
        if !p.current(store) {
            return Err(UNAVAILABLE);
        }
        Ok(p.records.get(key).cloned())
    }

    fn insert(&self, p: &Arc<Pending>) -> Outcome<()> {
        let mut pending = self.0.lock();
        if pending
            .get(&p.plugin)
            .and_then(Weak::upgrade)
            .is_some_and(|v| !v.stop.is_cancelled())
        {
            return Err(invalid("Sync provider connection already pending"));
        }
        pending.insert(p.plugin.clone(), Arc::downgrade(p));
        Ok(())
    }

    fn remove(&self, p: &Arc<Pending>) {
        let mut pending = self.0.lock();
        if pending
            .get(&p.plugin)
            .is_some_and(|w| w.ptr_eq(&Arc::downgrade(p)))
        {
            pending.remove(&p.plugin);
        }
    }
}

/// Only the provider connect call can expose tentative records to the owning
/// plugin's authorized secret and lease requests. Revocation cannot be delayed
/// by a retained JS callback or a cloned worker link.
pub(super) struct SyncCredentialUse(Option<Weak<Pending>>);

impl SyncCredentialUse {
    /// Called only by the private invocation bridge after providers.invoke is approved.
    pub(super) fn authorize(&self) -> Outcome<()> {
        let Some(p) = &self.0 else {
            return Ok(());
        };
        let pending = p.upgrade().ok_or(TransportError::Cancelled)?;
        if pending.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        pending
            .state
            .compare_exchange(RESERVED, AUTHORIZED, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| invalid(UNAVAILABLE))?;
        Ok(())
    }
}
impl Drop for SyncCredentialUse {
    fn drop(&mut self) {
        if let Some(p) = self.0.as_ref().and_then(Weak::upgrade) {
            p.state.store(IDLE, Ordering::Release);
        }
    }
}

#[must_use = "dropping this value cancels the staged credential update"]
pub struct StagedSyncCredentials {
    pub configuration: Value,
    pub credential: Option<Value>,
    index: Arc<SyncPending>,
    pending: Option<Arc<Pending>>,
    stop: CancellationToken,
}

fn publication(saved: bool) -> Outcome<()> {
    if saved {
        Ok(())
    } else {
        Err(invalid("Sync connection could not be saved"))
    }
}

impl StagedSyncCredentials {
    /// Call off the UI thread. Re-read under the store lock to preserve
    /// unrelated secrets written while the provider was connecting.
    pub fn commit(self) -> Outcome<()> {
        self.commit_with(|| true)
    }

    /// Publish the reference and public metadata under the same store lock.
    /// The callback must not re-enter the plugin secret store.
    pub fn commit_with(self, publish: impl FnOnce() -> bool) -> Outcome<()> {
        if self.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let Some(p) = &self.pending else {
            return publication(publish());
        };
        if p.state
            .compare_exchange(IDLE, COMMITTING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
            || self.credential.as_ref() != Some(&p.primary)
        {
            return Err(invalid(UNAVAILABLE));
        }
        let mut store = p.open()?;
        if !p.records.is_empty() {
            store.values.extend(p.records.clone());
            return store.save_with(publish).map_err(invalid);
        }
        publication(publish())
    }

    pub fn rollback(self) -> Outcome<()> {
        drop(self);
        Ok(())
    }
}

impl Drop for StagedSyncCredentials {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(p) = &self.pending {
            self.index.remove(p);
        }
    }
}

fn owned_reference(store: &Store<'_>, provider: &str, reference: &Value) -> Outcome<String> {
    let key = reference["key"]
        .as_str()
        .ok_or_else(|| invalid(UNAVAILABLE))?;
    if !valid_durable_reference(reference)
        || reference["kind"] != "secret"
        || !store.values.get(key).is_some_and(|r| {
            r.sync_provider.as_deref() == Some(provider) && r.id == reference["id"]
        })
    {
        return Err(invalid(UNAVAILABLE));
    }
    Ok(key.to_owned())
}

impl DefaultPluginHostService {
    fn sync_credential_scope(&self, item: &HostProvider) -> Outcome<CancellationToken> {
        validate_plugin_id(&item.plugin_id)?;
        let stop = self
            .importer_invalidation(item)
            .ok_or(TransportError::Cancelled)?;
        // HostProvider's public fields can be edited. Re-derive identity and
        // schema from the live manifest. Never rely on a localized title.
        let mut matches = self
            .providers("sync", "en")?
            .into_iter()
            .filter(|v| v.provider_id == item.provider_id);
        let mut live = matches.next().ok_or_else(|| invalid(UNAVAILABLE))?;
        live.title.clone_from(&item.title);
        live.plugin_name.clone_from(&item.plugin_name);
        if matches.next().is_some() || &live != item || stop.is_cancelled() {
            return Err(invalid(UNAVAILABLE));
        }
        Ok(stop)
    }

    fn sync_secret_root(&self, plugin: &str, create: bool) -> Outcome<PathBuf> {
        validate_plugin_id(plugin)?;
        let data = self.plugins_root.join("data");
        if create {
            fs::create_dir_all(&data)?;
        }
        if fs::symlink_metadata(&data).is_ok_and(|m| !m.is_dir()) {
            return Err(invalid(UNAVAILABLE));
        }
        let root = data.join(plugin);
        if create {
            fs::create_dir_all(&root)?;
        }
        if fs::symlink_metadata(&root).is_ok_and(|m| !m.is_dir()) {
            return Err(invalid(UNAVAILABLE));
        }
        Ok(root)
    }

    pub fn stage_sync_credentials(
        &self,
        item: &HostProvider,
        configuration: Value,
        previous: Option<Value>,
    ) -> Outcome<StagedSyncCredentials> {
        let stop = self.sync_credential_scope(item)?;
        let schema = item.configuration_schema.as_ref();
        let (configuration, secrets) = split_sync_configuration(configuration, schema);
        if !valid_sync_configuration(&configuration, schema) {
            return Err(invalid("Invalid sync provider configuration"));
        }
        let mut staged = StagedSyncCredentials {
            configuration,
            credential: None,
            index: self.workers.sync_pending.clone(),
            pending: None,
            stop,
        };
        if secrets.is_empty() && previous.is_none() {
            return Ok(staged);
        }

        let plugin = &item.plugin_id;
        let provider = &item.provider_id;
        let device = self
            .workers
            .device
            .clone()
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        let root = self.sync_secret_root(plugin, !secrets.is_empty())?;
        let mut store = Store::open(&root, plugin, &device, &staged.stop).map_err(invalid)?;
        let mut before = BTreeMap::new();
        let mut records = BTreeMap::new();
        if secrets.is_empty() {
            let primary = previous.ok_or_else(|| invalid(UNAVAILABLE))?;
            let key = owned_reference(&store, provider, &primary)?;
            let id = store.values[&key].id.clone();
            before.insert(key, Some(id));
            staged.credential = Some(primary);
        } else {
            for (key, value) in secrets {
                let previous = store.values.get(&key);
                // Stable plugin keys may not trample another provider's records.
                if !secrets::valid_key(&key)
                    || previous
                        .is_some_and(|r| r.sync_provider.as_deref().is_some_and(|o| o != provider))
                {
                    return Err(invalid(UNAVAILABLE));
                }
                before.insert(key.clone(), previous.map(|r| r.id.clone()));
                let record = Record::new(&value, Some(provider.clone())).map_err(invalid)?;
                staged
                    .credential
                    .get_or_insert_with(|| record.reference(&key));
                store.values.insert(key.clone(), record.clone());
                records.insert(key, record);
            }
            // Check keychain access and aggregate quotas before contacting the provider.
            store.seal().map_err(invalid)?;
        }
        if staged.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let pending = Arc::new(Pending {
            root: root.clone(),
            device: device.clone(),
            plugin: plugin.clone(),
            provider: provider.clone(),
            primary: staged
                .credential
                .clone()
                .ok_or_else(|| invalid(UNAVAILABLE))?,
            stop: staged.stop.clone(),
            records,
            previous: before,
            state: AtomicU8::new(IDLE),
        });
        staged.index.insert(&pending)?;
        staged.pending = Some(pending);
        drop(store);
        Ok(staged)
    }

    pub(super) fn validate_sync_credential(
        &self,
        item: &HostProvider,
        reference: &Value,
    ) -> Outcome<SyncCredentialUse> {
        let stop = self.sync_credential_scope(item)?;
        if let Some(p) = self.workers.sync_pending.get(&item.plugin_id) {
            if p.provider != item.provider_id || &p.primary != reference {
                return Err(invalid(UNAVAILABLE));
            }
            let _store = p.open()?;
            if p.state
                .compare_exchange(IDLE, RESERVED, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return Err(invalid(UNAVAILABLE));
            }
            return Ok(SyncCredentialUse(Some(Arc::downgrade(&p))));
        }
        let device = self
            .workers
            .device
            .as_deref()
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        let root = self.sync_secret_root(&item.plugin_id, false)?;
        let store = Store::open(&root, &item.plugin_id, device, &stop).map_err(invalid)?;
        owned_reference(&store, &item.provider_id, reference)?;
        Ok(SyncCredentialUse(None))
    }

    pub fn clear_sync_credentials(&self, item: &HostProvider) -> Outcome<()> {
        if item.kind != "sync" {
            return Err(invalid(UNAVAILABLE));
        }
        self.clear_sync_credentials_with(&item.plugin_id, &item.provider_id, || true)
    }

    /// Uninstall can retain private data. Only inspect possible owner prefixes,
    /// and delete only records whose encrypted binding matches this provider.
    pub fn clear_sync_credentials_for_provider(&self, provider: &str) -> Outcome<()> {
        if !is_plugin_cloud_provider_id(provider) {
            return Err(invalid(UNAVAILABLE));
        }
        for (offset, _) in provider.match_indices('.') {
            let plugin = &provider[..offset];
            if validate_plugin_id(plugin).is_ok() && placement::owned(plugin, provider) {
                self.clear_sync_credentials_with(plugin, provider, || true)?;
            }
        }
        Ok(())
    }

    /// The saved owner remains authoritative when the plugin is disabled
    /// or uninstalled. Roll back the exact prior ciphertext if logout fails.
    pub fn clear_sync_credentials_with(
        &self,
        plugin: &str,
        provider: &str,
        publish: impl FnOnce() -> bool,
    ) -> Outcome<()> {
        if !placement::owned(plugin, provider) || !is_plugin_cloud_provider_id(provider) {
            return Err(invalid(UNAVAILABLE));
        }
        let root = self.sync_secret_root(plugin, false)?;
        if let Some(p) = self
            .workers
            .sync_pending
            .get(plugin)
            .filter(|p| p.provider == provider)
        {
            p.stop.cancel();
            self.workers.sync_pending.remove(&p);
        }
        if !root.join("secrets.json").try_exists()? {
            return publication(publish());
        }
        let device = self
            .workers
            .device
            .as_deref()
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        let stop = CancellationToken::new();
        let mut store = Store::open(&root, plugin, device, &stop).map_err(invalid)?;
        let before = store.values.len();
        store
            .values
            .retain(|_, r| r.sync_provider.as_deref() != Some(provider));
        if store.values.len() != before {
            return store.save_with(publish).map_err(invalid);
        }
        publication(publish())
    }
}

#[cfg(test)]
mod tests;
