//! Bridge existing runtime secret slots to fields on the same Electron records.
//! A host edit stages ciphertext in memory; committing the vault publishes it.
use super::*;
use crate::default_key_passphrases::{DefaultKeyPassphraseFile, SECRET_SLOT as FILE_PASSPHRASES_SLOT, ELECTRON_STORAGE_KEY as FILE_PASSPHRASES_STORAGE};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub(super) type Slots = BTreeMap<String, String>;


fn slot_name(kind: &str, id: &str) -> String {
    match kind {
        "passphrase" => format!("key:{id}:passphrase"),
        "identity" => format!("identity:password:{id}"),
        _ => format!("host:{kind}:{id}"),
    }
}
fn is_slot(key: &str) -> bool {
    [
        "host:password:",
        "host:telnet-password:",
        "host:proxy-password:",
        "identity:password:",
    ]
    .iter()
    .any(|s| key.starts_with(s))
        || (key.starts_with("key:") && key.ends_with(":passphrase"))
}
impl Desktop {
    pub(super) fn repaired_host(&self, draft: &crate::models::Host) -> Result<Option<crate::models::Host>, DomainError> {
        let view = self.view.lock().map_err(|_| invalid())?;
        let Some(source) = view["hosts"].as_array().into_iter().flatten().find(|r| r["id"] == draft.id && r["gpuiUnverifiedHost"] == true) else { return Ok(None) };
        if source["proxyProfileId"].as_str() != draft.proxy_profile_id.as_deref()
            || source["hostChain"] != json!(draft.host_chain) { return Ok(None); }
        let verified = self.verify_repair(draft)?;
        *self.pending_repair.lock().map_err(|_| invalid())? = verified.as_ref().map(|v| v.2.clone());
        Ok(verified.map(|(host, _, _)| host))
    }

    // Re-run the same graph checks as startup against the authoritative rows.
    // A draft alone cannot establish a route, credentials or execution policy.
    pub(super) fn verify_repair(&self, draft: &crate::models::Host)
        -> Result<Option<(crate::models::Host, Slots, String)>, DomainError>
    {
        let mut graph = json!({});
        let reader = self.db.startup()?;
        let mut malformed = false;
        for (name, field) in names().filter(|(_, f)| matches!(*f, "hosts" | "groupConfigs" | "proxyProfiles" | "identities" | "keys")) {
            if let Some(raw) = reader.projected(name, &mut malformed)? {
                graph[field] = serde_json::from_str(&raw).unwrap_or(Value::Null);
            }
        }
        let proxy = reader.projected(hosts::PROXY, &mut malformed)?;
        drop(reader);
        if malformed { return Ok(None); }
        let mut rows = graph["hosts"].as_array_mut().into_iter().flatten().filter(|r| r["id"] == draft.id);
        let Some(row) = rows.next() else { return Ok(None) };
        if rows.next().is_some() || row["group"].as_str() != draft.group.as_deref() { return Ok(None); }
        let original = format!("{:x}", Sha256::digest(row.to_string().as_bytes()));
        let mut candidate = draft.clone();
        let mut fields = crate::models::Host::recovery_fields(row);
        if let Some(port) = draft.port.filter(|&p| p > 0 && fields.get("port").is_some()) {
            fields["port"] = port.into();
        }
        candidate.extras.insert("recoveryFields".into(), fields);
        if !address_book::apply_repair(row, &candidate) { return Ok(None); }
        let target = json!([original, row["hostname"], row["port"]]);
        let fingerprint = format!("{:x}", Sha256::digest(target.to_string().as_bytes()));
        select(&self.fields, &mut graph, proxy.as_deref().map(str::trim).filter(|p| !p.is_empty()))?;
        let Some(row) = graph["hosts"].as_array_mut().into_iter().flatten().find(|r| r["id"] == draft.id) else { return Ok(None) };
        let mut selected = Value::Array(vec![row.take()]);
        let mut slots = Slots::new();
        unpack(&self.fields, "hosts", &mut selected, &mut slots)?;
        // Reopening an approved route is not a credential request. Keep the
        // slot marker so a failed read at connection time cannot fall back.
        for raw in slots.values() {
            if raw.starts_with("enc:") && !Fields::sealed(raw) { return Ok(None); }
        }
        let host: crate::models::Host = serde_json::from_value(selected[0].take()).map_err(|_| invalid())?;
        if host.desktop_execution_error().is_some() { return Ok(None); }
        Ok(Some((host, slots, fingerprint)))
    }

