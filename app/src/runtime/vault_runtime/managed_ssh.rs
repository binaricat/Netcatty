//! User-selected, device-local OpenSSH sources. Only the local registration can authorize a file update.
#[cfg(test)]
mod source_tests;
mod reselect;
pub(crate) use reselect::ManagedSelection;
use super::*;
use netcatty_domain::importers::{merge_managed_ssh_config, serialize_ssh_hosts};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io::Write, path::Path};

#[derive(Clone, Serialize, Deserialize)]
struct RegisteredFile {
    claim: PathBuf,
    path: PathBuf,
    saved: String,
    #[serde(default)]
    initial: Option<String>,
}

type Registry = BTreeMap<String, RegisteredFile>;
fn io_error(e: impl std::fmt::Display) -> DomainError {
    DomainError::Storage(e.to_string())
}

fn replace(
    path: &Path,
    bytes: &[u8],
    permissions: Option<std::fs::Permissions>,
) -> Result<(), DomainError> {
    let parent = path
        .parent()
        .ok_or_else(|| io_error("Invalid managed file location"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    if let Some(mode) = permissions {
        temp.as_file().set_permissions(mode).map_err(io_error)?;
    }
    temp.write_all(bytes).map_err(io_error)?;
    temp.as_file().sync_all().map_err(io_error)?;
    temp.persist(path).map_err(io_error)?;
    Ok(())
}

fn decode_config(bytes: &[u8]) -> String {
    let (encoding, skip) = encoding_rs::Encoding::for_bom(bytes).unwrap_or((encoding_rs::UTF_8, 0));
    encoding
        .decode_without_bom_handling(&bytes[skip..])
        .0
        .into_owned()
}

fn encode_config(text: &str, original: &[u8]) -> Vec<u8> {
    if original.starts_with(&[0xff, 0xfe]) || original.starts_with(&[0xfe, 0xff]) {
        let little = original[0] == 0xff;
        let mut bytes = original[..2].to_vec();
        for word in text.encode_utf16() {
            bytes.extend(if little {
                word.to_le_bytes()
            } else {
                word.to_be_bytes()
            });
        }
        return bytes;
    }
    let mut bytes = Vec::new();
    if original.starts_with(&[0xef, 0xbb, 0xbf]) {
        bytes.extend([0xef, 0xbb, 0xbf]);
    }
    bytes.extend(text.as_bytes());
    bytes
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn registry_path(root: &Path) -> PathBuf {
    root.join("managed-ssh-files.json")
}
fn read_registry(root: &Path) -> Result<Registry, DomainError> {
    match std::fs::read(registry_path(root)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io_error),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::new()),
        Err(e) => Err(io_error(e)),
    }
}
fn save_registry(root: &Path, registry: &Registry) -> Result<(), DomainError> {
    replace(
        &registry_path(root),
        &serde_json::to_vec(registry).map_err(io_error)?,
        None,
    )
}

pub(super) fn registry_lock(root: &Path) -> Result<std::fs::File, DomainError> {
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("managed-ssh-files.lock"))
        .map_err(io_error)?;
    file.lock().map_err(io_error)?;
    Ok(file)
}

/// The registry is local authority to write external files. Reset revokes
/// that authority before publishing an empty vault, under the same lock order
/// as import/unmanage. Never open any of the registered SSH paths themselves.
pub(super) struct ResetRegistration {
    _lock: std::fs::File,
    path: PathBuf,
    previous: Option<Vec<u8>>,
}

impl ResetRegistration {
    pub(super) fn lock(root: &Path) -> Result<Self, DomainError> {
        Ok(Self {
            _lock: registry_lock(root)?,
            path: registry_path(root),
            previous: None,
        })
    }

    pub(super) fn revoke(&mut self) -> Result<(), DomainError> {
        match std::fs::symlink_metadata(&self.path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(io_error("Invalid managed SSH registry")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_error(e)),
        }
        let previous = std::fs::read(&self.path).map_err(io_error)?;
        replace(&self.path, b"{}", None)?;
        self.previous = Some(previous);
        Ok(())
    }

