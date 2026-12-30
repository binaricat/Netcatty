//! Resolve duplicates in dependency order, then target only added records.
use super::*;
use crate::{
    importers::destination,
    models::{GroupConfig, SnippetKind},
};

fn key_signature(k: &SshKey) -> (&'static str, &str, Option<&str>, Option<&str>, Option<&str>) {
    (
        k.key_type.as_str(),
        &k.private_key,
        k.public_key.as_deref(),
        k.certificate.as_deref(),
        k.file_path.as_deref(),
    )
}

fn identity_signature(i: &Identity) -> (String, u8, Option<&str>) {
    (
        i.username.trim().to_lowercase(),
        i.auth_method as u8,
        i.key_id.as_deref(),
    )
}

fn snippet_signature(s: &Snippet) -> (String, Option<u8>, &str) {
    (
        s.label.trim().to_lowercase(),
        s.kind.map(|k: SnippetKind| k as u8),
        &s.command,
    )
}

fn remap(reference: &mut Option<String>, ids: &Index) {
    if let Some(target) = reference.as_ref().and_then(|r| ids.get(r)) {
        *reference = Some(target.clone())
    }
}

#[derive(Default)]
struct Hosts {
    builtin: HashSet<destination::MergeKey>,
    contributed: HashSet<Value>,
}
impl Hosts {
    fn add(&mut self, h: &Host) -> bool {
        if let Some(c) = &h.plugin_connection {
            self.contributed.insert(serde_json::json!([
                h.protocol,
                c.provider_id,
                c.authentication_provider_id,
                c.credential_id,
                c.configuration,
                h.username.trim().to_lowercase(),
                h.identity_id,
                h.telnet_identity_id,
                h.identity_file_id
            ]))
        } else {
            self.builtin.insert(destination::key(h))
        }
    }
}

fn credentials(h: &Host) -> impl Iterator<Item = &String> {
    [
        h.identity_id.as_ref(),
        h.telnet_identity_id.as_ref(),
        h.identity_file_id.as_ref(),
        h.plugin_connection
            .as_ref()
            .and_then(|c| c.credential_id.as_ref()),
    ]
    .into_iter()
    .flatten()
}

impl PluginImport {
    pub(super) fn merge(
        &mut self,
        current: &SyncPayload,
        group: Option<&str>,
        mut password: impl FnMut(&Identity) -> Result<Option<String>, DomainError>,
    ) -> Result<(), DomainError> {
        let mut ids = Index::new();
        if !self.keys.is_empty() {
            // Borrow key material: no extra copies of potentially megabyte-sized keys.
            let mut keys: HashMap<_, _> = current
                .keys
                .iter()
                .map(|k| (key_signature(k), &k.id))
                .collect();
            for k in &self.keys {
                let target = keys.entry(key_signature(k)).or_insert(&k.id);
                if *target != &k.id {
                    ids.insert(k.id.clone(), (*target).clone());
                }
            }
            self.keys.retain(|k| !ids.contains_key(&k.id));
        }
        if !self.identities.is_empty() {
            for i in &mut self.identities {
                remap(&mut i.key_id, &ids)
            }
            // Do not touch any unrelated stored credentials during preview.
            let candidates: HashSet<_> = self.identities.iter().map(identity_signature).collect();
            let mut existing = HashMap::new();
            for row in &current.identities {
                let sig = identity_signature(row);
                if candidates.contains(&sig) {
                    existing.insert((sig, password(row)?), &row.id);
                }
            }
            for row in &self.identities {
                let target = existing
                    .entry((identity_signature(row), row.password.clone()))
                    .or_insert(&row.id);
                if *target != &row.id {
                    ids.insert(row.id.clone(), (*target).clone());
                }
            }
            self.identities.retain(|i| !ids.contains_key(&i.id));
        }
        if !self.snippets.is_empty() {
            let mut seen: HashSet<_> = current.snippets.iter().map(snippet_signature).collect();
            let keep: Vec<_> = self
                .snippets
                .iter()
                .map(|s| seen.insert(snippet_signature(s)))
                .collect();
            let mut keep = keep.into_iter();
            self.snippets.retain(|_| keep.next() == Some(true));
        }
        let mut hosts = Hosts::default();
        if !self.hosts.is_empty() {
            for host in &current.hosts {
                hosts.add(host);
            }
            self.hosts.retain_mut(|host| {
                remap(&mut host.identity_id, &ids);
                remap(&mut host.telnet_identity_id, &ids);
                remap(&mut host.identity_file_id, &ids);
                if let Some(c) = &mut host.plugin_connection {
                    remap(&mut c.credential_id, &ids)
                }
                hosts.add(host)
            });
        }
        let counts = &mut self.preview.counts;
        counts.duplicates = counts.identities + counts.keys + counts.snippets + counts.hosts
            - self.identities.len()
            - self.keys.len()
            - self.snippets.len()
            - self.hosts.len();
        let destination = group.and_then(destination::import_group_name);
        let mut seen: HashSet<String> = current.custom_groups.iter().cloned().collect();
        let already_grouped = if let Some(target) = destination {
            let before = self.hosts.len();
            self.target_group(current, &target);
            self.preview.counts.duplicates += before - self.hosts.len();
            // A destination known only through an existing host still becomes
            // an explicit group, but should not inflate the number added.
            let implicit = !seen.contains(&target)
                && current
                    .hosts
                    .iter()
                    .any(|h| h.group.as_ref() == Some(&target));
            self.groups = vec![target];
            usize::from(implicit)
        } else {
            self.groups
                .extend(self.hosts.iter().filter_map(|h| h.group.clone()));
            0
        };
        self.groups.retain(|g| seen.insert(g.clone()));
        self.preview.counts.added = self.keys.len()
            + self.identities.len()
            + self.hosts.len()
            + self.snippets.len()
            + self.groups.len()
            - already_grouped;
        Ok(())
    }