    fn change_slot(&self, key: &str, value: Option<String>) -> Result<(), DomainError> {
        let view = self.view.lock().map_err(|_| invalid())?;
        let mut slots = self.slots.lock().map_err(|_| invalid())?;
        if view["unverifiedRows"].as_object().into_iter().flat_map(|m| m.keys()).any(|id|
            HOST.iter().any(|(_, _, _, kind)| slot_name(kind, id) == key)) {
            // Bulk sync also clears absent slots. Permit only genuine no-ops.
            return if slots.get(key) == value.as_ref() { Ok(()) } else { Err(invalid()) };
        }
        let field = if key.starts_with("host:") {
            "hosts"
        } else if key.starts_with("key:") {
            "keys"
        } else {
            "identities"
        };
        self.dirty.lock().map_err(|_| invalid())?.insert(field);
        if let Some(value) = value {
            slots.insert(key.to_owned(), value);
        } else {
            slots.remove(key);
        }
        Ok(())
    }
}
impl Desktop {
    // The runtime slot addresses the original map of safeStorage fields by filename.
    fn decode_file_passphrases(&self, raw: &str) -> Result<DefaultKeyPassphraseFile, DomainError> {
        let encoded: BTreeMap<String, String> = serde_json::from_str(raw).map_err(|_| invalid())?;
        let mut file = DefaultKeyPassphraseFile::default();
        for (path, text) in encoded {
            if path.trim().is_empty() { return Err(invalid()); }
            file.entries.insert(path, self.fields.open(&text)?);
        }
        Ok(file)
    }

    fn shared_file_passphrases(&self) -> Result<Option<String>, DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        let Some(raw) = self.db.read(FILE_PASSPHRASES_STORAGE)? else { return Ok(None) };
        let file = self.decode_file_passphrases(&raw)?;
        serde_json::to_string(&file).map(Some).map_err(|_| invalid())
    }

    fn save_shared_file_passphrases(&self, file: DefaultKeyPassphraseFile) -> Result<(), DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        // Never overwrite an unreadable record, even on clear.
        if let Some(raw) = self.db.read(FILE_PASSPHRASES_STORAGE)? {
            self.decode_file_passphrases(&raw)?;
        }
        // Finish encrypting and validating the entire map before touching the DB.
        let mut encoded = BTreeMap::new();
        for (path, value) in file.entries {
            if path.trim().is_empty() { return Err(invalid()); }
            encoded.insert(path, self.fields.seal(&value)?);
        }
        let raw = serde_json::to_string(&encoded).map_err(|_| invalid())?;
        self.db.commit(&[(FILE_PASSPHRASES_STORAGE, Some(raw))])
    }
}
impl CredentialFields for Fields {
    fn protect(&self, text: &str) -> Result<String, DomainError> {
        self.seal(text)
    }
    fn reveal(&self, text: &str) -> Result<String, DomainError> {
        self.open(text)
    }
}
impl SecretStore for Desktop {
    fn protection_available(&self, refresh: bool) -> Option<bool> {
        self.fields.protection_available(refresh)
    }
    fn credential_fields(&self) -> Option<&dyn CredentialFields> {
        Some(&self.fields)
    }
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        if key == FILE_PASSPHRASES_SLOT { return self.shared_file_passphrases(); }
        if !is_slot(key) {
            return self.other.get_secret(key);
        }
        let value = self.slots.lock().map_err(|_| invalid())?.get(key).cloned();
        value.map(|s| self.fields.open(&s)).transpose()
    }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        if key == FILE_PASSPHRASES_SLOT {
            let file = serde_json::from_str(value).map_err(|_| invalid())?;
            return self.save_shared_file_passphrases(file);
        }
        if !is_slot(key) {
            return self.other.set_secret(key, value);
        }
        let sealed = self.fields.seal(value)?;
        self.change_slot(key, Some(sealed))
    }
    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        if key == FILE_PASSPHRASES_SLOT {
            return self.save_shared_file_passphrases(DefaultKeyPassphraseFile::default());
        }
        if !is_slot(key) {
            return self.other.delete_secret(key);
        }
        self.change_slot(key, None)
    }
}
const HOST: &[(&str, &str, &str, &str)] = &[
    ("", "password", "gpuiHostPassword", "password"),
    (
        "",
        "telnetPassword",
        "gpuiTelnetPassword",
        "telnet-password",
    ),
    (
        "/proxyConfig",
        "password",
        "gpuiHostProxyPassword",
        "proxy-password",
    ),
];
fn slots(field: &str) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    match field {
        "hosts" => HOST,
        "identities" => &[("", "password", "gpuiIdentityPassword", "identity")],
        "keys" => &[("", "passphrase", "savePassphrase", "passphrase")],
        _ => &[],
    }
}
fn inline(field: &str) -> &'static [&'static str] {
    match field {
        "keys" => &["/privateKey"],
        "hosts" => &["/totp/uri"],
        "groupConfigs" => &["/password", "/telnetPassword", "/proxyConfig/password"],
        "proxyProfiles" => &["/config/password"],
        _ => &[],
    }
}
fn identity<'a>(field: &str, row: &'a Value) -> Option<&'a str> {
    match field {
        "customGroups" | "noteGroups" | "snippetPackages" => row.as_str(),
        "groupConfigs" => row["path"].as_str(),
        _ => row["id"].as_str(),
    }.filter(|id| !id.trim().is_empty())
}