    pub(super) fn rollback(&self) -> Result<(), DomainError> {
        if let Some(bytes) = &self.previous {
            replace(&self.path, bytes, None)?;
        }
        Ok(())
    }
}

fn endpoint(h: &Host) -> (String, String, Option<u16>, String) {
    (
        h.protocol
            .as_ref()
            .map(DomainProto::as_str)
            .unwrap_or("ssh")
            .to_lowercase(),
        h.hostname.to_lowercase(),
        h.port,
        h.username.to_lowercase(),
    )
}

fn group_name(path: &Path, p: &SyncPayload) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let base = format!("{stem} - Managed");
    let groups: std::collections::HashSet<_> = p
        .custom_groups
        .iter()
        .map(String::as_str)
        .chain(p.hosts.iter().filter_map(|h| h.group.as_deref()))
        .chain(
            p.extras
                .get("managedSources")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v["groupName"].as_str()),
        )
        .collect();
    if !groups.contains(base.as_str()) {
        return base;
    }
    (1..)
        .map(|i| format!("{base} ({i})"))
        .find(|s| !groups.contains(s.as_str()))
        .unwrap()
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ManagedSshSource {
    pub id: String,
    pub kind: String,
    pub group: String,
    pub path: String,
}

impl ManagedSshSource {
    pub fn for_groups(payload: &SyncPayload, groups: &[String]) -> Vec<Self> {
        payload
            .extras
            .get("managedSources")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let group = s["groupName"].as_str()?;
                if !groups.iter().any(|r| {
                    !r.is_empty()
                        && (group == r
                            || group
                                .strip_prefix(r.as_str())
                                .is_some_and(|tail| tail.starts_with('/')))
                }) {
                    return None;
                }
                Some(Self {
                    id: s["id"].as_str()?.into(),
                    kind: s["type"].as_str().unwrap_or("ssh_config").into(),
                    group: group.into(),
                    path: s["filePath"].as_str()?.into(),
                })
            })
            .collect()
    }
}

pub(super) struct ClearedFile {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
    mode: std::fs::Permissions,
}

impl ClearedFile {
    pub(super) fn restore(&self) -> Result<(), DomainError> {
        if std::fs::symlink_metadata(&self.path)
            .map_err(io_error)?
            .is_file()
            && std::fs::read(&self.path).map_err(io_error)? == self.after
        {
            return replace(&self.path, &self.before, Some(self.mode.clone()));
        }
        Err(io_error(format!(
            "File changed during recovery: {}",
            self.path.display()
        )))
    }
}

pub(super) fn clear_selected_files(
    root: &Path,
    sources: &[ManagedSshSource],
    backup: &mut Vec<ClearedFile>,
) -> Result<(), DomainError> {
    if sources.is_empty() {
        return Ok(());
    }
    let registry = read_registry(root)?;
    let mut plan = Vec::new();
    for source in sources {
        let entry = registry
            .get(&source.id)
            .filter(|e| e.claim == Path::new(&source.path))
            .ok_or_else(|| {
                io_error("The linked SSH config has not been selected on this device")
            })?;
        entry.verify_target()?;
        let meta = std::fs::symlink_metadata(&entry.path).map_err(io_error)?;
        if !meta.is_file() {
            return Err(io_error(
                "The selected SSH config is no longer a regular file",
            ));
        }
        let before = std::fs::read(&entry.path).map_err(io_error)?;
        if entry
            .initial
            .as_ref()
            .is_some_and(|hash| *hash != digest(&before))
        {
            return Err(io_error("The SSH config changed since it was selected"));
        }
        let text = decode_config(&before);
        let after = encode_config(&merge_managed_ssh_config(&text, &[], &[])?, &before);
        if before != after {
            plan.push(ClearedFile {
                path: entry.path.clone(),
                before,
                after,
                mode: meta.permissions(),
            });
        }
    }
    for item in plan {
        if !std::fs::symlink_metadata(&item.path)
            .map_err(io_error)?
            .is_file()
            || std::fs::read(&item.path).map_err(io_error)? != item.before
        {
            return Err(io_error("The linked SSH config changed during deletion"));
        }
        replace(&item.path, &item.after, Some(item.mode.clone()))?;
        backup.push(item);
    }
    Ok(())
}

