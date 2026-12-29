//! The first-window receipt is transient. Keep a separate native (already
//! sealed) baseline until a successful retry; never annotate Electron data.
use super::*;
use std::io::Read;

const PARTIAL: &str = ".electron-partial";
const REPAIR: &str = ".electron-repair";
const HOST_EDITS: &[&str] = &[
    "label", "notes", "tags", "order", "lastConnectedAt", "lastSeen", "distro", "os",
    "keywordHighlightEnabled", "keywordHighlightRules", "sftpBookmarks", "sshInputCompatibility",
];

#[derive(serde::Serialize, serde::Deserialize)]
struct Baseline {
    vault: String,
    settings: Value,
    passphrases: Option<[u8; 32]>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Replacement {
    previous: Option<[u8; 32]>,
    sealed: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Repair {
    vault: Replacement,
    settings: Replacement,
    passphrases: Option<Replacement>,
    remaining: Option<Baseline>,
}

fn read(path: &Path) -> Result<Vec<u8>, DomainError> {
    let mut bytes = Vec::new();
    indexed_db::open(path)
        .map_err(|_| invalid())?
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    Ok(bytes)
}

// Apply only fields that still match the imported version. In particular,
// never replace a newly configured native app lock, trust pin or credential.
fn merge(field: &str, base: &Value, current: &mut Value, recovered: &Value) -> bool {
    if base == recovered || current == recovered {
        return true;
    }
    if current == base && !base.is_array() && !base.is_object() {
        current.clone_from(recovered);
        return true;
    }
    if let (Some(old), Some(local), Some(new)) = (
        base.as_object(),
        current.as_object_mut(),
        recovered.as_object(),
    ) {
        for (name, value) in new {
            match (old.get(name), local.get_mut(name)) {
                (Some(before), Some(now)) if before != value => {
                    if !merge(name, before, now, value) {
                        return false;
                    }
                }
                (None, None) => {
                    local.insert(name.clone(), value.clone());
                }
                (None, Some(now)) if now != value => return false,
                _ => (),
            }
        }
        return true;
    }
    if let (Some(old), Some(local), Some(new)) = (
        base.as_array(),
        current.as_array_mut(),
        recovered.as_array(),
    ) {
        let key = |v: &Value| v.get("id").or_else(|| v.get("path")).unwrap_or(v).clone();
        let prior: std::collections::HashMap<_, _> = old.iter().map(|v| (key(v), v)).collect();
        let mut present: std::collections::HashMap<_, _> =
            local.iter().enumerate().map(|(i, v)| (key(v), i)).collect();
        for item in new {
            let id = key(item);
            if let Some(&before) = prior.get(&id) {
                let Some(&index) = present.get(&id) else {
                    continue;
                };
                let row = &mut local[index];
                if field == "hosts" {
                    if before["gpuiUnverifiedHost"] == true && item["gpuiUnverifiedHost"] != true {
                        let mut restored = item.clone();
                        for &name in HOST_EDITS {
                            if row.get(name) == before.get(name) { continue; }
                            if let Some(value) = row.get(name) {
                                restored[name] = value.clone();
                            } else if let Some(map) = restored.as_object_mut() {
                                map.remove(name);
                            }
                        }
                        *row = restored;
                        continue;
                    }
                    for name in [
                        "keywordHighlightEnabled",
                        "keywordHighlightRules",
                        "tags",
                        "sftpBookmarks",
                    ] {
                        if let Some(value) =
                            item.get(name).filter(|_| row.get(name) == before.get(name))
                        {
                            row[name] = value.clone();
                        }
                    }
                } else if field == "portForwardingRules"
                    && row == before
                    && before["hostId"].is_null()
                    && item["hostId"].is_string()
                    && item["autoStart"] == false
                    && item["autoReconnect"] == false
                {
                    // Only reattach the original disabled rule. A change to
                    // either endpoint must not silently retarget a tunnel.
                    let mut attached = before.clone();
                    attached["hostId"] = item["hostId"].clone();
                    if attached == *item {
                        *row = attached;
                    } else {
                        return false;
                    }
                }
            } else {
                if present.insert(id, local.len()).is_some() {
                    return false;
                }
                local.push(item.clone());
            }
        }
        return true;
    }
    // A newer local scalar wins over a preference from the old installation.
    true
}

impl FileVaultStore {
    pub fn desktop_import_incomplete(root: &Path) -> bool {
        [PARTIAL, REPAIR].iter().any(|name| {
            !matches!(root.join(name).symlink_metadata(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        })
    }

    pub(super) fn remember_partial(
        &self,
        vault: &[u8],
        settings: &Value,
        secret: Option<&str>,
    ) -> Result<(), DomainError> {
        let baseline = Baseline {
            vault: String::from_utf8(vault.to_vec()).map_err(|_| invalid())?,
            settings: settings.clone(),
            passphrases: secret.map(|s| backup_codec::digest(s.as_bytes())),
        };
        Self::write_atomic(
            &self.root_dir.join(PARTIAL),
            &serde_json::to_vec(&baseline).map_err(|_| invalid())?,
        )?;
        Ok(())
    }

    fn settings_guard(&self) -> Result<File, DomainError> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root_dir.join("settings.lock"))
            .map_err(|_| invalid())?;
        file.try_lock().map_err(|_| invalid())?;
        Ok(file)
    }

    pub(super) fn repair_import(
        &self,
        mut doc: Value,
        settings: Value,
        passphrases: Option<zeroize::Zeroizing<String>>,
        incomplete: bool,
        authorized: impl FnOnce() -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        let _settings = self.settings_guard()?;
        let base: Baseline =
            serde_json::from_slice(&read(&self.root_dir.join(PARTIAL))?).map_err(|_| invalid())?;
        let before = self.read_json(base.vault.as_bytes())?;
        let vault = read(&self.vault_file_path())?;
        let mut local = self.read_json(&vault)?;
        let prefs = read(&self.root_dir.join(SETTINGS_FILE_NAME))?;
        let mut current: Value = serde_json::from_slice(&prefs).map_err(|_| invalid())?;
        // Do not churn ciphertext or re-add deleted rows on every boot. While
        // other issues remain, publish only newly usable records.
        let unverified = |snapshot: &Value| {
            snapshot["payload"]["hosts"].as_array().into_iter().flatten()
                .filter(|h| h["gpuiUnverifiedHost"] == true).count()
        };
        if incomplete
            && unverified(&doc) >= unverified(&before)
            && !electron::COLLECTIONS.iter().any(|&(_, name)| {
                doc["payload"][name].as_array().map_or(0, Vec::len)
                    > before["payload"][name].as_array().map_or(0, Vec::len)
            })
        {
            return Ok(());
        }
        // A changed dependency might bind a recovered host to the wrong key,
        // group or route. Never splice two versions of that graph together.
        for name in [
            "hosts",
            "keys",
            "identities",
            "groupConfigs",
            "proxyProfiles",
            "knownHosts",
            "snippets",
        ] {
            let prior = &before["payload"][name];
            let next = &doc["payload"][name];
            let active = &local["payload"][name];
            if active == prior && next == prior {
                continue;
            }
            let by_id = |rows: &Value| {
                rows.as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| {
                        let mut value = row.clone();
                        if let Some(map) = value.as_object_mut() {
                            let ignored = if name == "hosts" {
                                HOST_EDITS
                            } else {
                                &["lastConnectedAt", "lastSeen", "order", "label", "distro", "os"]
                            };
                            for &key in ignored {
                                map.remove(key);
                            }
                        }
                        (row.get("id").unwrap_or(&row["path"]).clone(), value)
                    })
                    .collect::<std::collections::HashMap<_, _>>()
            };
            let old = by_id(prior);
            let current_rows = by_id(active);
            let new_rows = by_id(next);
            // A local edit or deletion owns that host. It must not prevent an
            // unrelated password from recovering, or inherit the old password.
            // Still refuse to splice a changed jump or forward into a route.
            let changed = |id: &Value| old.get(id).is_some_and(|row| current_rows.get(id) != Some(row));
            if name == "hosts" && old.keys().any(changed) {
                // Reuse the importer's transitive jump and group checks. Leave
                // affected rows at their original baseline, so the merge keeps
                // local edits and tombstones without adopting a shortened route.
                let mut graph: VaultSnapshot = serde_json::from_value(doc.clone()).map_err(|_| invalid())?;
                graph.payload.hosts.retain(|h| !changed(&Value::from(h.id.as_str())));
                address_book::retain_resolved(&mut graph.payload, None);
                let hosts: std::collections::HashSet<_> = graph.payload.hosts.iter().map(|h| h.id.as_str()).collect();
                let groups: std::collections::HashSet<_> = graph.payload.group_configs.iter().map(|g| g.path.as_str()).collect();
                for (field, key, target, safe) in [
                    ("hosts", "id", "id", &hosts),
                    ("groupConfigs", "path", "path", &groups),
                    ("portForwardingRules", "id", "hostId", &hosts),
                ] {
                    let originals: std::collections::HashMap<_, _> = before["payload"][field]
                        .as_array().into_iter().flatten().map(|row| (&row[key], row)).collect();
                    if let Some(rows) = doc["payload"][field].as_array_mut() {
                        rows.retain_mut(|row| {
                            if row[target].as_str().is_some_and(|id| safe.contains(id)) { return true; }
                            let Some(original) = originals.get(&row[key]) else { return false };
                            row.clone_from(original);
                            true
                        });
                    }
                }
            }
            if old.iter().any(|(id, value)| {
                (name != "hosts" && changed(id)) || (new_rows.get(id) != Some(value)
                    && !(name == "hosts" && value["gpuiUnverifiedHost"] == true
                        && new_rows.get(id).is_some_and(|row| row["gpuiUnverifiedHost"] != true
                            && row["hostname"] == value["hostname"] && row["username"] == value["username"])))
            }) || (name == "groupConfigs" && current_rows != old)
                || (name == "knownHosts" && current_rows != old && new_rows != old)
            {
                return Ok(());
            }
        }
        // Never apply preferences over a locally configured lock. A source
        // that is still locked is rejected before we read its database.
        let locked = current["settings"]["appLockEnabled"] == true
            || !current["appLockVerifier"].is_null()
            || base.settings["settings"]["appLockEnabled"] == true;
        if current["settings"]["defaultProxyProfileId"]
            != base.settings["settings"]["defaultProxyProfileId"]
            || (locked
                && current["settings"]["defaultProxyProfileId"]
                    != settings["settings"]["defaultProxyProfileId"])
            || !merge("", &before, &mut local, &doc)
            || (!locked && !merge("", &base.settings, &mut current, &settings))
        {
            return Ok(());
        }
        // A repaired source may now provide a usable host for a draft. Move
        // only presentation edits across. A local target edit must never
        // inherit credentials or routing authority from the old address.
        if let Some(drafts) = local
            .as_object_mut()
            .and_then(|v| v.remove("recoveryHosts"))
        {
            let original: std::collections::HashMap<_, _> = before["recoveryHosts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|h| (&h["id"], h))
                .collect();
            let mut hosts: std::collections::HashMap<_, _> = local["payload"]["hosts"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .map(|h| (h["id"].clone(), h))
                .collect();
            let mut remaining = Vec::new();
            for draft in drafts.as_array().ok_or_else(invalid)? {
                let Some(host) = hosts.get_mut(&draft["id"]) else {
                    remaining.push(draft.clone());
                    continue;
                };
                let Some(old) = original.get(&draft["id"]) else {
                    return Ok(());
                };
                if ["hostname", "username", "recoveryFields"]
                    .iter()
                    .any(|&k| old[k] != draft[k])
                {
                    return Ok(());
                }
                for key in ["label", "tags", "notes"] {
                    if old[key] != draft[key] {
                        host[key] = draft[key].clone();
                    }
                }
            }
            if !remaining.is_empty() {
                if !incomplete {
                    return Ok(());
                }
                local["recoveryHosts"] = Value::Array(remaining);
            }
        }
        let checked_vault: VaultSnapshot =
            serde_json::from_value(local.clone()).map_err(|_| invalid())?;
        if !checked_vault.payload.has_meaningful_cloud_data() {
            return Ok(());
        }
        let mut checked = current.clone();
        electron::unpack_settings(&mut checked)?;
        let _: SettingsDiskEnvelope = serde_json::from_value(checked).map_err(|_| invalid())?;
        let passphrases = passphrases
            .map(|plain| {
                let device = self.device.as_ref().ok_or_else(invalid)?;
                let sealed = ProfileSecrets::new(device.clone(), "vault")
                    .stage_value(crate::default_key_passphrases::SECRET_SLOT, &plain)?;
                Ok(Replacement {
                    previous: base.passphrases,
                    sealed,
                })
            })
            .transpose()?;
        // Store the source projection, never the user's merged edits. Otherwise
        // the next pass could resurrect deletions or overwrite local changes.
        let remaining = if incomplete {
            Some(Baseline {
                vault: String::from_utf8(self.native_bytes(doc)?).map_err(|_| invalid())?,
                settings,
                passphrases: passphrases
                    .as_ref()
                    .map(|p| backup_codec::digest(p.sealed.as_bytes()))
                    .or(base.passphrases),
            })
        } else {
            None
        };
        let repair = Repair {
            vault: Replacement {
                previous: Some(backup_codec::digest(&vault)),
                sealed: String::from_utf8(self.native_bytes(local)?).map_err(|_| invalid())?,
            },
            settings: Replacement {
                previous: Some(backup_codec::digest(&prefs)),
                sealed: serde_json::to_string_pretty(&current).map_err(|_| invalid())?,
            },
            passphrases,
            remaining,
        };
        if !authorized()? {
            return Err(invalid());
        }
        self.apply_repair(repair, true)
    }

    pub(super) fn resume_repair(&self) -> Result<(), DomainError> {
        let path = self.root_dir.join(REPAIR);
        if !path.try_exists().map_err(|_| invalid())? {
            return Ok(());
        }
        let _settings = self.settings_guard()?;
        self.apply_repair(
            serde_json::from_slice(&read(&path)?).map_err(|_| invalid())?,
            false,
        )
    }

    // Hold both native locks. A crash between atomic replacements is resumed
    // only if every destination still matches its pre- or post-commit image.
    fn apply_repair(&self, repair: Repair, new: bool) -> Result<(), DomainError> {
        let journal = self.root_dir.join(REPAIR);
        let mut files = vec![
            (self.vault_file_path(), &repair.vault),
            (self.root_dir.join(SETTINGS_FILE_NAME), &repair.settings),
        ];
        if let Some(secret) = &repair.passphrases {
            let path = ProfileSecrets::slot_path(
                &self.root_dir,
                "vault",
                crate::default_key_passphrases::SECRET_SLOT,
            );
            health::validate_credentials_directory(path.parent().ok_or_else(invalid)?, true)?;
            files.push((path, secret));
        }
        for (path, part) in &files {
            let digest = match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                _ => Some(backup_codec::digest(&read(path)?)),
            };
            if digest != part.previous
                && digest != Some(backup_codec::digest(part.sealed.as_bytes()))
            {
                // A local passphrase edit before staging is a conflict, not
                // a broken transaction. Keep both versions and boot normally.
                if new {
                    return Ok(());
                }
                return Err(invalid());
            }
        }
        if new {
            Self::write_atomic(
                &journal,
                &serde_json::to_vec(&repair).map_err(|_| invalid())?,
            )?;
        }
        for (path, part) in files {
            Self::write_atomic(&path, part.sealed.as_bytes())?;
        }
        if let Some(remaining) = repair.remaining {
            Self::write_atomic(
                &self.root_dir.join(PARTIAL),
                &serde_json::to_vec(&remaining).map_err(|_| invalid())?,
            )?;
        } else {
            match fs::remove_file(self.root_dir.join(PARTIAL)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(invalid()),
                _ => (),
            }
        }
        fs::remove_file(journal).map_err(|_| invalid())
    }
}
