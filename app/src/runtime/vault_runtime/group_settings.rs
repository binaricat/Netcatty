use super::*;
use netcatty_domain::models::GroupConfig;

impl VaultRuntime {
    pub fn rename_host(&mut self, id: &str, label: &str) -> Result<(), DomainError> {
        self.snapshot = self.store.edit_snapshot_if_changed(|snapshot| {
            let Some(host) = snapshot.payload.hosts.iter_mut().find(|h| h.id == id) else {
                return Ok(false);
            };
            if host.label == label {
                return Ok(false);
            }
            host.label = label.to_owned();
            snapshot.payload.synced_at = Utc::now().timestamp_millis();
            Ok(true)
        })?.into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(())
    }

    pub fn create_unnamed_group(
        &mut self,
        parent: &str,
        base: &str,
    ) -> Result<String, DomainError> {
        let mut committed = None;
        self.store.edit_snapshot(|snapshot| {
            let root = if parent.is_empty() {
                base.to_owned()
            } else {
                format!("{parent}/{base}")
            };
            let mut path = root.clone();
            let mut n = 2;
            while snapshot.payload.custom_groups.contains(&path) {
                path = format!("{root} {n}");
                n += 1;
            }
            snapshot.payload.custom_groups.push(path.clone());
            snapshot.payload.synced_at = Utc::now().timestamp_millis();
            committed = Some((path, snapshot.clone()));
            Ok(())
        })?;
        let (path, snapshot) = committed.expect("group created");
        self.snapshot = snapshot.into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(path)
    }

    pub fn cancel_unnamed_group(&mut self, path: &str) -> Result<(), DomainError> {
        let mut committed = None;
        self.store.edit_snapshot(|snapshot| {
            snapshot.payload.custom_groups.retain(|group| group != path);
            snapshot.payload.synced_at = Utc::now().timestamp_millis();
            committed = Some(snapshot.clone());
            Ok(())
        })?;
        self.snapshot = committed.expect("group creation cancelled").into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(())
    }

    pub fn create_group(&mut self, path: &str) -> Result<(), DomainError> {
        let mut committed = None;
        self.store.edit_snapshot(|snapshot| {
            if !snapshot
                .payload
                .custom_groups
                .iter()
                .any(|existing| existing == path)
            {
                snapshot.payload.custom_groups.push(path.to_owned());
                snapshot.payload.synced_at = Utc::now().timestamp_millis();
            }
            committed = Some(snapshot.clone());
            Ok(())
        })?;
        self.snapshot = committed.expect("group save succeeded").into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(())
    }

