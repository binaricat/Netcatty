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
        let verified = self.verify_repair(draft)?;
        *self.pending_repair.lock().map_err(|_| invalid())? = verified.as_ref().map(|v| v.2.clone());
        Ok(verified.map(|(host, _, _)| host))
    }

    // Re-run the same graph checks as startup against the authoritative rows.
    // A draft alone cannot establish a route, credentials or execution policy.
    pub(super) fn verify_repair(&self, draft: &crate::models::Host)
        -> Result<Option<(crate::models::Host, Slots, String)>, DomainError>
    {
        let Some((key, source)) = self.recovery.iter().find(|(_, row)| row["id"] == draft.id) else { return Ok(None) };
        if source["proxyProfileId"].as_str() != draft.proxy_profile_id.as_deref()
            || source["hostChain"] != json!(draft.host_chain) { return Ok(None); }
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
        if &original != key { return Ok(None); }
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
        // Local repairs may use but never replace an original credential.
        let mut slots = self.slots.lock().map_err(|_| invalid())?;
        if self.recovery.iter().any(|(_, row)| row["id"].as_str().is_some_and(|id|
            HOST.iter().any(|(_, _, _, kind)| slot_name(kind, id) == key))) {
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
    // The Electron map stores individual safeStorage ciphertexts keyed by
    // filename. The native runtime expects a protected map under one slot.
    // Bridge the two so an SSH file's remembered passphrase survives both
    // entering and leaving a shared desktop profile.
    fn decode_file_passphrases(&self, raw: &str) -> Result<DefaultKeyPassphraseFile, DomainError> {
        let encoded: BTreeMap<String, String> = serde_json::from_str(raw).map_err(|_| invalid())?;
        let mut file = DefaultKeyPassphraseFile::default();
        for (path, text) in encoded {
            if path.trim().is_empty() { return Err(invalid()); }
            file.entries.insert(path, self.fields.open(&text)?);
        }
        Ok(file)
    }

    fn merge_legacy_file_passphrases(
        file: &mut DefaultKeyPassphraseFile, legacy: Option<&str>,
    ) -> Result<(), DomainError> {
        if let Some(raw) = legacy {
            let old: DefaultKeyPassphraseFile = serde_json::from_str(raw).map_err(|_| invalid())?;
            let home = dirs::home_dir().map(|p| p.to_string_lossy().into_owned());
            for (path, text) in old.entries {
                if path.trim().is_empty() { return Err(invalid()); }
                // Older GPUI previews stored this map in native credentials.
                // Never silently replace a conflicting remembered password.
                if let Some(current) = file.load(&path, home.as_deref()) {
                    if current != text {
                        return Err(DomainError::SecretStore(
                            "Saved SSH file passphrases differ between desktop and native storage. Reconcile them before retrying.".into(),
                        ));
                    }
                } else {
                    file.entries.insert(path, text);
                }
            }
        }
        Ok(())
    }

    fn shared_file_passphrases(&self) -> Result<Option<String>, DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        let legacy = self.other.get_secret(FILE_PASSPHRASES_SLOT)?;
        let raw = self.db.read(FILE_PASSPHRASES_STORAGE)?;
        if raw.is_none() && legacy.is_none() { return Ok(None); }
        let mut file = raw.as_deref().map(|raw| self.decode_file_passphrases(raw))
            .transpose()?.unwrap_or_default();
        Self::merge_legacy_file_passphrases(&mut file, legacy.as_deref())?;
        serde_json::to_string(&file).map(Some).map_err(|_| invalid())
    }

    fn save_shared_file_passphrases(&self, file: DefaultKeyPassphraseFile) -> Result<(), DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        // A corrupt/unreadable or conflicting prior record is not permission
        // to overwrite it. Retain the exact encrypted source for rollback.
        let previous = self.db.read(FILE_PASSPHRASES_STORAGE)?;
        let legacy = self.other.get_secret(FILE_PASSPHRASES_SLOT)?;
        let mut existing = previous.as_deref().map(|raw| self.decode_file_passphrases(raw))
            .transpose()?.unwrap_or_default();
        Self::merge_legacy_file_passphrases(&mut existing, legacy.as_deref())?;
        // Finish encrypting and validating the entire map before touching the DB.
        let mut encoded = BTreeMap::new();
        for (path, value) in file.entries {
            if path.trim().is_empty() { return Err(invalid()); }
            encoded.insert(path, self.fields.seal(&value)?);
        }
        let raw = serde_json::to_string(&encoded).map_err(|_| invalid())?;
        self.db.commit(&[(FILE_PASSPHRASES_STORAGE, Some(raw))])?;
        // Remove the legacy copy only after the compatible ciphertext is durable.
        // If that removal fails, restore the previous Electron representation.
        if legacy.is_some() {
            if let Err(error) = self.other.delete_secret(FILE_PASSPHRASES_SLOT) {
                self.db.commit(&[(FILE_PASSPHRASES_STORAGE, previous)])?;
                return Err(error);
            }
        }
        Ok(())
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

// A local overlay is never a Host deserialization source. Only copy display
// fields onto a fresh projection; in particular, never accept credential slots.
const EDITABLE: [&str; 9] = ["label", "hostname", "username", "tags", "notes", "group",
    "pinned", "order", "port"];

pub(super) fn edited_draft(source: &Value, edits: &Value) -> Value {
    let mut draft = source.clone();
    for key in EDITABLE {
        let Some(value) = edits.get(key) else { continue };
        if matches!(key, "notes" | "group" | "order" | "pinned" | "port") && value.is_null() {
            draft.as_object_mut().unwrap().remove(key);
            continue;
        }
        let valid = match key {
            "order" => value.is_i64(),
            "pinned" => value.is_boolean(),
            "port" => value.as_u64().is_some_and(|p| p <= u16::MAX as u64),
            "tags" => value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            _ => value.is_string(),
        };
        if valid { draft[key] = value.clone(); }
    }
    draft
}

pub(super) fn draft_changes(source: &Value, row: &Value) -> Result<Value, DomainError> {
    let mut edits = json!({});
    for key in EDITABLE {
        if row.get(key) != source.get(key) { edits[key] = row[key].clone(); }
    }
    if edited_draft(source, &edits) != *row { return Err(invalid()); }
    Ok(edits)
}

// Reconstruct only the requested correction. The caller compares the entire
// proposed host, including credential markers, with a fresh graph validation.
pub(super) fn repair_candidate(source: &Value, row: &Value, edits: &Value) -> Result<Value, DomainError> {
    let mut draft = edited_draft(source, edits);
    for key in ["label", "hostname", "tags", "notes"] {
        if let Some(value) = row.get(key) { draft[key] = value.clone(); }
        else { draft.as_object_mut().ok_or_else(invalid)?.remove(key); }
    }
    if edits["approved"].is_null() && row["port"].is_u64() {
        draft["port"] = row["port"].clone();
    }
    Ok(draft)
}

impl Desktop {
    pub(super) fn replace_repaired_slots(&self, slots: &mut Slots, recovered: Slots) {
        for (_, source) in &self.recovery {
            if let Some(id) = source["id"].as_str() {
                for &(_, _, _, kind) in HOST { slots.remove(&slot_name(kind, id)); }
            }
        }
        slots.extend(recovered);
    }
}

// Only selected records may populate runtime slots. Keep the original LevelDB
// values as the authoritative copy of everything outside this projection.
pub(super) fn select(fields: &Fields, view: &mut Value, proxy: Option<&str>) -> Result<bool, DomainError> {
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
    Ok(repaired || missing_proxy || report.skipped_hosts > 0 || report.skipped_group_configs > 0
        || report.skipped_proxies > 0 || skipped > 0
        || original.into_iter().any(|(field, count)| count != view[field].as_array().map(Vec::len)))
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
