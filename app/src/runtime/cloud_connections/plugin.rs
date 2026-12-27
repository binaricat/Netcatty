//! Only a verified contribution of the original owner may reopen saved settings.
use super::SyncProviderCredentials;
use crate::runtime::{plugin_host_views, sync_runtime::SyncProviderConfig};
use netcatty_transport::{
    plugin_host::{DefaultPluginHostService, HostProvider},
    sync::PluginSyncProvider,
};
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, Weak},
};

pub(crate) type Host = Weak<DefaultPluginHostService>;

pub(crate) fn for_profile(root: &Path, cx: &crate::gpui::App) -> Host {
    let Some(host) = plugin_host_views::command_service(cx) else {
        return Host::new();
    };
    if plugin_host_views::controller(Some(root), cx)
        .is_some_and(|controller| Arc::ptr_eq(&host, &controller.plugin_host_service()))
    {
        Arc::downgrade(&host)
    } else {
        Host::new()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedPluginConnection {
    pub owner: String,
    pub account_id: String,
    pub provider_id: String,
    pub configuration: Value,
    pub credential: Option<Value>,
}

#[derive(Clone)]
pub struct PluginTarget {
    host: Host,
    item: HostProvider,
    saved: SavedPluginConnection,
}

impl std::fmt::Debug for PluginTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PluginTarget")
            .field(&self.item.provider_id)
            .finish()
    }
}

pub(crate) const UNAVAILABLE: &str =
    "Sync provider unavailable. Enable the original plugin and check its permissions.";

pub(crate) fn config(
    host: &Host,
    item: Option<&HostProvider>,
    id: &str,
    credentials: &SyncProviderCredentials,
) -> Result<SyncProviderConfig, String> {
    if !netcatty_domain::models::is_plugin_cloud_provider_id(id) {
        if credentials.plugin.is_some() {
            return Err(UNAVAILABLE.into());
        }
        return super::build_sync_provider_config(id, credentials);
    }
    let saved = credentials.plugin.as_ref().ok_or(UNAVAILABLE)?;
    let service = host.upgrade().ok_or(UNAVAILABLE)?;
    let item = item
        .filter(|item| {
            item.kind == "sync"
                && item.provider_id == id
                && saved.provider_id == id
                && saved.owner == item.plugin_id
                && service.importer_current(item)
        })
        .ok_or(UNAVAILABLE)?;
    Ok(SyncProviderConfig::Plugin(PluginTarget {
        host: host.clone(),
        item: item.clone(),
        saved: saved.clone(),
    }))
}

impl PluginTarget {
    pub(crate) fn build(&self) -> Result<PluginSyncProvider, netcatty_domain::DomainError> {
        let host = self
            .host
            .upgrade()
            .ok_or_else(|| netcatty_domain::DomainError::SyncBlocked(UNAVAILABLE.into()))?;
        PluginSyncProvider::new(
            host,
            self.item.clone(),
            self.saved.configuration.clone(),
            self.saved.credential.clone(),
        )
        .map(|provider| provider.with_expected_account(self.saved.account_id.clone()))
        .map_err(|_| netcatty_domain::DomainError::SyncBlocked(UNAVAILABLE.into()))
    }
}

use crate::runtime::cloud_connections::{self, Connection, SettingsRuntime, VaultRuntime};
use crate::runtime::sync_runtime::SyncRuntime;

pub(crate) const FAILED: &str =
    "Could not connect. Check the configuration and plugin permissions.";
pub(crate) const SAVE_FAILED: &str = "Could not save the sync connection.";

// Hold the shared per-profile synchronization lock across verify and publication.
// No plugin code runs under a disk lock or on the window thread.
pub(crate) struct Operation {
    pub(crate) committing: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) missing_slot: Option<String>,
    pub(crate) host: Arc<DefaultPluginHostService>,
    pub(crate) id: String,
    pub(crate) item: Option<HostProvider>,
    pub(crate) previous: Option<SavedPluginConnection>,
    pub(crate) vault: VaultRuntime,
    pub(crate) lock: tokio::sync::OwnedMutexGuard<SyncRuntime>,
}
type Applied = (
    SettingsRuntime,
    Option<(SyncProviderCredentials, Option<String>)>,
);