    fn target_group(&mut self, current: &SyncPayload, group: &str) {
        let existing: HashSet<_> = current
            .hosts
            .iter()
            .filter(|h| h.plugin_connection.is_none())
            .map(destination::key)
            .collect();
        let mut positions = HashMap::new();
        let mut dropped = HashSet::new();
        let mut kept = vec![];
        for mut host in self.hosts.drain(..) {
            host.group = Some(group.to_owned());
            if host.plugin_connection.is_none() {
                let key = destination::key(&host);
                if existing.contains(&key) {
                    dropped.extend(credentials(&host).cloned());
                    continue;
                }
                if let Some(&i) = positions.get(&key) {
                    dropped.extend(credentials(&host).cloned());
                    destination::merge_host(&mut kept[i], host);
                    continue;
                }
                positions.insert(key, kept.len());
            }
            kept.push(host);
        }
        self.hosts = kept;
        if dropped.is_empty() {
            return;
        }
        for id in self.hosts.iter().flat_map(credentials) {
            dropped.remove(id);
        }
        let mut pruned_keys = HashSet::new();
        self.identities.retain(|i| {
            if !dropped.contains(&i.id) {
                return true;
            }
            pruned_keys.extend(i.key_id.clone());
            false
        });
        let kept_keys: HashSet<_> = self
            .identities
            .iter()
            .filter_map(|i| i.key_id.as_ref())
            .chain(self.hosts.iter().flat_map(credentials))
            .collect();
        self.keys.retain(|k| {
            kept_keys.contains(&k.id) || (!pruned_keys.contains(&k.id) && !dropped.contains(&k.id))
        });
    }

    pub fn apply(self, payload: &mut SyncPayload) -> Result<PluginImportCounts, DomainError> {
        if self.preview.validation_errors > 0 {
            return Err(DomainError::Storage(
                "Importer returned invalid drafts".into(),
            ));
        }
        let counts = self.preview.counts;
        if counts.added == 0 && self.groups.is_empty() {
            return Ok(counts);
        }
        payload.hosts.extend(self.hosts);
        payload.identities.extend(self.identities);
        payload.keys.extend(self.keys);
        payload.snippets.extend(self.snippets);
        payload.custom_groups.extend(self.groups);
        normalize_order(&mut payload.hosts, |h| &mut h.order);
        normalize_order(&mut payload.identities, |i| &mut i.order);
        normalize_order(&mut payload.keys, |k| &mut k.order);
        normalize_order(&mut payload.snippets, |s| &mut s.order);
        let mut indices: HashMap<_, _> = payload
            .group_configs
            .iter()
            .enumerate()
            .map(|(i, g)| (g.path.clone(), i))
            .collect();
        for (i, path) in payload.custom_groups.iter().enumerate() {
            let index = *indices.entry(path.clone()).or_insert_with(|| {
                payload.group_configs.push(GroupConfig {
                    path: path.clone(),
                    ..Default::default()
                });
                payload.group_configs.len() - 1
            });
            payload.group_configs[index].order = Some((i as i64 + 1) * 1000);
        }
        normalize_order(&mut payload.group_configs, |g| &mut g.order);
        payload.record_populated_collections();
        Ok(counts)
    }
}

fn normalize_order<T>(items: &mut [T], field: impl Fn(&mut T) -> &mut Option<i64>) {
    let mut used: HashSet<_> = items.iter_mut().filter_map(|item| *field(item)).collect();
    let mut next = 0;
    for (i, item) in items.iter_mut().enumerate() {
        field(item).get_or_insert_with(|| {
            next = next.max((i as i64 + 1) * 1000);
            while !used.insert(next) {
                next += 1000
            }
            next
        });
    }
}