impl VaultRuntime {
    /// Register a path supplied by the native open dialog. Reopening the same path never steals another source.
    #[cfg(test)]
    pub fn import_managed_ssh(
        &mut self,
        path: &Path,
        source: &str,
        group: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let parsed = OpenSshConfigImporter::default().import_str(source)?;
        let selection = ManagedSelection::read(path)?;
        if selection.text() != source {return Err(io_error("The selected SSH config changed during import."));}
        self.commit_managed_ssh(selection, group, parsed).map(|(result, _)| result)
    }

    pub(crate) fn commit_managed_ssh(
        &mut self,
        selection: ManagedSelection,
        group: Option<&str>,
        parsed: VaultImportResult,
    ) -> Result<(VaultImportResult, Option<String>), DomainError> {
        let path = &selection.path;
        let canonical = &selection.canonical;
        let root = self.root_dir().to_owned();
        let _lock = registry_lock(&root)?;
        let mut registry = read_registry(&root)?;
        let current = self.store.load_snapshot()?;
        let claims = current
            .payload
            .extras
            .get("managedSources")
            .and_then(|v| v.as_array());
        registry.retain(|id, _| {
            claims.is_some_and(|rows| rows.iter().any(|r| r["id"].as_str() == Some(id)))
        });
        let id = Uuid::new_v4().to_string();
        let mut result = VaultImportResult {
            warnings: parsed.warnings,
            stats: parsed.stats,
            ..Default::default()
        };
        let mut restored = None;
        let outcome = self.store.edit_snapshot_if_changed(|snap| {
            let p = &mut snap.payload;
            selection.verify()?;
            restored = selection.reselect(p, &mut registry, &root)?;
            if restored.is_some() {
                return Ok(false);
            }
            let dest = group.map(str::to_owned).unwrap_or_else(|| group_name(path, p));
            let present: HashMap<_, _> = p.hosts.iter().map(|h| (endpoint(h), h.id.clone())).collect();
            let imported: std::collections::HashSet<_> = parsed.hosts.iter().map(endpoint).collect();
            let remap: HashMap<_, _> = parsed.hosts.iter().filter_map(|h| {
                present.get(&endpoint(h)).map(|id| (h.id.clone(), id.clone()))
            }).collect();
            // Source IDs are device-local. Legacy/migrated vaults may still
            // carry dangling IDs. Explicitly selecting a matching SSH config
            // can recover those hosts, without taking a host that belongs to
            // any source still claimed by the current persisted vault.
            let claimed: std::collections::HashSet<_> = p.extras.get("managedSources")
                .and_then(|rows| rows.as_array()).into_iter().flatten()
                .filter_map(|row| row["id"].as_str()).collect();
            for h in &mut p.hosts {
                if h.managed_source_id.as_deref().is_none_or(|id| !claimed.contains(id))
                    && imported.contains(&endpoint(h)) {
                    h.group = Some(dest.clone());
                    h.managed_source_id = Some(id.clone());
                    h.label.retain(|c| !c.is_whitespace());
                    result.hosts.push(h.clone());
                }
            }
            for mut h in parsed.hosts.iter().filter(|h| !present.contains_key(&endpoint(h))).cloned() {
                h.managed_source_id = Some(id.clone());
                h.group = Some(dest.clone());
                h.label.retain(|c| !c.is_whitespace());
                if let Some(chain) = &mut h.host_chain {
                    for hop in &mut chain.host_ids {
                        if let Some(existing) = remap.get(hop) {
                            *hop = existing.clone();
                        }
                    }
                }
                let h = sanitize_host(h);
                result.hosts.push(h.clone());
                p.hosts.push(h);
            }
            if !result.hosts.is_empty() {
                if !p.custom_groups.contains(&dest) {
                    p.custom_groups.push(dest.clone());
                }
                result.groups.push(dest.clone());
                let sources = p.extras.entry("managedSources".to_string())
                    .or_insert_with(|| serde_json::json!([])).as_array_mut()
                    .ok_or_else(|| io_error("Invalid managed source list"))?;
                sources.push(serde_json::json!({"id":id,"type":"ssh_config","filePath":canonical,"groupName":dest,"lastSyncedAt":Utc::now().timestamp_millis()}));
                p.synced_at = Utc::now().timestamp_millis();
                registry.insert(id.clone(), RegisteredFile {
                    claim: canonical.clone(), path: canonical.clone(), saved: String::new(), initial: Some(digest(&selection.bytes)),
                });
                save_registry(&root, &registry)?;
            }
            Ok(!result.hosts.is_empty())
        });
        if let Err(e) = outcome {
            if registry.remove(&id).is_some() {
                save_registry(&root, &registry)?;
            }
            return Err(e);
        }
        self.snapshot = outcome?.into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok((result, restored))
    }