pub(super) fn duplicates(field: &str, rows: &[Value]) -> HashSet<String> {
    let mut seen = HashSet::new();
    rows.iter().filter_map(|row| identity(field, row))
        .filter(|id| !seen.insert(*id)).map(str::to_owned).collect()
}

impl Desktop {
    // A projection is not a serializable replacement for its source. Keep its
    // original position, including when the UI needed a synthetic id.
    pub(super) fn merge_hosts(&self, original: &Value, current: &Value, positions: &mut Value,
        new: &mut Value, saved: &Slots, restoring: bool) -> Result<Slots, DomainError> {
        let mut recovered = Slots::new();
        let mut raw = original.clone();
        let mut indexed = BTreeMap::new();
        let mut previous = BTreeMap::new();
        for before in current["hosts"].as_array().ok_or_else(invalid)? {
            let id = identity("hosts", before).ok_or_else(invalid)?;
            if let Some(i) = positions[id].as_u64() {
                indexed.insert(i as usize, id);
                previous.insert(id, before);
            }
        }
        let mut edits = BTreeMap::new();
        let mut ordinary = Vec::new();
        for row in new.as_array_mut().ok_or_else(invalid)?.drain(..) {
            let id = identity("hosts", &row).ok_or_else(invalid)?;
            if previous.contains_key(id) {
                if edits.insert(id.to_owned(), row).is_some() { return Err(invalid()); }
            } else {
                if row.get("gpuiUnverifiedHost").is_some() { return Err(invalid()); }
                ordinary.push(row);
            }
        }
        *new = Value::Array(ordinary);
        let mut retained = Vec::new();
        let mut removed = 0;
        for (&index, &id) in &indexed {
            let before = previous[id];
            let mut source = raw.get_mut(index).ok_or_else(invalid)?.take();
            let Some(row) = edits.remove(id) else {
                if restoring { return Err(invalid()); }
                removed += 1;
                continue;
            };
            let unresolved = row["gpuiUnverifiedHost"] == true;
            let mut allowed = before.clone();
            for key in ["label", "tags", "notes", "order", "pinned"] {
                if let Some(v) = row.get(key) { allowed[key] = v.clone(); }
                else { allowed.as_object_mut().unwrap().remove(key); }
            }
            if unresolved {
                if allowed != row { return Err(invalid()); }
            } else {
                if restoring || source["id"] != id { return Err(invalid()); }
                let candidate = serde_json::from_value(row.clone()).map_err(|_| invalid())?;
                let (verified, slots, fingerprint) = self.verify_repair(&candidate)?.ok_or_else(invalid)?;
                if self.pending_repair.lock().map_err(|_| invalid())?.take() != Some(fingerprint)
                    || serde_json::to_value(verified).map_err(|_| invalid())? != row { return Err(invalid()); }
                allowed["hostname"] = row["hostname"].clone();
                allowed["port"] = row["port"].clone();
                source["label"] = row["label"].clone();
                recovered.extend(slots);
            }
            apply_diff(&mut source, before, &allowed);
            retained.push((index - removed, id, unresolved, source));
        }
        let mut index = 0;
        raw.as_array_mut().ok_or_else(invalid)?.retain(|_| {
            let keep = !indexed.contains_key(&index);
            index += 1;
            keep
        });
        pack(&self.fields, "hosts", new, saved)?;
        preserve(&raw, &current["hosts"], "hosts", new)?;
        *positions = json!({});
        let output = new.as_array_mut().unwrap();
        for (index, id, unresolved, source) in retained {
            let index = index.min(output.len());
            if unresolved { positions[id] = index.into(); }
            output.insert(index, source);
        }
        Ok(recovered)
    }
}

