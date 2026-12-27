//! A managed SSH source is device-local. Electron will write every bound source
//! on startup, so imported membership is as sensitive as an imported path.
use super::{serialize_ssh_hosts, Host, SyncPayload};
use std::collections::{HashMap, HashSet};

pub fn strip_managed_sources(payload: &mut SyncPayload) {
    payload.extras.remove("managedSources");
    for host in &mut payload.hosts {
        host.managed_source_id = None;
    }
}

/// Only the user's interactive SSH host editor opts into a group binding.
/// Other imports must not acquire membership just by naming a group.
pub fn bind_managed_group(host: &mut Host, local: &SyncPayload) {
    let group = host.group.as_deref().unwrap_or_default();
    host.managed_source_id = None;
    if group.is_empty() || host.protocol.as_ref().is_some_and(|p| p.as_str() != "ssh") {
        return;
    }
    host.managed_source_id = local
        .extras
        .get("managedSources")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|row| row["type"] == "ssh_config")
        .filter_map(|row| Some((row["groupName"].as_str()?, row["id"].as_str()?)))
        .filter(|(path, id)| {
            !path.is_empty()
                && !id.is_empty()
                && (group == *path || group.strip_prefix(path).is_some_and(|s| s.starts_with('/')))
        })
        .max_by_key(|(path, _)| path.len())
        .map(|(_, id)| id.to_owned());
    if host.managed_source_id.is_some() {
        host.label.retain(|c| !c.is_whitespace());
    }
}

/// Preserve a local source only when the entire SSH file projection is unchanged.
/// This includes ProxyJump targets outside the managed group. Removing just the
/// altered host would instead rewrite the file with an incomplete host list.
pub fn retain_local_managed_sources(local: &SyncPayload, incoming: &mut SyncPayload) {
    strip_managed_sources(incoming);
    let Some(rows) = local
        .extras
        .get("managedSources")
        .and_then(|v| v.as_array())
    else {
        return;
    };
    let mut bindings = HashMap::new();
    for host in &local.hosts {
        if let Some(id) = host.managed_source_id.as_deref() {
            bindings.insert(host.id.as_str(), id);
        }
    }
    let mut retained = HashSet::new();
    let mut kept = Vec::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        let before: Vec<_> = local
            .hosts
            .iter()
            .filter(|h| h.managed_source_id.as_deref() == Some(id))
            .cloned()
            .collect();
        let after: Vec<_> = incoming
            .hosts
            .iter()
            .filter(|h| bindings.get(h.id.as_str()).copied() == Some(id))
            .cloned()
            .collect();
        if before.len() != after.len()
            || before
                .iter()
                .zip(&after)
                .any(|(a, b)| a.id != b.id || a.group != b.group)
        {
            continue;
        }
        if let (Ok(old), Ok(new)) = (
            serialize_ssh_hosts(&before, &local.hosts),
            serialize_ssh_hosts(&after, &incoming.hosts),
        ) {
            if old == new {
                kept.push(row.clone());
                retained.insert(id);
            }
        }
    }
    for host in &mut incoming.hosts {
        if let Some(id) = bindings
            .get(host.id.as_str())
            .filter(|id| retained.contains(**id))
        {
            host.managed_source_id = Some((*id).to_owned());
        }
    }
    incoming
        .extras
        .insert("managedSources".into(), serde_json::Value::Array(kept));
}
