//! Backup files belong to the mounted profile and use its safeStorage key.
use super::*;
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "linux"))]
pub(super) mod isolated;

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
        || item.payload_encoding != "safeStorage-gzip-v1"
    {
        return Err(invalid());
    }
    Ok((item, raw.len() as u64, backup_codec::digest(&raw)))
}

impl Desktop {
    pub(in crate::storage) fn owns_backup(&self, path: &Path) -> bool {
        path.parent() == Some(self.root.join("vault-backups").as_path())
            && path
                .file_name()
                .and_then(|f| f.to_str())
                .is_some_and(|s| s.starts_with("vault-backup-") && s.ends_with(".json"))
    }

    pub(in crate::storage) fn backup_directory(&self) -> Option<PathBuf> {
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

    pub(in crate::storage) fn read_payload(
        &self,
        path: &Path,
        expected: Option<[u8; 32]>,
        current: &SyncPayload,
    ) -> Result<SyncPayload, DomainError> {
        let mut raw: Value = self.read_backup_payload(path, expected)?;
        let map = raw.as_object_mut().ok_or_else(invalid)?;
        let restores_forwards = map.get("portForwardingRules").is_some_and(Value::is_array);
        // Omitted collections are untouched; explicit empty arrays clear them.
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
                if matches!(field, "hosts" | "keys" | "identities") {
                    let slots = self.slots.lock().map_err(|_| invalid())?;
                    records::backup_values(&self.fields, field, rows, &slots)?;
                }
                map.insert(field.into(), rows.take());
            }
        }
        let mut payload: SyncPayload = serde_json::from_value(raw).map_err(|_| invalid())?;
        // Restoring a rule does not authorize opening a tunnel on next launch.
        if restores_forwards {
            for rule in &mut payload.port_forwarding_rules {
                if rule.auto_start == Some(true) {
                    rule.auto_start = Some(false);
                }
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

}

impl Desktop {
    pub(in crate::storage) fn backup_dir(&self) -> PathBuf {
        self.root.join("vault-backups")
    }

    pub(in crate::storage) fn read_backup_payload<T: serde::de::DeserializeOwned>(
        &self, path: &Path, expected: Option<[u8; 32]>,
    ) -> Result<T, DomainError> {
        if !self.owns_backup(path) || self.backup_directory().is_none() { return Err(invalid()); }
        check_vault_apply(self.db.read(APPLY_IN_PROGRESS)?)?;
        let (item, _, digest) = record(path)?;
        backup_codec::verify(expected, digest)?;
        let raw = Zeroizing::new(self.fields.open(&format!("enc:v1:{}", item.payload_data))
            .map_err(|_| DomainError::Crypto(VAULT_BACKUP_DECRYPT_FAILED.into()))?);
        let compressed = Zeroizing::new(BASE64.decode(raw.as_bytes()).map_err(|_| invalid())?);
        let json = Zeroizing::new(backup_codec::expand(&compressed)?);
        serde_json::from_slice(&json).map_err(|_| invalid())
    }

    pub(in crate::storage) fn write_backup(
        &self, payload: &SyncPayload, label: &str, versions: BackupVersions, newest: Option<&VaultBackupInfo>,
    ) -> Result<PathBuf, DomainError> {
        // Omission means preserve on import. Full backups must also undo additions.
        let mut wire = serde_json::to_value(payload).map_err(|_| invalid())?;
        if payload.known_hosts.is_empty() { wire["knownHosts"] = json!([]); }
        if payload.browser_bookmarks.is_none() { wire["browserBookmarks"] = json!([]); }
        let timestamp = std::mem::replace(&mut wire["syncedAt"], json!(0));
        if let Some(newest) = newest {
            if let Ok(mut previous) = self.read_backup_payload::<Value>(&newest.path, Some(newest.file_digest)) {
                if let Some(time) = previous.get_mut("syncedAt") { *time = json!(0); }
                if previous == wire { return Ok(newest.path.clone()); }
            }
        }
        let fingerprint = format!("{:x}", Sha256::digest(serde_json::to_vec(&wire).map_err(|_| invalid())?));
        wire["syncedAt"] = timestamp;
        let compressed = Zeroizing::new(backup_codec::compress_json(&wire)?);
        let encoded = Zeroizing::new(BASE64.encode(&*compressed));
        let sealed = self.fields.seal(&encoded)?;
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp_millis();
        let counts = BackupCounts::of(payload);
        let mut item = serde_json::to_value(versions.sanitized()).map_err(|_| invalid())?;
        let fields = item.as_object_mut().ok_or_else(invalid)?;
        fields.retain(|_, v| !v.is_null());
        fields.extend(json!({
            "formatVersion":1, "id":id, "createdAt":now, "fingerprint":fingerprint,
            "reason":if label == "app_version_change" { label } else { "before_restore" },
            "payloadEncoding":"safeStorage-gzip-v1",
            "payloadData":sealed.strip_prefix("enc:v1:").ok_or_else(invalid)?,
            "preview":{
                "hostCount":counts.hosts, "keyCount":counts.keys, "snippetCount":counts.snippets,
                "noteCount":counts.notes, "identityCount":counts.identities,
                "portForwardingRuleCount":counts.port_forwards, "aiSessionCount":counts.ai_sessions,
                "settingCount":counts.settings
            }
        }).as_object().unwrap().clone());
        let dir = self.backup_dir();
        fs::create_dir_all(&dir).map_err(|_| invalid())?;
        #[cfg(any(windows, target_os = "linux"))]
        isolated::check_directory(&self.root, &dir).map_err(|_| invalid())?;
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) { return Err(invalid()); }
        let path = dir.join(format!("vault-backup-{now}-{id}.json"));
        FileVaultStore::write_atomic(&path, &serde_json::to_vec(&item).map_err(|_| invalid())?)?;
        Ok(path)
    }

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

    pub(in crate::storage) fn restore_snapshot(
        &self,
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
        let mut normalized: VaultSnapshot = serde_json::from_value(doc.clone()).map_err(|_| invalid())?;
        self.commit(doc, Some(restored))?;
        // The next window merge reads vault records, not the restore patch.
        normalized.payload.raw_settings_json = None;
        normalized.payload.settings = None;
        *candidate = normalized;
        Ok(())
    }
}