impl FileVaultStore {
    /// Report current losses, including both UI and original IDs. A duplicate
    /// or absent ID cannot be reconciled by a remote per-ID merge.
    pub fn desktop_unread_hosts(root: &Path) -> Result<(HashSet<String>, bool), DomainError> {
        let Some(data) = active(root) else { return Ok(Default::default()) };
        let view = data.view.lock().map_err(|_| invalid())?;
        let mut unread = HashSet::new();
        let mut complete = HashSet::new();
        let payload: SyncPayload = serde_json::from_value(json!({
            "hosts":view["hosts"], "groupConfigs":view["groupConfigs"], "proxyProfiles":view["proxyProfiles"],
            "keys":[], "snippets":[], "customGroups":[]
        })).map_err(|_| invalid())?;
        for host in payload.hosts {
            if host.desktop_execution_error().is_some() { unread.insert(host.id); }
            else { complete.insert(host.id); }
        }
        let Some(raw) = data.db.read("netcatty_hosts_v1")? else { return Ok((unread, false)) };
        drop(view);
        let Ok(rows) = serde_json::from_str::<Vec<Value>>(&raw) else { return Ok((unread, true)) };
        // On Linux the reader shares one noninteractive keyring lookup across the batch.
        #[cfg(target_os = "linux")]
        let mut readable = data.fields.inline_reader();
        #[cfg(not(target_os = "linux"))]
        let readable = |s: &str| data.fields.open_without_prompt(s).is_ok_and(|v| !v.is_empty());
        let mut ambiguous = false;
        let mut seen = HashSet::new();
        for mut row in rows {
            let Some(id) = identity("hosts", &row).map(str::to_owned) else { ambiguous = true; continue };
            if !seen.insert(id.clone()) { ambiguous = true; unread.insert(id); continue; }
            if !complete.contains(&id) || address_book::same_profile::repair_options(&mut row, false)
                || HOST.iter().any(|(parent, key, _, _)| row.pointer(parent).and_then(|v| v[*key].as_str())
                    .is_some_and(|s| !s.is_empty() && !readable(s))) {
                unread.insert(id);
            }
        }
        Ok((unread, ambiguous))
    }
}