impl Operation {
    pub(crate) async fn run(
        mut self,
        configuration: Option<Value>,
    ) -> Result<Applied, &'static str> {
        let Some(value) = configuration else {
            // Do not ask a plugin to disconnect an account replaced in another
            // window. Removal rechecks the binding after the asynchronous call.
            if self.missing_slot.is_none() {
                self = tokio::task::spawn_blocking(move || self.current().map(|_| self))
                    .await
                    .map_err(|_| SAVE_FAILED)??;
            }
            if let (Some(item), Some(saved)) = (&self.item, &self.previous) {
                if item.plugin_id == saved.owner && item.provider_id == saved.provider_id {
                    if let Ok(provider) = PluginSyncProvider::new(
                        self.host.clone(),
                        item.clone(),
                        saved.configuration.clone(),
                        saved.credential.clone(),
                    ) {
                        let _ = provider.disconnect().await;
                    }
                }
            }
            return tokio::task::spawn_blocking(move || self.remove())
                .await
                .map_err(|_| SAVE_FAILED)?;
        };
        let item = self.item.clone().ok_or(UNAVAILABLE)?;
        let prior = self.previous.as_ref().and_then(|s| s.credential.clone());
        let source = self.host.clone();
        let entry = item.clone();
        let staged = tokio::task::spawn_blocking(move || {
            source.stage_sync_credentials(&entry, value, prior)
        })
        .await
        .map_err(|_| FAILED)?
        .map_err(|_| "Check the configuration and secret permissions.")?;
        let provider = PluginSyncProvider::new(
            self.host.clone(),
            item.clone(),
            staged.configuration.clone(),
            staged.credential.clone(),
        )
        .map_err(|_| FAILED)?;
        let account = provider.connect().await.map_err(|_| FAILED)?;
        let account_id = account["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or(FAILED)?
            .to_owned();
        let label = ["name", "email", "id"]
            .into_iter()
            .filter_map(|k| account[k].as_str())
            .find(|s| !s.trim().is_empty())
            .map(|v| {
                v.chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect::<String>()
            });
        let saved = SavedPluginConnection {
            owner: item.plugin_id.clone(),
            provider_id: self.id.clone(),
            account_id,
            configuration: staged.configuration.clone(),
            credential: staged.credential.clone(),
        };
        tokio::task::spawn_blocking(move || {
            if self
                .committing
                .swap(true, std::sync::atomic::Ordering::AcqRel)
            {
                return Err(FAILED);
            }
            let (mut settings, old) = self.current()?;
            if !self.host.importer_current(&item) {
                return Err(UNAVAILABLE);
            }
            let same = self.previous.as_ref() == Some(&saved);
            let same_destination = self.previous.as_ref().is_some_and(|before| {
                before.owner == saved.owner
                    && before.provider_id == saved.provider_id
                    && before.account_id == saved.account_id
                    && before.configuration == saved.configuration
            });
            let creds = SyncProviderCredentials {
                plugin: Some(saved),
                ..Default::default()
            };
            let display = Connection {
                name: item.title,
                account: label.clone(),
                last_version: old.as_ref().filter(|_| same).and_then(|c| c.last_version),
                last_sync_ms: old.as_ref().filter(|_| same).and_then(|c| c.last_sync_ms),
                ..Default::default()
            };
            staged
                .commit_with(|| {
                    self.lock
                        .publish_plugin_binding(&self.id, same, same_destination, || {
                            cloud_connections::publish_plugin(
                                &mut settings,
                                &self.vault,
                                &self.id,
                                old.as_ref().map(|c| c.credential_slot.as_str()),
                                Some((&creds, display)),
                            )
                        })
                        .is_ok()
                })
                .map_err(|_| SAVE_FAILED)?;
            Ok((settings, Some((creds, label))))
        })
        .await
        .map_err(|_| SAVE_FAILED)?
    }

    fn current(&self) -> Result<(SettingsRuntime, Option<Connection>), &'static str> {
        let settings =
            SettingsRuntime::open_in_dir(self.vault.root_dir().into()).map_err(|_| SAVE_FAILED)?;
        let old = cloud_connections::list(&settings).remove(&self.id);
        // Background sync rotates the slot even when the binding is unchanged.
        // Compare the saved binding, then publish against the latest exact slot.
        let stored = old
            .as_ref()
            .map(|display| {
                self.vault
                    .cloud_credentials::<SyncProviderCredentials>(&display.credential_slot)
            })
            .transpose()
            .map_err(|_| SAVE_FAILED)?
            .flatten()
            .and_then(|creds| creds.plugin);
        if stored != self.previous || old.is_some() != stored.is_some() {
            return Err("Connection changed. Reopen settings.");
        }
        Ok((settings, old))
    }

    fn remove(mut self) -> Result<Applied, &'static str> {
        if self
            .committing
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(FAILED);
        }
        if let Some(slot) = self.missing_slot.take() {
            let mut settings = SettingsRuntime::open_in_dir(self.vault.root_dir().into())
                .map_err(|_| SAVE_FAILED)?;
            if cloud_connections::list(&settings)
                .get(&self.id)
                .is_none_or(|c| c.credential_slot != slot)
                || self
                    .vault
                    .cloud_credentials::<SyncProviderCredentials>(&slot)
                    .map_err(|_| SAVE_FAILED)?
                    .is_some()
            {
                return Err(UNAVAILABLE);
            }
            // A missing encrypted record cannot prove ownership. Do not call a
            // replacement plugin or grant access while forgetting the stale slot.
            self.host
                .clear_sync_credentials_for_provider(&self.id)
                .map_err(|_| SAVE_FAILED)?;
            self.lock
                .publish_plugin_binding(&self.id, false, false, || {
                    cloud_connections::publish_plugin(
                        &mut settings,
                        &self.vault,
                        &self.id,
                        Some(&slot),
                        None,
                    )
                })
                .map_err(|_| SAVE_FAILED)?;
            return Ok((settings, None));
        }
        let (mut settings, old) = self.current()?;
        let slot = old.ok_or(UNAVAILABLE)?.credential_slot;
        let saved = self
            .previous
            .as_ref()
            .filter(|s| s.provider_id == self.id)
            .ok_or(UNAVAILABLE)?;
        self.host
            .clear_sync_credentials_with(&saved.owner, &self.id, || {
                self.lock
                    .publish_plugin_binding(&self.id, false, false, || {
                        cloud_connections::publish_plugin(
                            &mut settings,
                            &self.vault,
                            &self.id,
                            Some(&slot),
                            None,
                        )
                    })
                    .is_ok()
            })
            .map_err(|_| "Could not remove this connection and its secrets.")?;
        Ok((settings, None))
    }
}
