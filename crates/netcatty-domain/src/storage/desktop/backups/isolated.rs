use super::*;

#[cfg(test)]
mod tests;
pub(in crate::storage::desktop) mod providers;

pub(in crate::storage) struct History {
    pub(super) root: PathBuf,
}

impl FileVaultStore {
    pub(in crate::storage) fn electron_history(&self) -> Option<History> {
        // An explicitly selected vault must never discover another profile's backups.
        if crate::profile_directory::profile_directory()?.as_path() != self.root_dir() {
            return None;
        }
        #[cfg(windows)]
        let root = crate::profile_directory::electron_directory()?;
        #[cfg(target_os = "linux")]
        let root = dirs::config_dir()?.join(ELECTRON_NAME);
        Some(History { root })
    }
}

pub(super) fn check_directory(root: &Path, dir: &Path) -> Result<(), ()> {
    #[cfg(windows)]
    for path in dir.ancestors() {
        windows_io::check_directory(path)?;
    }
    #[cfg(target_os = "linux")]
    for path in [root, dir] {
        use std::os::unix::fs::MetadataExt;
        let m = path.symlink_metadata().map_err(|_| ())?;
        if !m.is_dir() || m.mode() & 0o022 != 0 || m.uid() != rustix::process::geteuid().as_raw() {
            return Err(());
        }
    }
    if !root.is_absolute() {
        return Err(());
    }
    Ok(())
}

impl History {
    pub(in crate::storage) fn read_payload(
        &self,
        store: &FileVaultStore,
        path: &Path,
        expected: Option<[u8; 32]>,
        current: &SyncPayload,
    ) -> Result<SyncPayload, DomainError> {
        self.read_with(store, path, expected, current, first_run::open_backup)
    }

    fn read_with(
        &self,
        store: &FileVaultStore,
        path: &Path,
        expected: Option<[u8; 32]>,
        current: &SyncPayload,
        mut open: impl FnMut(&Path, &[u8]) -> Result<Zeroizing<String>, DomainError>,
    ) -> Result<SyncPayload, DomainError> {
        if !self.owns_backup(path) || self.backup_directory().is_none() {
            return Err(DomainError::Storage("Original backup directory unavailable. Check the original Netcatty profile and refresh.".into()));
        }
        let (r, _, digest) = record(path).map_err(|_| {
            DomainError::Storage(
                "Backup missing, linked or damaged. Refresh and choose an intact original backup."
                    .into(),
            )
        })?;
        backup_codec::verify(expected, digest)?;
        let device = store
            .device
            .as_ref()
            .filter(|d| d.root == store.root_dir())
            .ok_or_else(|| {
                DomainError::SecretStore("Unlock the destination vault and try again.".into())
            })?;
        // A cached key alone cannot prove the restored vault will reopen.
        let target = ProfileSecrets::new(device.clone(), "vault");
        let authorized = match target.protection_available(true) {
            Some(available) => available,
            None => device.pristine_for_restore(),
        };
        if !authorized {
            return Err(DomainError::SecretStore(
                "Unlock the destination system keyring and retry. Keep the original profile if the device key is missing.".into(),
            ));
        }
        let mut payload = self.decode(r, current, |data| {
            let blob = BASE64.decode(data).map_err(|_| incomplete())?;
            open(&self.root, &blob).map_err(|e| match e {
                DomainError::InterruptedVaultApply | DomainError::SecretStore(_) => e,
                _ => DomainError::Crypto(
                    "Cannot verify or unlock the original backup. Close the other app, unlock the original account's keyring and retry. Shared Chromium keys are not supported.".into(),
                ),
            })
        }).map_err(|e| match e {
            DomainError::Storage(reason) => DomainError::Storage(format!("{reason} Try another complete backup.")),
            other => other,
        })?;
        if !payload.extras.is_empty() {
            return Err(incomplete());
        }
        first_run::validate_backup(&payload).map_err(|_| incomplete())?;
        providers::reprotect(&mut payload, current, &ProfileSecrets::new(device.clone(), "ai"),
            |blob| open(&self.root, blob))?;
        // The Electron builder cannot express a deletion of target-only fields.
        // Only carry them from the locked local snapshot after validating the source.
        payload.extras.clone_from(&current.extras);
        if payload.plugin_sidecars.is_none() {
            payload.plugin_sidecars.clone_from(&current.plugin_sidecars);
        }
        Ok(payload)
    }
}