// Only selected records may populate runtime slots. Keep the original LevelDB
// values as the authoritative copy of everything outside this projection.
pub(super) fn select(fields: &Fields, view: &mut Value, proxy: Option<&str>) -> Result<(bool, bool), DomainError> {
    let original: Vec<_> = names().filter_map(|(_, field)| {
        Some((field, view.get(field)?.as_array().map(Vec::len)))
    }).collect();
    let mut repaired = false;
    let mut readable = fields.inline_reader();
    let unknown_groups = view.get("groupConfigs").is_some_and(|v| !v.is_array());
    for (_, field) in names() {
        let Some(value) = view.get_mut(field) else { continue };
        let mut accepted = Vec::new();
        if let Value::Array(rows) = value.take() {
            let repeated = duplicates(field, &rows);
            for mut row in rows {
                let Some(id) = identity(field, &row) else { continue };
                let mut valid = !repeated.contains(id);
                // Deferred slots must not prompt for Keychain access just to
                // display a host. Inline values are opened before attachment.
                for &(parent, name, _, _) in slots(field) {
                    if let Some(v) = row.pointer(parent).and_then(|v| v.get(name)) {
                        valid &= v.is_null() || v.as_str().is_some_and(|s| !s.starts_with("enc:") || Fields::sealed(s));
                    }
                }
                for text in inline(field).iter().filter_map(|path| row.pointer(path)) {
                    if !text.is_null() {
                        valid &= match text.as_str() {
                            Some(raw) => readable(raw),
                            None => false,
                        };
                    }
                }
                if !valid {
                    if field == "groupConfigs" {
                        // A rejected parent must still block its entire route branch.
                        accepted.push(json!({"path":id, "proxyConfig":false}));
                    }
                    continue;
                }
                if !matches!(field, "hosts" | "groupConfigs" | "proxyProfiles" | "portForwardingRules") {
                    if let Some(map) = row.as_object_mut() {
                        if field == "knownHosts" {
                            map.entry("keyType").or_insert_with(|| "".into());
                            map.entry("discoveredAt").or_insert_with(|| 0.into());
                        }
                        map.retain(|key, v| {
                            let keep = v.is_null() || match (field, key.as_str()) {
                                ("notes" | "snippets", "tags") | ("notes", "linkedHostIds") => v.as_array_mut().is_some_and(|a| {
                                    let count = a.len();
                                    a.retain(Value::is_string);
                                    repaired |= a.len() != count;
                                    true
                                }),
                                ("notes", "isPinned") => v.is_boolean(),
                                ("notes", "group") | ("snippets", "description" | "package" | "shortkey")
                                | ("knownHosts", "convertedToHostId") => v.is_string(),
                                ("keys", "keySize") => v.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
                                ("knownHosts", "lastSeen") | ("notes" | "snippets" | "identities" | "keys" | "knownHosts", "order") => v.is_i64(),
                                _ => true,
                            };
                            repaired |= !keep && matches!(key.as_str(), "tags" | "linkedHostIds" | "description" | "group" | "package");
                            keep
                        });
                    }
                    let Ok(mut model) = serde_json::from_value::<SyncPayload>(json!({(field):[row]})) else { continue };
                    if model.keys.iter().any(|key| match key.source {
                        crate::models::KeySource::Reference => key.category != crate::models::KeyCategory::Key || !key.private_key.is_empty()
                            || !key.file_path.as_deref().is_some_and(address_book::valid_reference_path),
                        _ => key.private_key.is_empty(),
                    }) { continue; }
                    if crate::credentials::normalize_known_hosts(&mut model.known_hosts) {
                        row = serde_json::to_value(&model.known_hosts[0]).map_err(|_| invalid())?;
                    }
                    if model.known_hosts.iter().any(|pin| pin.hostname.trim().is_empty() || pin.port == 0
                        || pin.key_type.trim().is_empty() || pin.public_key.trim().is_empty()) {
                        continue;
                    }
                }
                accepted.push(row);
            }
        }
        *value = Value::Array(accepted);
    }
    if let Some(pins) = view.get_mut("knownHosts").and_then(Value::as_array_mut) {
        let selector = |pin: &Value| (pin["hostname"].as_str().unwrap().trim().to_lowercase(),
            pin["port"].as_u64().unwrap(), pin["keyType"].as_str().unwrap().to_owned());
        let mut seen = HashSet::new();
        let conflicts: HashSet<_> = pins.iter().map(selector).filter(|k| !seen.insert(k.clone())).collect();
        pins.retain(|pin| !conflicts.contains(&selector(pin)));
    }
    let keys = view["keys"].as_array().into_iter().flatten()
        .filter_map(|row| row["id"].as_str().map(str::to_owned)).collect::<HashSet<_>>();
    let known_key = |id: &Value| id.is_null() || id == "" || id.as_str().is_some_and(|s| keys.contains(s));
    if let Some(rows) = view.get_mut("identities").and_then(Value::as_array_mut) {
        rows.retain(|row| known_key(&row["keyId"]) && (row["authMethod"] == "password"
            || row["keyId"].as_str().is_some_and(|id| !id.is_empty())));
    }
    let mut checked = SyncPayload::default();
    if let Some(rows) = view.get("identities") {
        checked.identities = serde_json::from_value(rows.clone()).map_err(|_| invalid())?;
    }
    let identities = checked.identities.iter().map(|i| i.id.as_str()).collect::<HashSet<_>>();
    let resolved = |row: &Value| known_key(&row["identityFileId"])
        && [&row["identityId"], &row["telnetIdentityId"], &row["rdpConfig"]["identityId"],
            &row["vncConfig"]["identityId"]].iter().all(|id| id.is_null() || *id == ""
            || id.as_str().is_some_and(|id| identities.contains(id)))
        && (["identityFileId", "identityId"].iter().any(|key| row[*key].as_str().is_some_and(|v| !v.is_empty()))
            || match row["authMethod"].as_str() {
                Some("certificate") => false,
                Some("key") => row["identityFilePaths"].as_array().is_some_and(|paths| !paths.is_empty()),
                _ => true,
            });
    let mut take = |field: &str| match view[field].take() {
        Value::Array(rows) => rows,
        _ => vec![],
    };
    let mut hosts = take("hosts");
    hosts.retain(resolved);
    let mut groups = if unknown_groups { vec![Value::Null] } else { take("groupConfigs") };
    for group in groups.iter_mut().filter(|g| !resolved(g)) {
        group["proxyConfig"] = false.into();
    }
    let report = address_book::transfer_same_profile(&mut checked, hosts, groups, vec![], take("proxyProfiles"), proxy);
    address_book::retain_resolved(&mut checked, proxy);
    let missing_proxy = proxy.is_some_and(|id| !checked.proxy_profiles.iter().any(|p| p.id == id));
    let mut forwards = take("portForwardingRules");
    // The shared vault also stores unfinished rules with no assigned host.
    // Keep these editable, but only when they cannot start or reconnect.
    let mut drafts = Vec::new();
    forwards.retain(|row| {
        if row["hostId"].is_null() && row["autoStart"] != true && row["autoReconnect"] != true {
            if let Ok(rule) = serde_json::from_value::<crate::models::PortForwardRule>(row.clone()) {
                drafts.push(crate::credentials::to_persisted_port_forwarding_rule(&rule));
            }
            return false;
        }
        true
    });
    // Reopening this device’s own vault preserves the user’s saved choice.
    let skipped = address_book::forwards::transfer_same_profile(&mut checked, forwards, |_| true);
    checked.port_forwarding_rules.extend(drafts);
    view["hosts"] = serde_json::to_value(checked.hosts).map_err(|_| invalid())?;
    view["groupConfigs"] = serde_json::to_value(checked.group_configs).map_err(|_| invalid())?;
    view["proxyProfiles"] = serde_json::to_value(checked.proxy_profiles).map_err(|_| invalid())?;
    view["portForwardingRules"] = serde_json::to_value(checked.port_forwarding_rules).map_err(|_| invalid())?;
    let mut host_loss = report.skipped_hosts > 0;
    let mut other_loss = repaired || missing_proxy || report.skipped_group_configs > 0
        || report.skipped_proxies > 0 || skipped > 0;
    for (field, count) in original {
        if count != view[field].as_array().map(Vec::len) {
            if field == "hosts" && count.is_some() {
                host_loss = true;
            } else {
                other_loss = true;
            }
        }
    }
    Ok((host_loss, other_loss))
}