    pub fn unmanage_ssh_group(&mut self, group: &str) -> Result<bool, DomainError> {
        let root = self.root_dir().to_owned();
        let _lock = registry_lock(&root)?;
        let mut removed = None;
        let mut committed = None;
        self.store.edit_snapshot(|s| {
            if let Some(sources) = s
                .payload
                .extras
                .get_mut("managedSources")
                .and_then(|v| v.as_array_mut())
            {
                if let Some(index) = sources
                    .iter()
                    .position(|v| v["groupName"].as_str() == Some(group))
                {
                    let source = sources.remove(index);
                    removed = source["id"].as_str().map(str::to_owned);
                    if let Some(id) = &removed {
                        netcatty_domain::importers::detach_managed_source(&mut s.payload.hosts, id);
                    }
                    s.payload.synced_at = Utc::now().timestamp_millis();
                }
            }
            committed = Some(s.clone());
            Ok(())
        })?;
        self.snapshot = committed.expect("unmanaged source snapshot").into();
        *self.last_saved.lock() = self.snapshot.clone();
        if let Some(id) = removed {
            let mut registry = read_registry(&root)?;
            if registry.remove(&id).is_some() {
                save_registry(&root, &registry)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn flush_managed_changes(&self) {
        if let Err(error) = self.update_managed_files() {
            crate::chrome::overlays::toast_warning(error.to_string(), None);
        }
    }

    pub fn update_managed_files(&self) -> Result<(), DomainError> {
        let root = self.root_dir();
        if !registry_path(root).is_file() {
            return Ok(());
        }
        let _lock = registry_lock(root)?;
        let snap = self.store.load_snapshot()?;
        let p = &snap.payload;
        let sources = p.extras.get("managedSources").and_then(|v| v.as_array());
        let mut registry = read_registry(root)?;
        let mut changed = false;
        let mut errors = Vec::new();
        registry.retain(|id, entry| {
            let active = sources.is_some_and(|all| {
                all.iter().any(|s| {
                    s["id"].as_str() == Some(id.as_str())
                        && s["filePath"].as_str() == entry.claim.to_str()
                })
            });
            if !active {
                changed = true;
                return false;
            }
            let attempt = (|| -> Result<(), DomainError> {
                let hosts: Vec<_> = p
                    .hosts
                    .iter()
                    .filter(|h| h.managed_source_id.as_deref() == Some(id))
                    .cloned()
                    .collect();
                let projection = serialize_ssh_hosts(&hosts, &p.hosts)?;
                let projected_digest = digest(projection.as_bytes());
                if projected_digest == entry.saved {
                    return Ok(());
                }
                entry.verify_target()?;
                let meta = std::fs::symlink_metadata(&entry.path).map_err(io_error)?;
                if !meta.is_file() {
                    return Err(io_error(
                        "The selected SSH config is no longer a regular file",
                    ));
                }
                let bytes = std::fs::read(&entry.path).map_err(io_error)?;
                if entry.initial.as_ref().is_some_and(|expected| *expected != digest(&bytes)) {
                    return Err(io_error("The SSH config changed before its first update. Unmanage it and select it again."));
                }
                let previous = decode_config(&bytes);
                let next = merge_managed_ssh_config(&previous, &hosts, &p.hosts)?;
                if previous != next {
                    replace(&entry.path, &encode_config(&next, &bytes), Some(meta.permissions()))?;
                }
                entry.saved = projected_digest;
                entry.initial = None;
                changed = true;
                Ok(())
            })();
            if let Err(e) = attempt {
                errors.push(format!("{}: {e}", entry.path.display()));
            }
            true
        });
        if changed {
            save_registry(root, &registry)?;
        }
        if !errors.is_empty() {
            return Err(io_error(errors.join("\n")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_file_preserves_others_encoding_and_stops_writing_after_unmanage() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("config");
        let original = "# café\nHost old\n  HostName example.invalid\nHost *\n  ServerAliveInterval 7\nMatch user other\n  LogLevel QUIET\n";
        let utf16 = [0xff, 0xfe];
        std::fs::write(&path, encode_config(original, &utf16)).unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let result = vault.import_managed_ssh(&path, original, None).unwrap();
        assert_eq!(result.groups, ["config - Managed"]);
        assert_eq!(result.hosts.len(), 1);
        vault.update_managed_files().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(&utf16));
        let generated = decode_config(&bytes);
        for expected in [
            "# café",
            "# BEGIN NETCATTY MANAGED",
            "Match user other",
            "ServerAliveInterval 7",
        ] {
            assert!(generated.contains(expected), "{generated}");
        }
        let external = format!("{generated}\n# saved in another editor\n");
        std::fs::write(&path, encode_config(&external, &utf16)).unwrap();
        vault.update_managed_files().unwrap();
        assert_eq!(decode_config(&std::fs::read(&path).unwrap()), external);
        let mut host = result.hosts[0].clone();
        host.port = Some(2222);
        vault.upsert_host(host.clone()).unwrap();
        vault.update_managed_files().unwrap();
        let last = std::fs::read(&path).unwrap();
        let last_text = decode_config(&last);
        assert!(last_text.contains("Port 2222") && last_text.contains("# saved in another editor"));
        vault.unmanage_ssh_group("config - Managed").unwrap();
        let mut reopened = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let detached = reopened
            .snapshot()
            .payload
            .hosts
            .iter()
            .find(|h| h.id == host.id)
            .unwrap();
        assert_eq!(detached.group.as_deref(), Some("config - Managed"));
        assert!(detached.managed_source_id.is_none());
        let mut detached = detached.clone();
        detached.port = Some(3333);
        reopened.upsert_host(detached).unwrap();
        reopened.update_managed_files().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), last);
    }

    #[test]
    fn managed_import_detects_changes_and_rejects_nonlocal_file_claims() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("config");
        let foreign = data.path().join("never-selected");
        let original = "Host test\n    HostName sample.invalid\n";
        std::fs::write(&path, original).unwrap();
        std::fs::write(&foreign, original).unwrap();
        let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        assert!(vault.import_managed_ssh(&path, "different", None).is_err());
        let imported = vault.import_managed_ssh(&path, original, None).unwrap();
        assert_eq!(imported.hosts.len(), 1);
        let modified = format!("{original}# edited before first flush\n");
        std::fs::write(&path, &modified).unwrap();
        assert!(vault.update_managed_files().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), modified);
        vault.unmanage_ssh_group(&imported.groups[0]).unwrap();
        vault.store.edit_snapshot(|snap| {
            snap.payload.extras.insert("managedSources".into(),serde_json::json!([{"id":"synced","type":"ssh_config","filePath":foreign,"groupName":"Remote"}]));
            snap.payload.hosts[0].managed_source_id=Some("synced".into());
            Ok(())
        }).unwrap();
        vault.update_managed_files().unwrap();
        assert_eq!(std::fs::read_to_string(foreign).unwrap(), original);
    }
}

#[cfg(test)]
mod delete_tests {
    use super::*;

