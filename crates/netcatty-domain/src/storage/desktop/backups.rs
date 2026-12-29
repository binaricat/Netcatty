//! The Electron directory is an additional read-only source for Restore.
//! Native retention and cleanup only enumerate the native backup directory.
use super::*;
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
use super::Desktop as History;
#[cfg(any(windows, target_os = "linux"))]
pub(super) mod isolated;
#[cfg(any(windows, target_os = "linux"))]
use isolated::History;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: String,
    created_at: i64,
    reason: String,
    #[serde(flatten)]
    versions: BackupVersions,
    #[serde(default)]
    preview: Value,
    payload_encoding: String,
    payload_data: String,
}

fn record(path: &Path) -> Result<(Record, u64, [u8; 32]), DomainError> {
    #[cfg(target_os = "macos")]
    let raw = Zeroizing::new(backup_codec::read(path)?);
    #[cfg(any(windows, target_os = "linux"))]
    let raw = Zeroizing::new(backup_codec::bounded(
        indexed_db::open(path).map_err(|_| invalid())?,
        MAX_BACKUP_FILE_BYTES,
    )?);
    let item: Record = serde_json::from_slice(&raw).map_err(|_| invalid())?;
    if item.id.is_empty()
        || item.created_at <= 0
        || !matches!(
            item.reason.as_str(),
            "before_restore" | "app_version_change"
        )
        || !matches!(
            item.payload_encoding.as_str(),
            "safeStorage-gzip-v1" | "safeStorage-v1" | "plain-json-v1"
        )
    {
        return Err(invalid());
    }
    Ok((item, raw.len() as u64, backup_codec::digest(&raw)))
}

impl History {
    pub(in crate::storage) fn owns_backup(&self, path: &Path) -> bool {
        path.parent() == Some(self.root.join("vault-backups").as_path())
            && path
                .file_name()
                .and_then(|f| f.to_str())
                .is_some_and(|s| s.starts_with("vault-backup-") && s.ends_with(".json"))
    }

    fn backup_directory(&self) -> Option<PathBuf> {
        let path = self.root.join("vault-backups");
        #[cfg(any(windows, target_os = "linux"))]
        isolated::check_directory(&self.root, &path).ok()?;
        path.symlink_metadata().ok()?.is_dir().then_some(path)
    }

    pub(in crate::storage) fn add_backups(&self, items: &mut Vec<VaultBackupInfo>) {
        let Some(dir) = self.backup_directory() else {
            return;
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !self.owns_backup(&path) {
                continue;
            }
            let Ok((r, bytes, file_digest)) = record(&path) else {
                continue;
            };
            let count = |k: &str| r.preview[k].as_u64().unwrap_or(0) as usize;
            items.push(VaultBackupInfo {
                file_digest,
                path,
                bytes,
                label: r.id,
                reason: r.reason,
                versions: r.versions.sanitized(),
                created_at_ms: r.created_at,
                host_count: count("hostCount"),
                key_count: count("keyCount"),
                snippet_count: count("snippetCount"),
                note_count: count("noteCount"),
                identity_count: count("identityCount"),
                port_forward_count: count("portForwardingRuleCount"),
                ai_session_count: count("aiSessionCount"),
                setting_count: count("settingCount"),
            });
        }
        items.sort_by(|a, b| {
            b.created_at_ms
                .cmp(&a.created_at_ms)
                .then_with(|| b.label.cmp(&a.label))
        });
    }

    #[cfg(target_os = "macos")]
    pub(in crate::storage) fn read_payload(
        &self,
        path: &Path,
        expected: Option<[u8; 32]>,
        current: &SyncPayload,
    ) -> Result<SyncPayload, DomainError> {
        if !self.owns_backup(path) || self.backup_directory().is_none() {
            return Err(invalid());
        }
        let (r, _, digest) = record(path)?;
        backup_codec::verify(expected, digest)?;
        self.decode(r, current, |data| {
            self.fields
                .open(&format!("enc:v1:{data}"))
                .map(Zeroizing::new)
                .map_err(|_| DomainError::Crypto(VAULT_BACKUP_DECRYPT_FAILED.into()))
        })
    }