// Materialize referenced values only for the encrypted protective snapshot.
// Never let the backup silently depend on the current value of a mutable slot.
pub(super) fn backup_values(
    fields: &Fields, field: &str, rows: &mut Value, saved: &Slots,
) -> Result<(), DomainError> {
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        let id = row["id"].as_str().ok_or_else(invalid)?.to_owned();
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            if map.get(marker).and_then(Value::as_bool) != Some(true) {
                continue;
            }
            if let Some(raw) = saved.get(&slot_name(kind, &id)) {
                map.insert(name.into(), fields.open(raw)?.into());
            } else if kind != "passphrase" {
                return Err(invalid());
            }
            if kind != "passphrase" {
                map.remove(marker);
            }
        }
    }
    Ok(())
}

pub(super) fn unpack(
    fields: &Fields,
    field: &str,
    rows: &mut Value,
    saved: &mut Slots,
) -> Result<(), DomainError> {
    let mut seen = HashSet::new();
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        if slots(field).is_empty() && inline(field).is_empty() {
            continue;
        }
        let id = row[if field == "groupConfigs" {
            "path"
        } else {
            "id"
        }]
        .as_str()
        .ok_or_else(invalid)?
        .to_owned();
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(invalid());
        }
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            if kind != "passphrase" {
                map.remove(marker);
            }
            if let Some(value) = map.remove(name).filter(|v| !v.is_null()) {
                let raw = value.as_str().ok_or_else(invalid)?;
                if !raw.is_empty() {
                    saved.insert(slot_name(kind, &id), raw.into());
                    map.insert(marker.into(), true.into());
                }
            }
        }
        for pointer in inline(field) {
            if let Some(Value::String(text)) = row.pointer_mut(pointer) {
                *text = fields.open(text)?;
            }
        }
    }
    Ok(())
}
pub(super) fn pack(
    fields: &Fields,
    field: &str,
    rows: &mut Value,
    saved: &Slots,
) -> Result<(), DomainError> {
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        if slots(field).is_empty() && inline(field).is_empty() {
            continue;
        }
        let id = row[if field == "groupConfigs" {
            "path"
        } else {
            "id"
        }]
        .as_str()
        .ok_or_else(invalid)?
        .to_owned();
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            let use_saved = map.get(marker).and_then(Value::as_bool) == Some(true);
            if kind != "passphrase" {
                map.remove(marker);
            }
            if let Some(Value::String(text)) = map.get_mut(name) {
                *text = fields.seal(text)?;
            } else if use_saved {
                if let Some(raw) = saved.get(&slot_name(kind, &id)) {
                    map.insert(name.into(), raw.clone().into());
                } else if kind != "passphrase" {
                    return Err(invalid());
                }
            }
        }
        for pointer in inline(field) {
            if let Some(Value::String(text)) = row.pointer_mut(pointer) {
                *text = fields.seal(text)?;
            }
        }
    }
    Ok(())
}