    #[test]
    fn grouped_files_require_current_confirmation_before_clearing_and_keep_other_hosts() {
        let data = tempfile::tempdir().unwrap();
        let files = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(data.path().into(), true).unwrap();
        let selected = vec!["Parent".to_string()];
        for (name, sub) in [("a", "Parent/A"), ("b", "Parent/B")] {
            let path = files.path().join(name);
            let source=format!("# {name} header\nHost {name}\n  HostName {name}.invalid\nHost *\n  LogLevel DEBUG\n");
            std::fs::write(&path, &source).unwrap();
            vault.import_managed_ssh(&path, &source, Some(sub)).unwrap();
        }
        vault.update_managed_files().unwrap();
        let mut extra = vault
            .snapshot()
            .payload
            .hosts
            .iter()
            .find(|h| h.group.as_deref() == Some("Parent/A"))
            .unwrap()
            .clone();
        extra.id = Uuid::new_v4().to_string();
        extra.managed_source_id = None;
        extra.group = Some("Parent/Other".into());
        extra.hostname = "other.invalid".into();
        vault.upsert_host(extra.clone()).unwrap();
        let confirmed = ManagedSshSource::for_groups(&vault.snapshot().payload, &selected);
        assert_eq!(confirmed.len(), 2);
        let a = files.path().join("a");
        let b = files.path().join("b");
        let prev = std::fs::read(&a).unwrap();
        assert!(vault
            .remove_groups(&selected, false, &Default::default(), &confirmed[..1])
            .is_err());
        assert_eq!(std::fs::read(&a).unwrap(), prev);
        let moved = files.path().join("temporarily-missing");
        std::fs::rename(&b, &moved).unwrap();
        assert!(vault
            .remove_groups(&selected, false, &Default::default(), &confirmed)
            .is_err());
        assert_eq!(std::fs::read(&a).unwrap(), prev);
        assert!(vault
            .snapshot()
            .payload
            .hosts
            .iter()
            .any(|h| h.hostname == "a.invalid"));
        std::fs::rename(&moved, &b).unwrap();
        vault
            .remove_groups(&selected, false, &Default::default(), &confirmed)
            .unwrap();
        for (p, name) in [(a, "a"), (b, "b")] {
            let after = std::fs::read_to_string(p).unwrap();
            assert!(!after.contains(".invalid"));
            assert!(
                after.contains(&format!("# {name} header")) && after.contains("LogLevel DEBUG")
            );
        }
        let reopened = VaultRuntime::open_in_dir(data.path().into(), true).unwrap();
        let p = &reopened.snapshot().payload;
        assert!(p
            .hosts
            .iter()
            .find(|h| h.id == extra.id)
            .unwrap()
            .group
            .is_none());
        assert!(!p
            .hosts
            .iter()
            .any(|h| h.hostname == "a.invalid" || h.hostname == "b.invalid"));
        assert!(ManagedSshSource::for_groups(p, &selected).is_empty());
    }
}

// A plain import must not supply a missing ProxyJump target or shadow a host
// looked up by ID in a local managed file, even with duplicate checks disabled.
pub(super) fn check_import_ids(local: &SyncPayload, added: &[Host]) -> Result<(), DomainError> {
    let mut used = BTreeSet::new();
    for host in local.hosts.iter().filter(|h| h.managed_source_id.is_some()) {
        used.insert(host.id.as_str());
        if let Some(chain) = &host.host_chain {
            used.extend(chain.host_ids.iter().map(String::as_str));
        }
    }
    if added.iter().any(|host| used.contains(host.id.as_str())) {
        return Err(DomainError::Import(
            "An imported host ID conflicts with a managed SSH host or jump host.".into(),
        ));
    }
    Ok(())
}