    fn decode(
        &self,
        r: Record,
        current: &SyncPayload,
        open: impl FnOnce(&str) -> Result<Zeroizing<String>, DomainError>,
    ) -> Result<SyncPayload, DomainError> {
        let json = if r.payload_encoding == "plain-json-v1" {
            #[cfg(any(windows, target_os = "linux"))]
            return Err(DomainError::Storage("Unencrypted backup. Choose an encrypted backup from the original profile.".into()));
            #[cfg(target_os = "macos")]
            Zeroizing::new(r.payload_data.into_bytes())
        } else {
            let raw = open(&r.payload_data)?;
            if r.payload_encoding == "safeStorage-gzip-v1" {
                let compressed =
                    Zeroizing::new(BASE64.decode(raw.as_bytes()).map_err(|_| invalid())?);
                Zeroizing::new(backup_codec::expand(&compressed)?)
            } else {
                Zeroizing::new(raw.as_bytes().to_vec())
            }
        };
        let mut raw: Value = serde_json::from_slice(&json).map_err(|_| invalid())?;
        drop(json);
        #[cfg(any(windows, target_os = "linux"))]
        isolated::validate(&raw, current)?;
        let map = raw.as_object_mut().ok_or_else(invalid)?;
        // Electron's importData replaces only supplied arrays. An old backup
        // that predates a collection must not behave like an explicit [].
        let mut recognized = map
            .get("settings")
            .and_then(Value::as_object)
            .is_some_and(|s| !s.is_empty());
        let mut local = None;
        for field in electron::COLLECTIONS
            .iter()
            .map(|(_, field)| *field)
            .chain(["browserBookmarks"])
        {
            if let Some(value) = map.get(field).filter(|v| !v.is_null()) {
                recognized |= !value.as_array().ok_or_else(invalid)?.is_empty();
                continue;
            }
            if local.is_none() {
                local = Some(serde_json::to_value(current).map_err(|_| invalid())?);
            }
            if let Some(rows) = local.as_mut().and_then(|payload| payload.get_mut(field)) {
                #[cfg(target_os = "macos")]
                if matches!(field, "hosts" | "keys" | "identities") {
                    let slots = self.slots.lock().map_err(|_| invalid())?;
                    records::backup_values(&self.fields, field, rows, &slots)?;
                }
                map.insert(field.into(), rows.take());
            }
        }
        let mut payload: SyncPayload = serde_json::from_value(raw).map_err(|_| invalid())?;
        #[cfg(any(windows, target_os = "linux"))]
        for rule in &mut payload.port_forwarding_rules {
            // The validation graph is disposable. Disable launch on the actual restore too.
            if rule.auto_start == Some(true) {
                rule.auto_start = Some(false);
            }
        }
        if !recognized
            && !payload
                .plugin_sidecars
                .as_ref()
                .is_some_and(|p| !p.entries.is_empty())
        {
            return Err(invalid());
        }
        payload
            .remote_desktop_certs
            .clone_from(&current.remote_desktop_certs);
        crate::models::retain_local_host_last_connected_at(&mut payload.hosts, &current.hosts);
        crate::models::repair_duplicate_note_ids(&mut payload.notes);
        Ok(payload)
    }

    #[cfg(target_os = "macos")]
    pub(in crate::storage) fn backup_snapshot(
        &self,
        snapshot: &VaultSnapshot,
    ) -> Result<VaultSnapshot, DomainError> {
        let mut doc = serde_json::to_value(snapshot).map_err(|_| invalid())?;
        let view = self.view.lock().map_err(|_| invalid())?;
        let slots = self.slots.lock().map_err(|_| invalid())?;
        for field in ["hosts", "keys", "identities"] {
            if let Some(rows) = doc["payload"].get_mut(field) {
                records::backup_values(&self.fields, field, rows, &slots)?;
            }
        }
        if let Some(ai) = view["ai"].as_object() {
            for (key, value) in ai {
                let settings = &mut doc["payload"]["settings"];
                if settings.is_null() {
                    *settings = json!({});
                }
                let target = settings
                    .as_object_mut()
                    .ok_or_else(invalid)?
                    .entry("ai")
                    .or_insert_with(|| json!({}));
                target
                    .as_object_mut()
                    .ok_or_else(invalid)?
                    .insert(key.clone(), value.clone());
            }
        }
        serde_json::from_value(doc).map_err(|_| invalid())
    }

    #[cfg(target_os = "macos")]
    pub(in crate::storage) fn restore_snapshot(
        &self,
        store: &FileVaultStore,
        candidate: &mut VaultSnapshot,
    ) -> Result<(), DomainError> {
        let mut doc = serde_json::to_value(&*candidate).map_err(|_| invalid())?;
        let mut restored = records::Slots::new();
        for field in ["hosts", "keys", "identities"] {
            if let Some(rows) = doc["payload"].get_mut(field) {
                // Never satisfy a missing value with a current credential by ID.
                records::pack(&self.fields, field, rows, &records::Slots::new())?;
                records::unpack(&self.fields, field, rows, &mut restored)?;
            }
        }
        let normalized = serde_json::from_value(doc.clone()).map_err(|_| invalid())?;
        self.commit(store, doc, Some(restored))?;
        *candidate = normalized;
        Ok(())
    }
}