// The native model supplies defaults on read. Do not add them to old records
// when editing another field (or discard opaque fields from newer Electron builds).
pub(super) fn preserve(old: &Value, visible: &Value, field: &str, new: &mut Value) -> Result<(), DomainError> {
    let raw = old.as_array().ok_or_else(invalid)?;
    let previous = visible.as_array().into_iter().flatten()
        .filter_map(|row| Some((identity(field, row)?, row))).collect::<BTreeMap<_, _>>();
    let output = new.as_array_mut().ok_or_else(invalid)?;
    let mut positions = BTreeMap::new();
    for (i, item) in output.iter().enumerate() {
        let id = identity(field, item).ok_or_else(invalid)?;
        if positions.insert(id.to_owned(), i).is_some() { return Err(invalid()); }
    }
    let mut hidden = Vec::new();
    for (i, source) in raw.iter().enumerate() {
        let id = identity(field, source);
        let target = id.and_then(|id| positions.get(id));
        let Some(before) = id.and_then(|id| previous.get(id)) else {
            if target.is_some() { return Err(invalid()); }
            hidden.push((i, source.clone()));
            continue;
        };
        if let Some(&index) = target {
            // Compare like with like: old ciphertext, never slot markers or
            // decrypted inline values, against the newly packed record.
            let mut model = (*before).clone();
            if field == "portForwardingRules" && model["hostId"] != output[index]["hostId"] {
                // A missing target masks saved automatic actions in the editor.
                // Compare with the raw flags when assigning a different target.
                for key in ["autoStart", "autoReconnect"] {
                    if let Some(value) = source.get(key) {
                        model[key] = value.clone();
                    }
                }
            }
            for &(parent, name, marker, kind) in slots(field) {
                if let Some(map) = model.pointer_mut(parent).and_then(Value::as_object_mut) {
                    if kind != "passphrase" { map.remove(marker); }
                    if let Some(text) = source.pointer(parent).and_then(|v| v.get(name)) {
                        map.insert(name.into(), text.clone());
                    }
                }
            }
            for path in inline(field) {
                if let (Some(text), Some(old)) = (model.pointer_mut(path), source.pointer(path)) {
                    *text = old.clone();
                }
            }
            let mut result = source.clone();
            apply_diff(&mut result, &model, &output[index]);
            output[index] = result;
        }
    }
    if !hidden.is_empty() {
        let mut edits = std::mem::take(output).into_iter();
        for (index, row) in hidden {
            output.extend(edits.by_ref().take(index.saturating_sub(output.len())));
            output.push(row);
        }
        output.extend(edits);
    }
    Ok(())
}
fn apply_diff(raw: &mut Value, before: &Value, after: &Value) {
    if before == after {
        return;
    }
    if let (Some(original), Some(old), Some(new)) =
        (raw.as_object_mut(), before.as_object(), after.as_object())
    {
        for key in old.keys().filter(|key| !new.contains_key(*key)) {
            original.remove(key);
        }
        for (key, value) in new {
            if old.get(key) == Some(value) {
                continue;
            }
            if let (Some(target), Some(previous)) = (original.get_mut(key), old.get(key)) {
                apply_diff(target, previous, value);
            } else {
                original.insert(key.clone(), value.clone());
            }
        }
    } else {
        *raw = after.clone()
    }
}
