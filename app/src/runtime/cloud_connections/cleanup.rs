//! Plugin connect/disconnect publishes while the host still owns a rollback
//! guard. Only a failure *before* the settings write may trip that guard.
//! Obsolete vault slots are journaled alongside the change, never as secrets.
use super::{Connection, SettingsRuntime, SyncProviderCredentials, VaultRuntime, KEY};
use netcatty_domain::{
    models::{is_plugin_cloud_provider_id, SettingsDiskEnvelope},
    DomainError,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const RETIRED: &str = "retiredPluginCloudCredentialSlots";
type Slots = BTreeSet<String>;
type Connections = BTreeMap<String, Connection>;

fn storage(error: serde_json::Error) -> DomainError {
    DomainError::Storage(error.to_string())
}

fn read<T: serde::de::DeserializeOwned + Default>(
    disk: &SettingsDiskEnvelope,
    name: &str,
) -> Result<T, DomainError> {
    disk.local_ui
        .get(name)
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(|v| v.unwrap_or_default())
        .map_err(storage)
}

fn set_retired(disk: &mut SettingsDiskEnvelope, slots: &Slots) -> Result<(), DomainError> {
    if slots.is_empty() {
        disk.local_ui.remove(RETIRED);
    } else {
        disk.local_ui.insert(
            RETIRED.into(),
            serde_json::to_value(slots).map_err(storage)?,
        );
    }
    Ok(())
}

fn owner(slot: &str) -> Option<&str> {
    let (id, suffix) = slot.split_once('/')?;
    let uuid = Uuid::parse_str(suffix).ok()?;
    (is_plugin_cloud_provider_id(id) && uuid.get_version_num() == 4 && uuid.to_string() == suffix)
        .then_some(id)
}

/// Retry after each plugin publication, including disconnects. Re-read all
/// live slots under the settings lock. Never follow an arbitrary key from
/// editable preferences, or delete a slot another connection still uses.
fn retry(settings: &mut SettingsRuntime, remove: impl Fn(&str) -> Result<(), DomainError>) {
    let _ = settings.try_update_envelope(|disk| {
        let connections = read::<Connections>(disk, KEY)?;
        let mut retired = read::<Slots>(disk, RETIRED)?;
        retired.retain(|slot| {
            owner(slot).is_some()
                && !connections.values().any(|c| &c.credential_slot == slot)
                && remove(slot).is_err()
        });
        set_retired(disk, &retired)
    });
}

// A second settings window or a refresh may have replaced the connection
// while the user was deciding. Compare and remove under the same file lock.
pub(super) fn remove_builtin(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    id: &str,
    expected: Option<&str>,
) -> Result<(), DomainError> {
    settings.try_update_envelope(|disk| {
        let mut connections: Connections = read(disk, KEY)?;
        if connections.get(id).map(|c| c.credential_slot.as_str()) != expected {
            return Err(DomainError::SyncBlocked(
                "The cloud connection changed. Reopen settings.".into(),
            ));
        }
        connections.remove(id);
        disk.local_ui.insert(
            KEY.into(),
            serde_json::to_value(connections).map_err(storage)?,
        );
        Ok(())
    })?;
    if let Some(slot) = expected {
        vault.remove_cloud_credentials(slot)?;
    }
    Ok(())
}

pub(crate) fn publish_plugin(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    id: &str,
    expected: Option<&str>,
    new: Option<(&SyncProviderCredentials, Connection)>,
) -> Result<(), DomainError> {
    if new.as_ref().is_some_and(|(credentials, _)| {
        credentials.plugin.as_ref().is_none_or(|p| {
            p.provider_id != id
                || p.owner.is_empty()
                || !id
                    .strip_prefix(&p.owner)
                    .is_some_and(|s| s.starts_with('.') && s.len() > 1)
        })
    }) {
        return Err(DomainError::Validation(
            "Mismatched plugin connection.".into(),
        ));
    }
    publish(settings, vault, id, expected, new)
}

pub(super) fn publish<T: Serialize>(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    id: &str,
    expected: Option<&str>,
    new: Option<(&T, Connection)>,
) -> Result<(), DomainError> {
    if settings.root_dir() != vault.root_dir() {
        return Err(DomainError::Validation("Mismatched sync profile.".into()));
    }
    publish_using(
        settings,
        id,
        expected,
        new,
        |slot, credentials| vault.store_cloud_credentials(slot, credentials),
        |slot| vault.remove_cloud_credentials(slot),
    )
}

fn publish_using<T>(
    settings: &mut SettingsRuntime,
    id: &str,
    expected: Option<&str>,
    new: Option<(&T, Connection)>,
    store: impl FnOnce(&str, &T) -> Result<(), DomainError>,
    remove: impl Fn(&str) -> Result<(), DomainError>,
) -> Result<(), DomainError> {
    if !is_plugin_cloud_provider_id(id) || expected.is_some_and(|s| owner(s) != Some(id)) {
        return Err(DomainError::Validation(
            "Invalid plugin credential slot.".into(),
        ));
    }
    let slot = format!("{id}/{}", Uuid::new_v4());
    let mut attempted = false;
    let mut pending = false;
    let result = settings.try_update_envelope(|disk| {
        // Decode the target only. Preserve other providers' display data,
        // including fields owned by newer clients.
        let mut connections = read::<BTreeMap<String, serde_json::Value>>(disk, KEY)?;
        let old: Option<Connection> = connections
            .remove(id)
            .map(serde_json::from_value)
            .transpose()
            .map_err(storage)?;
        let mut retired = read::<Slots>(disk, RETIRED)?;
        // None explicitly requires an absent entry, including for first connect.
        if old.as_ref().map(|c| c.credential_slot.as_str()) != expected {
            return Err(DomainError::SyncBlocked(
                "The cloud connection changed during synchronization.".into(),
            ));
        }
        if let Some(old) = old {
            retired.insert(old.credential_slot);
        }
        if let Some((credentials, mut connection)) = new {
            connection.credential_slot = slot.clone();
            connections.insert(
                id.to_owned(),
                serde_json::to_value(connection).map_err(storage)?,
            );
            attempted = true;
            store(&slot, credentials)?;
        }
        pending = !retired.is_empty();
        set_retired(disk, &retired)?;
        disk.local_ui.insert(
            KEY.into(),
            serde_json::to_value(connections).map_err(storage)?,
        );
        Ok(())
    });
    if let Err(error) = result {
        // The settings transaction did not publish. Only our fresh UUID can
        // be discarded. Preserve the original error even if cleanup fails.
        if attempted && remove(&slot).is_err() {
            let _ = settings.try_update_envelope(|disk| {
                let mut retired = read::<Slots>(disk, RETIRED)?;
                retired.insert(slot);
                set_retired(disk, &retired)
            });
        }
        return Err(error);
    }
    if pending {
        retry(settings, remove);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::cloud_connections::{self, plugin::SavedPluginConnection};
    use std::cell::Cell;

    const ID: &str = "org.example.cloud.storage";
    const PRIVATE: &str = "test-only-vault-configuration";

    fn credentials() -> SyncProviderCredentials {
        SyncProviderCredentials {
            plugin: Some(SavedPluginConnection {
                owner: "org.example.cloud".into(),
                provider_id: ID.into(),
                account_id: "user".into(),
                configuration: serde_json::json!({"bucket":PRIVATE}),
                credential: None,
            }),
            ..Default::default()
        }
    }

    fn fixture() -> (tempfile::TempDir, SettingsRuntime, VaultRuntime) {
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        (dir, settings, vault)
    }

    fn slot(settings: &SettingsRuntime) -> String {
        cloud_connections::list(settings)[ID]
            .credential_slot
            .clone()
    }
    fn exists(vault: &VaultRuntime, slot: &str) -> bool {
        vault
            .cloud_credentials::<SyncProviderCredentials>(slot)
            .unwrap()
            .is_some()
    }

    #[test]
    fn stale_confirmation_cannot_disconnect_a_replacement_account() {
        let (dir, mut settings, vault) = fixture();
        let save = |s: &mut SettingsRuntime| {
            cloud_connections::remember(
                s,
                &vault,
                "webdav",
                &SyncProviderCredentials::default(),
                Connection::default(),
            )
            .unwrap()
        };
        save(&mut settings);
        let mut stale = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        save(&mut settings);
        let live = cloud_connections::list(&settings)["webdav"]
            .credential_slot
            .clone();
        assert!(cloud_connections::disconnect(&mut stale, &vault, "webdav").is_err());
        let fresh = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(
            cloud_connections::list(&fresh)["webdav"].credential_slot,
            live
        );
        assert!(exists(&vault, &live));
        cloud_connections::disconnect(&mut settings, &vault, "webdav").unwrap();
        assert!(!exists(&vault, &live));
    }

    #[test]
    fn absent_and_exact_slot_are_checked_against_disk_including_stale_disconnects() {
        let (dir, mut settings, vault) = fixture();
        let mut stale = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let credentials = credentials();
        let save = |s: &mut SettingsRuntime, expected: Option<&str>| {
            publish_plugin(
                s,
                &vault,
                ID,
                expected,
                Some((&credentials, Connection::default())),
            )
        };
        save(&mut settings, None).unwrap();
        let original = slot(&settings);
        assert!(exists(&vault, &original));
        assert!(save(&mut stale, None).is_err());
        save(&mut settings, Some(&original)).unwrap();
        let current = slot(&settings);
        assert_ne!(current, original);
        assert!(!exists(&vault, &original));
        assert!(publish_plugin(&mut stale, &vault, ID, Some(&original), None).is_err());
        assert!(save(&mut stale, Some(&original)).is_err());
        assert_eq!(
            slot(&SettingsRuntime::open_in_dir(dir.path().into()).unwrap()),
            current
        );
        assert!(exists(&vault, &current));
        assert!(!std::fs::read_to_string(dir.path().join("settings.json"))
            .unwrap()
            .contains(PRIVATE));
        publish_plugin(&mut settings, &vault, ID, Some(&current), None).unwrap();
        assert!(!exists(&vault, &current));
        assert!(!cloud_connections::list(&settings).contains_key(ID));
    }

    #[test]
    fn cleanup_failure_after_commit_or_logout_is_retried_after_reopening() {
        let (dir, mut settings, vault) = fixture();
        let credentials = credentials();
        let new = || Some((&credentials, Connection::default()));
        publish_plugin(&mut settings, &vault, ID, None, new()).unwrap();
        let original = slot(&settings);
        let fail = |_: &str| {
            Err(DomainError::SecretStore(
                "simulated temporary failure".into(),
            ))
        };
        let store = |slot: &str, value: &SyncProviderCredentials| {
            vault.store_cloud_credentials(slot, value)
        };
        publish_using(&mut settings, ID, Some(&original), new(), store, fail).unwrap();
        let next = slot(&settings);
        assert_ne!(next, original);
        assert!(exists(&vault, &original) && exists(&vault, &next));
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(
            settings.local_ui::<Slots>(RETIRED).unwrap(),
            Slots::from([original.clone()])
        );
        publish_using(&mut settings, ID, Some(&next), None, store, fail).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert!(!cloud_connections::list(&settings).contains_key(ID));
        assert_eq!(settings.local_ui::<Slots>(RETIRED).unwrap().len(), 2);
        publish_plugin(&mut settings, &vault, ID, None, new()).unwrap();
        assert!(exists(&vault, &slot(&settings)));
        assert!(!exists(&vault, &original) && !exists(&vault, &next));
        assert!(settings.local_ui::<Slots>(RETIRED).is_none());
    }

    #[test]
    fn failed_new_write_removes_only_its_own_candidate_and_never_replaces_live_credential() {
        let (_dir, mut settings, vault) = fixture();
        let credentials = credentials();
        let new = || Some((&credentials, Connection::default()));
        publish_plugin(&mut settings, &vault, ID, None, new()).unwrap();
        let live = slot(&settings);
        let candidate = Cell::new(String::new());
        let result = publish_using(
            &mut settings,
            ID,
            Some(&live),
            new(),
            |slot, value| {
                vault.store_cloud_credentials(slot, value)?;
                candidate.set(slot.to_owned());
                Err(DomainError::Storage("simulated interrupted write".into()))
            },
            |_| Err(DomainError::SecretStore("remove failed".into())),
        );
        assert!(matches!(result, Err(DomainError::Storage(_))));
        let failed = candidate.take();
        assert!(exists(&vault, &failed));
        assert_eq!(slot(&settings), live);
        assert!(exists(&vault, &live));
        assert_eq!(
            settings.local_ui::<Slots>(RETIRED).unwrap(),
            Slots::from([failed.clone()])
        );
        publish_plugin(&mut settings, &vault, ID, Some(&live), None).unwrap();
        assert!(!exists(&vault, &failed) && !exists(&vault, &live));
    }

    #[test]
    fn cleanup_refuses_cross_profile_built_in_live_and_arbitrary_keys() {
        let (_dir, mut settings, vault) = fixture();
        let (_other_dir, _, other_vault) = fixture();
        let credentials = credentials();
        let new = || Some((&credentials, Connection::default()));
        assert!(publish_plugin(&mut settings, &other_vault, ID, None, new()).is_err());
        assert!(publish_plugin(&mut settings, &vault, "github", None, new()).is_err());
        publish_plugin(&mut settings, &vault, ID, None, new()).unwrap();
        let live = slot(&settings);
        let protected = [
            live,
            format!("github/{}", Uuid::new_v4()),
            format!("{ID}/../../secret"),
            "unknown".to_owned(),
        ];
        settings
            .update_local_ui::<Slots>(RETIRED, |slots| slots.extend(protected.clone()))
            .unwrap();
        retry(&mut settings, |_| panic!("unsafe cleanup"));
        assert!(exists(&vault, &protected[0]));
        assert!(settings.local_ui::<Slots>(RETIRED).is_none());
    }

    #[test]
    fn built_in_display_and_other_profile_fields_survive_plugin_publication() {
        let (_dir, mut settings, vault) = fixture();
        let builtin = serde_json::json!({"name":"GitHub", "credentialSlot":"github/local", "futureDisplayField":true});
        settings
            .update_local_ui::<serde_json::Value>(KEY, |v| {
                *v = serde_json::json!({"github":builtin})
            })
            .unwrap();
        publish_plugin(
            &mut settings,
            &vault,
            ID,
            None,
            Some((&credentials(), Connection::default())),
        )
        .unwrap();
        let current = slot(&settings);
        publish_plugin(&mut settings, &vault, ID, Some(&current), None).unwrap();
        assert_eq!(
            settings.local_ui::<serde_json::Value>(KEY).unwrap(),
            serde_json::json!({"github":builtin})
        );
    }
}