    pub fn move_hosts_to_group(
        &mut self,
        ids: &std::collections::HashSet<String>,
        target: &str,
    ) -> Result<usize, DomainError> {
        let mut changed = 0;
        self.snapshot = self.store.edit_snapshot_if_changed(|snap| {
            let p = &mut snap.payload;
            if !target.is_empty() {
                let known = p
                    .custom_groups
                    .iter()
                    .map(String::as_str)
                    .chain(p.group_configs.iter().map(|g| g.path.as_str()))
                    .chain(p.hosts.iter().filter_map(|h| h.group.as_deref()))
                    .any(|g| {
                        g == target
                            || g.strip_prefix(target)
                                .is_some_and(|suffix| suffix.starts_with('/'))
                    });
                if !known {
                    return Err(DomainError::Storage(
                        "The destination group no longer exists".into(),
                    ));
                }
            }
            let managed = p
                .extras
                .get("managedSources")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| Some((v.get("groupName")?.as_str()?, v.get("id")?.as_str()?)))
                .filter(|(path, _)| {
                    *path == target
                        || target
                            .strip_prefix(path)
                            .is_some_and(|s| s.starts_with('/'))
                })
                // Electron stably sorts deepest first. When several files own
                // one group, only the first one should receive the moved hosts.
                .min_by_key(|(path, _)| std::cmp::Reverse(path.len()))
                .map(|(_, id)| id.to_owned());
            for h in p
                .hosts
                .iter_mut()
                .filter(|h| ids.contains(&h.id) && h.group.as_deref().unwrap_or("") != target)
            {
                h.group = (!target.is_empty()).then(|| target.to_owned());
                h.managed_source_id = if h.protocol.as_ref().is_none_or(|p| p.as_str() == "ssh") {
                    managed.clone()
                } else {
                    None
                };
                if h.managed_source_id.is_some() {
                    // Match the drag handler's JavaScript /\s/g on pasted aliases.
                    h.label.retain(|ch| !netcatty_domain::collation::js_whitespace(ch));
                }
                changed += 1;
            }
            if changed != 0 {
                p.synced_at = Utc::now().timestamp_millis();
            }
            Ok(changed != 0)
        })?.into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(changed)
    }

    pub fn reorder_host_list(
        &mut self,
        source: &str,
        target: &str,
        after: bool,
        groups: bool,
    ) -> Result<bool, DomainError> {
        let mut changed = false;
        let snapshot = self.store.edit_snapshot_if_changed(|snap| {
            if source == target {
                return Ok(false);
            }
            let p = &mut snap.payload;
            if groups {
                let parent = |path: &str| {
                    let mut parts = path.split('/').filter(|part| !part.is_empty());
                    parts.next_back();
                    parts.collect::<Vec<_>>().join("/")
                };
                if parent(source) != parent(target) {
                    return Ok(false);
                }
                let exists = |path: &str| {
                    p.custom_groups
                        .iter()
                        .map(String::as_str)
                        .chain(p.group_configs.iter().map(|g| g.path.as_str()))
                        .chain(p.hosts.iter().filter_map(|h| h.group.as_deref()))
                        .any(|g| {
                            g == path
                                || g.strip_prefix(path)
                                    .is_some_and(|tail| tail.starts_with('/'))
                        })
                };
                if !exists(source) || !exists(target) {
                    return Ok(false);
                }
                let previous = p.custom_groups.clone();
                let old_ranks: Vec<_> = p.group_configs.iter().map(|g| (g.path.clone(), g.order)).collect();
                // Electron starts with a Set, including implicit source and target folders.
                let mut paths = std::collections::HashSet::new();
                p.custom_groups.push(target.into());
                p.custom_groups.retain(|path| path != source && paths.insert(path.clone()));
                paths.insert(source.to_owned());
                let index = p
                    .custom_groups
                    .iter()
                    .position(|s| s == target)
                    .expect("destination retained");
                p.custom_groups
                    .insert(index + usize::from(after), source.into());
                // Match the Electron projection: ranked folders first, then
                // untouched config-only entries in their existing order.
                let mut ranked = std::collections::HashMap::new();
                let mut extras = Vec::new();
                for group in std::mem::take(&mut p.group_configs) {
                    if paths.contains(&group.path) {
                        // As in configByPath, the last imported config wins for a ranked path.
                        ranked.insert(group.path.clone(), group);
                    } else {
                        extras.push(group);
                    }
                }
                p.group_configs = p.custom_groups.iter().enumerate().map(|(index, path)| {
                    let mut group = ranked.remove(path).unwrap_or_else(|| GroupConfig {
                        path: path.clone(),
                        ..Default::default()
                    });
                    group.order = Some((index as i64 + 1) * 1000);
                    group
                }).chain(extras).collect();
                if previous == p.custom_groups && p.group_configs.iter()
                    .map(|g| (&g.path, g.order)).eq(old_ranks.iter().map(|(path, rank)| (path, *rank))) {
                    return Ok(false);
                }
            } else {
                let Some(src) = p.hosts.iter().find(|h| h.id == source) else {
                    return Ok(false);
                };
                let Some(dst) = p.hosts.iter().find(|h| h.id == target) else {
                    return Ok(false);
                };
                if src.group.as_deref().unwrap_or("") != dst.group.as_deref().unwrap_or("") {
                    return Ok(false);
                }
                let original = p.hosts.iter().map(|h| (h.id.clone(), h.order)).collect::<Vec<_>>();
                netcatty_domain::host_tree::order::sort_hosts_by_saved_order(
                    &mut p.hosts, |host| host.order, |host| (&host.label, &host.id),
                );
                let index = p.hosts.iter().position(|h| h.id == source).unwrap();
                let item = p.hosts.remove(index);
                let dest = p.hosts.iter().position(|h| h.id == target).unwrap();
                p.hosts.insert(dest + usize::from(after), item);
                for (i, h) in p.hosts.iter_mut().enumerate() {
                    h.order = Some((i as i64 + 1) * 1000);
                }
                if p.hosts.iter().map(|h| (&h.id, h.order))
                    .eq(original.iter().map(|(id, order)| (id, *order))) {
                    return Ok(false);
                }
            }
            p.synced_at = Utc::now().timestamp_millis();
            changed = true;
            Ok(true)
        })?;
        if changed {
            self.snapshot = snapshot.into();
            *self.last_saved.lock() = self.snapshot.clone();
        }
        Ok(changed)
    }

    pub(crate) const GROUP_SOURCES_CHANGED: &'static str =
        "The managed files have changed. Review the files and confirm again.";

    pub fn remove_groups(
        &mut self,
        paths: &[String],
        delete_hosts: bool,
        extra_hosts: &std::collections::HashSet<String>,
        confirmed: &[ManagedSshSource],
    ) -> Result<(), DomainError> {
        let selected = |name: &str| {
            paths.iter().any(|r| {
                !r.is_empty()
                    && (name == r
                        || name
                            .strip_prefix(r.as_str())
                            .is_some_and(|tail| tail.starts_with('/')))
            })
        };
        let root = self.root_dir().to_owned();
        let _lock = managed_ssh::registry_lock(&root)?;
        let mut backup = Vec::new();
        let mut committed = None;
        let result = self.store.edit_snapshot(|latest| {
            let p = &mut latest.payload;
            let sources = ManagedSshSource::for_groups(p, paths);
            if sources.iter().any(|s| !confirmed.contains(s)) {
                return Err(DomainError::Storage(
                    Self::GROUP_SOURCES_CHANGED.into(),
                ));
            }
            managed_ssh::clear_selected_files(&root, &sources, &mut backup)?;
            let mut removed = std::collections::BTreeSet::new();
            let all_sources = p.extras.get("managedSources").and_then(|v| v.as_array());
            p.hosts.retain_mut(|h| {
                let group = h.group.as_deref().unwrap_or("");
                let in_group = selected(group);
                let in_managed = sources.iter().any(|s| {
                    group == s.group
                        || group
                            .strip_prefix(&s.group)
                            .is_some_and(|t| t.starts_with('/'))
                });
                if extra_hosts.contains(&h.id) || (in_group && (delete_hosts || in_managed)) {
                    removed.insert(h.id.clone());
                    return false;
                }
                if in_group {
                    let retained = h.managed_source_id.as_deref().is_some_and(|id| {
                        all_sources.into_iter().flatten().any(|s| {
                            s["id"].as_str() == Some(id)
                                && s["groupName"].as_str().is_some_and(|source_group| {
                                    paths.iter().any(|root| {
                                        root.strip_prefix(source_group)
                                            .is_some_and(|tail| tail.starts_with('/'))
                                    })
                                })
                        })
                    });
                    h.group = None;
                    if !retained {
                        h.managed_source_id = None;
                    }
                }
                true
            });
            if let Some(rows) = p
                .extras
                .get_mut("managedSources")
                .and_then(|v| v.as_array_mut())
            {
                rows.retain(|v| {
                    !sources
                        .iter()
                        .any(|s| Some(s.id.as_str()) == v["id"].as_str())
                });
            }
            p.custom_groups.retain(|g| !selected(g));
            p.group_configs.retain(|g| !selected(&g.path));
            netcatty_domain::host_tree::prune_jump_references(p, &removed);
            netcatty_domain::host_tree::remove_snippet_target_group_paths(&mut p.snippets, paths);
            latest.pending_host_password_deletions.extend(removed);
            p.synced_at = Utc::now().timestamp_millis();
            committed = Some(latest.clone());
            Ok(())
        });
        if let Err(error) = result {
            // Keep the original error when there are no file writes to roll back.
            if backup.is_empty() {
                return Err(error);
            }
            let mut errors = vec![error.to_string()];
            for file in backup.iter().rev() {
                if let Err(error) = file.restore() {
                    errors.push(error.to_string());
                }
            }
            return Err(DomainError::Storage(errors.join("\n")));
        }
        self.snapshot = committed.expect("successful group deletion has a snapshot").into();
        *self.last_saved.lock() = self.snapshot.clone();
        drop(_lock);
        self.finish_host_secret_deletions()
    }

    pub fn save_group_settings(
        &mut self,
        old: &str,
        new: &str,
        config: Option<GroupConfig>,
    ) -> Result<(), DomainError> {
        self.save_group_with_identities(old,new,config,Vec::new())
    }

    pub fn save_group_with_identities(&mut self,old:&str,new:&str,mut config:Option<GroupConfig>,mut identities:Vec<netcatty_domain::models::Identity>)->Result<(),DomainError>{
        let _guard=self.host_credential_lock()?;
        let base=self.snapshot.payload.group_configs.iter().find(|g|g.path==old);
        if let Some(local) = config.as_mut() {
            local.sanitize_for_vault();
            self.protect_group_passwords(local, base)?;
        }
        let mut entries=vec![];
        for i in &mut identities { self.stage_new_identity(i,&mut entries)?; }
        let mut staged=Vec::<String>::new();
        let result=(|| {
            for (key,value) in entries {
                if self.load_secret(&key)?.is_some(){return Err(DomainError::Storage("A credential with that identifier already exists".into()));}
                self.set_optional_host_secret(&key,value.as_deref())?;
                staged.push(key);
            }
            self.write_group_with_identities(old,new,config,identities)
        })();
        if let Err(error)=result {
            for key in staged { self.delete_secret(&key)?; }
            return Err(error);
        }
        Ok(())
    }
    fn write_group_with_identities(&mut self,old:&str,new:&str,config:Option<GroupConfig>,identities:Vec<netcatty_domain::models::Identity>)->Result<(),DomainError>{
        let base = self
            .snapshot
            .payload
            .group_configs
            .iter()
            .find(|g| g.path == old)
            .cloned()
            .unwrap_or_else(|| GroupConfig {
                path: old.into(),
                ..Default::default()
            });
        let mut committed = None;
        self.store.edit_snapshot(|latest| {
            let payload = &mut latest.payload;
            let paths = payload
                .custom_groups
                .iter()
                .map(String::as_str)
                .chain(payload.group_configs.iter().map(|g| g.path.as_str()))
                .chain(payload.hosts.iter().filter_map(|h| h.group.as_deref()))
                .collect::<BTreeSet<_>>();
            let suffix =
                |s: &str| s == old || s.strip_prefix(old).is_some_and(|v| v.starts_with('/'));
            if !paths.iter().any(|p| suffix(p)) {
                return Err(DomainError::Storage("This group no longer exists".into()));
            }
            let next = config
                .map(|mut local| -> Result<GroupConfig, DomainError> {
                    local.path = old.into();
                    let disk = payload
                        .group_configs
                        .iter()
                        .find(|g| g.path == old)
                        .cloned()
                        .unwrap_or_else(|| GroupConfig {
                            path: old.into(),
                            ..Default::default()
                        });
                    let json = |g: &GroupConfig| {
                        serde_json::to_value(g).map_err(|e| DomainError::Storage(e.to_string()))
                    };
                    let merged = super::window_saves::merge_field(
                        "group",
                        Some(&json(&base)?),
                        Some(&json(&local)?),
                        Some(&json(&disk)?),
                    )?;
                    serde_json::from_value(merged.expect("group retained"))
                        .map_err(|e| DomainError::Storage(e.to_string()))
                })
                .transpose()?;
            if new != old {
                if suffix(new) {
                    return Err(DomainError::Storage(
                        "A group cannot be moved inside itself".into(),
                    ));
                }
                // An implicit parent may only have concrete descendants. Check the
                // destination root so two disjoint subtrees cannot silently merge.
                if paths.iter().any(|&p| {
                    !suffix(p) && (p == new || p.strip_prefix(new).is_some_and(|v| v.starts_with('/')))
                }) {
                    return Err(DomainError::Storage(format!(
                        "The group {new} already exists"
                    )));
                }
                if let Some(sources) = payload
                    .extras
                    .get_mut("managedSources")
                    .and_then(|v| v.as_array_mut())
                {
                    for source in sources {
                        if let Some(group) = source["groupName"].as_str().filter(|g| suffix(g)) {
                            source["groupName"] = format!("{new}{}", &group[old.len()..]).into();
                        }
                    }
                }
                netcatty_domain::host_tree::remap_snippet_target_group_paths(
                    &mut payload.snippets,
                    old,
                    new,
                );
                netcatty_domain::host_tree::rename_group_path(
                    &mut payload.hosts,
                    &mut payload.custom_groups,
                    &mut payload.group_configs,
                    old,
                    new,
                );
            }
            for identity in identities {
                if payload.identities.iter().any(|v|v.id==identity.id){return Err(DomainError::Storage("This identity already exists".into()));}
                payload.identities.push(identity);
            }
            if let Some(mut config) = next {
                config.path = new.to_owned();
                if let Some(previous) = payload.group_configs.iter_mut().find(|g| g.path == new) {
                    *previous = config;
                } else {
                    payload.group_configs.push(config);
                }
            }
            if !payload.custom_groups.iter().any(|g| g == new) {
                payload.custom_groups.push(new.to_owned());
            }
            payload.synced_at = Utc::now().timestamp_millis();
            payload.record_populated_collections();
            committed = Some(latest.clone());
            Ok(())
        })?;
        self.snapshot = committed.expect("group update generated the persisted snapshot").into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(())
    }

    /// Rename a note folder and cascade its path prefix across `note_groups` and nested `notes`.
    pub fn rename_note_group(
        &mut self,
        old_path: &str,
        new_name: &str,
    ) -> Result<Option<String>, DomainError> {
        use crate::chrome::vault::notes::{
            get_note_group_parent_path, join_note_group_path, normalize_note_groups,
            replace_note_group_prefix,
        };
        let clean_old = netcatty_domain::models::clean_note_group_path(old_path);
        if clean_old.is_empty() {
            return Ok(None);
        }
        let parent = get_note_group_parent_path(&clean_old);
        let next_path = join_note_group_path(parent.as_deref(), new_name);
        if next_path.is_empty() || next_path == clean_old {
            return Ok(None);
        }

        let mut committed = None;
        self.store.edit_snapshot(|latest| {
            let now = Utc::now().timestamp_millis();
            let p = &mut latest.payload;
            let mapped = std::mem::take(&mut p.note_groups)
                .into_iter()
                .filter_map(|g| replace_note_group_prefix(Some(&g), &clean_old, &next_path));
            p.note_groups = normalize_note_groups(mapped);
            for note in &mut p.notes {
                if netcatty_domain::models::is_note_group_inside(note.group.as_deref(), &clean_old) {
                    note.group = replace_note_group_prefix(
                        note.group.as_deref(),
                        &clean_old,
                        &next_path,
                    );
                }
            }
            p.synced_at = now;
            p.record_populated_collections();
            committed = Some(latest.clone());
            Ok(())
        })?;
        self.snapshot = committed.expect("note group rename generated the persisted snapshot").into();
        *self.last_saved.lock() = self.snapshot.clone();
        Ok(Some(next_path))
    }
}

