//! Catty vaultGroupAgentOps: validate prospective inherited settings before
//! committing path, source, host and automation changes as one operation.
use super::*;
use crate::host_tree::{
    find_vault_group_config_jump_reference, inherited_group_config,
    remap_snippet_target_group_paths, remove_snippet_target_group_paths, resolve_effective_host,
};
use crate::models::{EnvVar, HostAuthMethod, HostChainConfig, HostProtocol, IdentityAuthMethod};
use netcatty_vault_core::{
    is_path_at_or_below as inside, normalize_group_target_path as normalize,
};
use std::collections::{HashMap, HashSet};

fn string(v: &Value) -> String {
    if v.is_null() {
        String::new()
    } else {
        text(v)
    }
}

fn boolean(v: &Value, key: &str) -> Result<bool, String> {
    match string(v).to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(format!("{key} must be true or false.")),
    }
}

fn jump_ids(v: &Value, hosts: &[Host], configs: &[GroupConfig]) -> Result<Vec<String>, String> {
    let parsed;
    let raw = if let Some(s) = v.as_str() {
        parsed =
            serde_json::from_str::<Value>(s).map_err(|_| "jumpHostIds must be a JSON array.")?;
        &parsed
    } else {
        v
    };
    let ids: Vec<_> = raw
        .as_array()
        .ok_or("jumpHostIds must be an array.")?
        .iter()
        .map(|v| text(v).trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err("jumpHostIds must not contain duplicates.".into());
    }
    let hops = ids
        .iter()
        .map(|id| {
            hosts
                .iter()
                .find(|h| h.id == *id)
                .ok_or_else(|| format!("Jump host \"{id}\" was not found."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for h in hops {
        if !ssh(resolve_effective_host(h, configs, None)
            .host
            .protocol
            .as_ref())
        {
            return Err(format!(
                "Jump host \"{}\" does not support SSH jump connections.",
                h.id
            ));
        }
    }
    Ok(ids)
}

fn clear_credentials(g: &mut GroupConfig) {
    g.password = None;
    g.save_password = None;
    g.identity_file_id = None;
    g.identity_file_paths = None;
    g.auth_method = None;
}

fn patch(
    mut g: GroupConfig,
    raw: &Value,
    p: &SyncPayload,
    hosts: &[Host],
    configs: &[GroupConfig],
) -> Result<GroupConfig, String> {
    let parsed;
    let d = if raw.is_null() || raw == "" {
        parsed = json!({});
        &parsed
    } else if let Some(s) = raw.as_str() {
        parsed = serde_json::from_str::<Value>(s)
            .map_err(|_| "defaults must be a valid JSON object.")?;
        &parsed
    } else {
        raw
    };
    let d = d.as_object().ok_or("defaults must be a JSON object.")?;
    if let Some(v) = d.get("error") {
        return Err(text(v));
    }
    if let Some(v) = d.get("username") {
        g.username = Some(string(v));
        if !d.contains_key("identityId") && g.identity_id.as_ref().is_some_and(|s| !s.is_empty()) {
            g.identity_id = Some(String::new());
            clear_credentials(&mut g);
        }
    }
    if let Some(v) = d.get("startupCommand") {
        g.startup_command = Some(string(v));
    }
    if let Some(v) = d.get("moshServerPath") {
        g.mosh_server_path = Some(string(v));
    }
    if let Some(v) = d.get("identityId") {
        let id = string(v);
        if id.is_empty() {
            if !d.contains_key("username") {
                g.username = None;
            }
            g.auth_method = None;
        } else {
            let item = p
                .identities
                .iter()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("Identity \"{id}\" was not found."))?;
            clear_credentials(&mut g);
            g.username = Some(item.username.clone());
            g.auth_method = Some(match item.auth_method {
                IdentityAuthMethod::Password => HostAuthMethod::Password,
                IdentityAuthMethod::Key => HostAuthMethod::Key,
                IdentityAuthMethod::Certificate => HostAuthMethod::Certificate,
            });
        }
        g.identity_id = Some(id);
    }
    let direct = d
        .get("directProxy")
        .map(|v| boolean(v, "directProxy"))
        .transpose()?;
    if let Some(v) = d.get("proxyProfileId") {
        let id = string(v);
        if !id.is_empty() {
            if direct == Some(true) {
                return Err("directProxy and proxyProfileId cannot both be set.".into());
            }
            if !p.proxy_profiles.iter().any(|i| i.id == id) {
                return Err(format!("Proxy profile \"{id}\" was not found."));
            }
        }
        g.proxy_profile_id = (!id.is_empty()).then_some(id);
        g.proxy_config = None;
        g.direct_proxy = None;
    }
    if let Some(direct) = direct {
        g.direct_proxy = direct.then_some(true);
        if direct {
            g.proxy_profile_id = None;
            g.proxy_config = None;
        }
    }
    if let Some(v) = d.get("jumpHostIds") {
        g.host_chain = Some(HostChainConfig {
            host_ids: jump_ids(v, hosts, configs)?,
            extras: Default::default(),
        });
    }
    if let Some(v) = d.get("environmentVariables") {
        g.environment_variables = Some(
            v.as_object()
                .ok_or("environmentVariables must be a JSON object.")?
                .iter()
                .map(|(k, v)| EnvVar {
                    name: k.clone(),
                    value: string(v),
                })
                .collect(),
        );
    }
    if let Some(v) = d.get("moshEnabled") {
        g.mosh_enabled = Some(boolean(v, "moshEnabled")?);
    }
    if let Some(v) = d.get("etEnabled") {
        g.et_enabled = Some(boolean(v, "etEnabled")?);
    }
    if g.mosh_enabled == Some(true) && g.et_enabled == Some(true) {
        return Err("Mosh and ET cannot both be enabled.".into());
    }
    if let Some(v) = d.get("etPort") {
        let port = if v == true {
            Some(1.)
        } else {
            string(v).trim().parse::<f64>().ok()
        };
        g.et_port = Some(
            port.filter(|x| x.fract() == 0. && (1.0..=65535.).contains(x))
                .ok_or("etPort must be between 1 and 65535.")? as u16,
        );
    }
    Ok(g)
}

fn ssh(protocol: Option<&HostProtocol>) -> bool {
    protocol.is_none_or(|p| p.as_str() == "ssh")
}
fn incompatible(protocol: Option<&HostProtocol>, mosh: Option<bool>, et: Option<bool>) -> bool {
    let (m, e) = (mosh == Some(true), et == Some(true));
    (m && e) || ((m || e) && !ssh(protocol))
}

struct Inventory {
    groups: Vec<String>,
    configs: Vec<GroupConfig>,
    hosts: Vec<Host>,
}

impl Inventory {
    fn effective(&self) -> Vec<Host> {
        self.hosts
            .iter()
            .map(|h| resolve_effective_host(h, &self.configs, None).host)
            .collect()
    }

    fn paths(&self) -> impl Iterator<Item = &str> {
        self.groups
            .iter()
            .map(String::as_str)
            .chain(self.configs.iter().map(|g| g.path.as_str()))
    }

    fn bad_transports(&self, hosts: &[Host]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in self.paths() {
            let g = inherited_group_config(path, &self.configs);
            if incompatible(g.protocol.as_ref(), g.mosh_enabled, g.et_enabled) {
                bad.push(format!("group:{path}"));
            }
        }
        for h in hosts {
            if incompatible(h.protocol.as_ref(), h.mosh_enabled, h.et_enabled) {
                bad.push(format!("host:{}", h.id));
            }
        }
        bad
    }
}

pub(super) fn jump_errors(hosts: &[Host]) -> Vec<(String, String)> {
    let protocols: HashMap<_, _> = hosts
        .iter()
        .map(|h| (&h.id, ssh(h.protocol.as_ref())))
        .collect();
    let mut issues = vec![];
    for h in hosts {
        if let Some(chain) = &h.host_chain {
            for id in &chain.host_ids {
                let error = match protocols.get(id) {
                    _ if id == &h.id => {
                        format!("Host \"{id}\" cannot use itself as an inherited jump host.")
                    }
                    None => format!("Jump host \"{id}\" was not found."),
                    Some(false) => {
                        format!("Jump host \"{id}\" does not support SSH jump connections.")
                    }
                    Some(true) => continue,
                };
                issues.push((h.id.clone(), error));
            }
        }
    }
    issues
}

fn validate(
    before: &Inventory,
    after: &Inventory,
    renames: Option<&HashMap<String, String>>,
) -> Result<(), String> {
    let old = before.effective();
    let next = after.effective();
    if let Some(renames) = renames {
        let known: HashSet<_> = before.bad_transports(&old).into_iter().collect();
        for issue in after.bad_transports(&next) {
            let key = issue
                .strip_prefix("group:")
                .and_then(|path| renames.get(path))
                .map(|path| format!("group:{path}"))
                .unwrap_or(issue);
            if !known.contains(&key) {
                return Err(format!(
                    "{key} has incompatible inherited Mosh, ET, or protocol settings."
                ));
            }
        }
        for id in after
            .configs
            .iter()
            .filter_map(|g| g.host_chain.as_ref())
            .flat_map(|c| &c.host_ids)
        {
            if old.iter().any(|h| &h.id == id && ssh(h.protocol.as_ref()))
                && next
                    .iter()
                    .any(|h| &h.id == id && !ssh(h.protocol.as_ref()))
            {
                return Err(format!("Host \"{id}\" is still used as a group jump host and must keep an SSH connection type."));
            }
        }
    }
    let known: HashSet<_> = jump_errors(&old).into_iter().collect();
    if let Some((_, error)) = jump_errors(&next)
        .into_iter()
        .find(|issue| !known.contains(issue))
    {
        return Err(error);
    }
    Ok(())
}

fn remove(p: &mut SyncPayload, before: &Inventory, path: &str, a: &Value) -> Result<Value, String> {
    let delete = match a.get("deleteHosts") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => boolean(&Value::String(s.trim().into()), "deleteHosts")?,
        _ => return Err("deleteHosts must be true or false.".into()),
    };
    if path.is_empty() || !before.groups.iter().any(|g| g == path) {
        return Err(format!("Group \"{path}\" was not found."));
    }
    let sources: Vec<_> = p
        .extras
        .get("managedSources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s["groupName"].as_str())
        .collect();
    if sources.iter().any(|g| inside(g, path)) {
        return Err("Managed groups must be unmanaged before the AI can delete them.".into());
    }
    let managed = sources.iter().any(|g| inside(path, g));
    let mut next = Inventory {
        groups: before
            .groups
            .iter()
            .filter(|g| !inside(g, path))
            .cloned()
            .collect(),
        configs: before
            .configs
            .iter()
            .filter(|g| !inside(&g.path, path))
            .cloned()
            .collect(),
        hosts: vec![],
    };
    for h in &before.hosts {
        let mut h = h.clone();
        if h.group.as_deref().is_some_and(|g| inside(g, path)) {
            if delete {
                if find_vault_group_config_jump_reference(&next.configs, &h.id).is_some() {
                    return Err(format!(
                        "Host \"{}\" is still used as a group jump host.",
                        h.id
                    ));
                }
                continue;
            }
            h.group = None;
            if !managed {
                h.managed_source_id = None;
            }
        }
        next.hosts.push(h);
    }
    validate(before, &next, None)?;
    p.hosts = next.hosts;
    p.custom_groups = next.groups;
    p.group_configs = next.configs;
    remove_snippet_target_group_paths(&mut p.snippets, &[path.into()]);
    Ok(json!({"ok":true,"path":string(&a["path"]),"deletedHosts":delete}))
}

pub(super) fn apply(p: &mut SyncPayload, name: &str, a: &Value) -> Result<Value, String> {
    let path = normalize(&string(&a["path"]));
    let before = Inventory {
        groups: p.custom_groups.clone(),
        configs: p.group_configs.clone(),
        hosts: p.hosts.clone(),
    };
    if name == "vault_groups_delete" {
        return remove(p, &before, &path, a);
    }
    let create = name == "vault_groups_create";
    if path.is_empty() {
        return Err("path is required.".into());
    }
    if before.groups.contains(&path) == create {
        return Err(if create {
            format!("Group \"{path}\" already exists.")
        } else {
            format!("Group \"{path}\" was not found.")
        });
    }
    let dest = if a["newPath"].is_null() {
        path.clone()
    } else {
        normalize(&text(&a["newPath"]))
    };
    if dest.is_empty() {
        return Err("newPath must not be empty.".into());
    }
    if dest.starts_with(&format!("{path}/")) {
        return Err("A group cannot be moved inside itself.".into());
    }
    let rename = |v: &str| {
        if inside(v, &path) {
            format!("{dest}{}", &v[path.len()..])
        } else {
            v.to_owned()
        }
    };
    let occupied: HashSet<_> = before.paths().filter(|g| !inside(g, &path)).collect();
    let mut renamed = HashMap::new();
    for old in before.paths().filter(|g| inside(g, &path)) {
        let to = rename(old);
        if occupied.contains(to.as_str()) {
            return Err(format!("Group \"{to}\" already exists."));
        }
        renamed.insert(to, old.to_owned());
    }
    if create && dest != path && occupied.contains(dest.as_str()) {
        return Err(format!("Group \"{dest}\" already exists."));
    }
    let mut next = Inventory {
        groups: before.groups.iter().map(|g| rename(g)).collect(),
        configs: before
            .configs
            .iter()
            .filter(|g| g.path != path)
            .cloned()
            .collect(),
        hosts: before.hosts.clone(),
    };
    if create {
        next.groups.push(dest.clone());
    }
    let mut seen = HashSet::new();
    next.groups.retain(|g| seen.insert(g.clone()));
    for g in &mut next.configs {
        g.path = rename(&g.path);
    }
    for h in &mut next.hosts {
        if let Some(g) = &mut h.group {
            *g = rename(g);
        }
    }
    let mut config = before
        .configs
        .iter()
        .find(|g| g.path == path)
        .cloned()
        .unwrap_or_default();
    config.path = dest.clone();
    next.configs.push(config.clone());
    let patched = patch(config, &a["defaults"], p, &next.hosts, &next.configs)?;
    let reply = json!({"ok":true,"group":group_summary(&patched)});
    *next.configs.last_mut().unwrap() = patched;
    validate(&before, &next, Some(&renamed))?;
    if let Some(sources) = p
        .extras
        .get_mut("managedSources")
        .and_then(Value::as_array_mut)
    {
        for s in sources {
            if let Some(g) = s["groupName"].as_str() {
                s["groupName"] = rename(g).into();
            }
        }
    }
    if !create {
        remap_snippet_target_group_paths(&mut p.snippets, &path, &dest);
    }
    p.custom_groups = next.groups;
    p.group_configs = next.configs;
    p.hosts = next.hosts;
    Ok(reply)
}

#[cfg(test)]
mod tests;