fn incomplete() -> DomainError {
    DomainError::Storage("Backup has missing dependencies, protected placeholders or unsupported fields. Choose a complete backup or restore it in the original Netcatty app.".into())
}

// Validate the original graph before filling absent collections from this device.
// The first-run filter expects sealed credentials; use an empty validation copy
// for these slots and never publish its filtered output.
pub(super) fn validate(raw: &Value) -> Result<(), DomainError> {
    // JSON.stringify omits undefined collections. Null is not a collection.
    if electron::COLLECTIONS
        .iter()
        .map(|(_, field)| *field)
        .chain(["browserBookmarks"])
        .any(|field| raw.get(field).is_some_and(|v| !v.is_array()))
        || raw.get("settings").is_some_and(|v| !v.is_object())
        || raw.get("pluginSidecars").is_some_and(|v| !v.is_object())
    {
        return Err(incomplete());
    }
    // BrowserBookmark has no flattened extras. Reject fields serde would discard.
    if let Some(bookmarks) = raw["browserBookmarks"].as_array() {
        for row in bookmarks {
            if row.as_object().ok_or_else(incomplete)?.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "id" | "title"
                        | "url"
                        | "scope"
                        | "hostId"
                        | "icon"
                        | "iconMode"
                        | "iconDataUrl"
                        | "color"
                        | "order"
                        | "createdAt"
                        | "updatedAt"
                )
            }) {
                return Err(incomplete());
            }
        }
    }
    // Never merge a partial address book with credentials or routes of the same ID.
    for name in [
        "hosts",
        "keys",
        "identities",
        "groupConfigs",
        "customGroups",
        "portForwardingRules",
    ] {
        if !raw[name].is_array() {
            return Err(incomplete());
        }
    }
    if raw.as_object().ok_or_else(incomplete)?.keys().any(|name| {
        !electron::COLLECTIONS
            .iter()
            .any(|(_, field)| *field == name)
            && !matches!(
                name.as_str(),
                "settings" | "syncedAt" | "browserBookmarks" | "pluginSidecars"
            )
    }) {
        return Err(incomplete());
    }
    let mut graph = SyncPayload::default();
    let rows = |name: &str| -> Result<Vec<Value>, DomainError> {
        let mut rows = match raw.get(name) {
            None => Vec::new(),
            Some(v) => v.as_array().ok_or_else(incomplete)?.clone(),
        };
        for row in &mut rows {
            for pointer in [
                "/password",
                "/telnetPassword",
                "/proxyConfig/password",
                "/config/password",
                "/privateKey",
                "/passphrase",
                "/totp/uri",
            ] {
                if let Some(v) = row.pointer_mut(pointer).filter(|v| !v.is_null()) {
                    if v.as_str().is_none_or(|s| s.starts_with("enc:")) {
                        return Err(incomplete());
                    }
                    *v = Value::String(String::new());
                }
            }
        }
        Ok(rows)
    };
    let groups = rows("customGroups")?
        .into_iter()
        .map(|v| v.as_str().map(str::to_owned).ok_or_else(incomplete))
        .collect::<Result<Vec<_>, _>>()?;
    let count = groups.len();
    let report = address_book::transfer(
        &mut graph,
        rows("hosts")?,
        rows("groupConfigs")?,
        groups,
        rows("proxyProfiles")?,
        raw.pointer("/settings/defaultProxyProfileId")
            .and_then(Value::as_str),
    );
    if report.skipped_hosts + report.skipped_group_configs + report.skipped_proxies != 0
        || graph.custom_groups.len() != count
    {
        return Err(incomplete());
    }
    let forwards = rows("portForwardingRules")?;
    if forwards.iter().any(|v| v["autoStart"] == true)
        || address_book::forwards::transfer(&mut graph, forwards, |_| false) != 0
    {
        return Err(incomplete());
    }
    for name in ["keys", "identities"] {
        rows(name)?;
    }
    graph.keys = serde_json::from_value(raw["keys"].clone()).map_err(|_| incomplete())?;
    graph.identities =
        serde_json::from_value(raw["identities"].clone()).map_err(|_| incomplete())?;
    first_run::validate_backup(&graph).map_err(|_| incomplete())
}