#[cfg(test)]
#[test]
fn inline_host_rename_skips_writing_unchanged_or_missing_rows_after_peer_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.hosts.push(netcatty_domain::models::Host {
        id: "h".into(),
        label: "Original".into(),
        hostname: "server.invalid".into(),
        ..Default::default()
    });
    vault.replace_payload(payload).unwrap();
    let mut peer = vault.reopen().unwrap();
    peer.rename_host("h", "Updated").unwrap();
    // A harmless trailing newline makes even an identical JSON rewrite detectable.
    let path = dir.path().join("vault.json");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, &bytes).unwrap();
    vault.rename_host("h", "Updated").unwrap();
    assert_eq!(vault.find_domain_host("h").unwrap().label, "Updated");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    vault.rename_host("missing", "New").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[cfg(test)]
mod note_group_rename_tests {
    use super::*;

    #[test]
    fn rename_note_group_cascades_nested_folders_notes_and_persists_across_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "netcatty-note-group-rename-{}",
            uuid::Uuid::new_v4()
        ));
        let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let mut n1: netcatty_domain::models::Note = serde_json::from_value(serde_json::json!({
            "id": "n1",
            "title": "Top",
            "content": "body1",
            "group": "Ops",
            "createdAt": 100,
            "updatedAt": 100,
            "order": 1,
            "future": "kept"
        }))
        .unwrap();
        n1.tags = Some(vec!["runbook".into()]);
        let n2: netcatty_domain::models::Note = serde_json::from_value(serde_json::json!({
            "id": "n2",
            "title": "Deep",
            "content": "body2",
            "group": "Ops/Sub",
            "createdAt": 101,
            "updatedAt": 101,
            "order": 2
        }))
        .unwrap();
        let n3: netcatty_domain::models::Note = serde_json::from_value(serde_json::json!({
            "id": "n3",
            "title": "Unrelated",
            "content": "body3",
            "group": "OpsBackup",
            "createdAt": 102,
            "updatedAt": 102,
            "order": 3
        }))
        .unwrap();

        let mut payload = vault.payload().clone();
        payload.notes = vec![n1.clone(), n2, n3];
        payload.note_groups = vec![
            "Ops".into(),
            "Ops/Sub".into(),
            "Ops/EmptySub".into(),
            "OpsBackup".into(),
        ];
        vault.replace_payload(payload).unwrap();

        let renamed = vault.rename_note_group("Ops", "Infra").unwrap();
        assert_eq!(renamed.as_deref(), Some("Infra"));

        drop(vault);
        let reopened = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
        let p = reopened.payload();
        assert_eq!(
            p.note_groups,
            vec!["Infra", "Infra/Sub", "Infra/EmptySub", "OpsBackup"]
        );
        let r1 = p.notes.iter().find(|n| n.id == "n1").unwrap();
        let r2 = p.notes.iter().find(|n| n.id == "n2").unwrap();
        let r3 = p.notes.iter().find(|n| n.id == "n3").unwrap();
        assert_eq!(r1.group.as_deref(), Some("Infra"));
        assert_eq!(r1.created_at, 100);
        assert_eq!(r1.updated_at, 100);
        assert_eq!(r2.updated_at, 101);
        assert_eq!(r1.order, Some(1));
        assert_eq!(r1.extras, n1.extras);
        assert_eq!(r2.group.as_deref(), Some("Infra/Sub"));
        assert_eq!(r3.group.as_deref(), Some("OpsBackup"));
        assert_eq!(r3.updated_at, 102);

        // Nested rename keeps parent prefix and cascades child subfolders.
        let mut reopened = reopened;
        let sub_renamed = reopened.rename_note_group("Infra/Sub", "Runbooks").unwrap();
        assert_eq!(sub_renamed.as_deref(), Some("Infra/Runbooks"));
        assert_eq!(
            reopened.payload().note_groups,
            vec!["Infra", "Infra/Runbooks", "Infra/EmptySub", "OpsBackup"]
        );
        assert_eq!(
            reopened
                .payload()
                .notes
                .iter()
                .find(|n| n.id == "n2")
                .unwrap()
                .group
                .as_deref(),
            Some("Infra/Runbooks")
        );
        assert_eq!(reopened.rename_note_group("Infra", "   ").unwrap(), None);

        std::fs::remove_dir_all(dir).unwrap();
    }
}
