//! Check address-book references without opening a connection or resolving secrets.
use crate::models::{GroupConfig, Host, HostChainConfig, ProxyProfile};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) fn proxy(config: &Value) -> bool {
    network_proxy(config, false)
}

fn network_proxy(config: &Value, same_profile: bool) -> bool {
    (matches!(config["type"].as_str(), Some("http" | "socks5")) || (same_profile && config["type"] == "openvpn"))
        && config["host"].as_str().is_some_and(|s| {
            !s.is_empty()
                && !s
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '@' | '/' | '\\'))
        })
        && config["port"]
            .as_u64()
            .is_some_and(|n| if config["type"] == "openvpn" { n == 0 } else { (1..=65535).contains(&n) })
        && config.as_object().is_some_and(|map| {
            map.keys().all(|k| match k.as_str() {
                "type" | "host" | "port" | "username" => true,
                "password" => {
                    (same_profile && config[k].is_null())
                        || config[k]
                            .as_str()
                            .is_some_and(|s| s.is_empty() || s.starts_with("enc:v1:"))
                }
                "identityId" => same_profile,
                "command" => same_profile && (config[k].is_null() || config[k] == ""),
                _ => same_profile && super::same_profile::metadata(k, &config[k]),
            })
        })
}

// Electron 1.2.4 persists ProxyCommand as type/host/port/command after
// normalizeManualProxyConfig. Optional username/password/identityId may still
// appear as null or empty leftovers.
fn command_proxy(config: &Value) -> bool {
    config["type"].as_str() == Some("command")
        && config["command"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        && config["host"]
            .as_str()
            .is_some_and(|s| !s.chars().any(char::is_control))
        && config["port"]
            .as_u64()
            .is_some_and(|n| n <= u16::MAX as u64)
        && config.as_object().is_some_and(|map| {
            map.iter().all(|(k, v)| match k.as_str() {
                "type" | "host" | "port" | "command" => true,
                "username" | "identityId" => v.is_null() || v.as_str().is_some_and(str::is_empty),
                "password" => {
                    v.is_null()
                        || v.as_str()
                            .is_some_and(|s| s.is_empty() || s.starts_with("enc:v1:"))
                }
                _ => super::same_profile::metadata(k, v),
            })
        })
}

pub(super) fn proxy_for(config: &Value, same_profile: bool) -> bool {
    if same_profile && (config.get("gpuiInvalidPort").is_some() || config.get("gpuiInvalidProxyType").is_some()) {
        // Validate the remaining fields without ever treating this proxy as direct.
        return matches!(config["type"].as_str(), Some("http" | "socks5"))
            && config.as_object().is_some_and(|map| map.iter().all(|(k,v)| match k.as_str() {
                "type" | "host" | "port" | "username" | "identityId" => true,
                "password" => v.is_null() || v == "" || v.as_str().is_some_and(|s| s.starts_with("enc:v1:")),
                "gpuiInvalidPort" | "gpuiInvalidProxyType" => super::same_profile::metadata("",v),
                _ => super::same_profile::metadata(k,v),
            }));
    }
    network_proxy(config, same_profile) || (same_profile && command_proxy(config))
}

pub(super) fn independent_of_default(host: &Host, groups: &[GroupConfig]) -> bool {
    if host.serial_config.is_some()
        || host
            .protocol
            .as_ref()
            .is_some_and(|p| p.built_in().is_none() || p.as_str() == "local")
    {
        return true;
    }
    // A false host directProxy flag can suppress an inherited direct override.
    // Check the actual runtime selection without supplying a fallback profile.
    let resolved = crate::host_tree::resolve_effective_host(host, groups, None);
    resolved.host.direct_proxy == Some(true) || resolved.effective_proxy.is_some()
}

pub(super) fn duplicates(rows: &[Value]) -> HashSet<String> {
    let mut ids = HashSet::new();
    rows.iter()
        .filter_map(|item| item["id"].as_str())
        .filter(|id| !ids.insert(*id))
        .map(str::to_owned)
        .collect()
}

pub(super) fn profiles(rows: Vec<Value>, same_profile: bool) -> Vec<ProxyProfile> {
    let repeated = duplicates(&rows);
    rows.into_iter()
        .filter(|row| proxy_for(&row["config"], same_profile))
        .filter_map(|row| serde_json::from_value::<ProxyProfile>(row).ok())
        .filter(|p| {
            !p.id.trim().is_empty()
                && !repeated.contains(&p.id)
                && if same_profile {
                    p.id.trim() == p.id
                        && p.extras
                            .iter()
                            .all(|(k, v)| super::same_profile::metadata(k, v))
                } else {
                    p.extras.is_empty() && p.config.extras.is_empty()
                }
        })
        .collect()
}

// Topological traversal. Each group depends on its nearest configured parent,
// each host on its group. A missing jump or a cycle leaves its entire branch
// unresolved. Never shorten a route to make a connection importable.
pub(super) fn retain_complete(
    hosts: &mut Vec<Host>,
    groups: &mut Vec<GroupConfig>,
    blocked: &mut HashSet<String>,
) {
    let by_id: HashMap<_, _> = hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            h.serial_config.is_none() && h.protocol.as_ref().is_none_or(|p| p.built_in().is_some() && p.as_str() != "local")
        })
        .map(|(i, h)| (h.id.as_str(), i))
        .collect();
    let by_path: HashMap<_, _> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.path.as_str(), i + hosts.len()))
        .collect();
    let count = hosts.len() + groups.len();
    let mut children = vec![Vec::new(); count];
    let mut remaining = vec![0usize; count];
    let mut ready = vec![];
    let mut record = |idx: usize, mut path: &str, chain: Option<&HostChainConfig>| {
        while !path.is_empty() {
            if let Some(&parent) = by_path.get(path) {
                children[parent].push(idx);
                remaining[idx] += 1;
                break;
            }
            path = path.rsplit_once('/').map_or("", |(p, _)| p);
        }
        if let Some(chain) = chain {
            for jump in &chain.host_ids {
                remaining[idx] += 1;
                if let Some(&parent) = by_id.get(jump.as_str()) {
                    children[parent].push(idx);
                }
            }
        }
        if remaining[idx] == 0 {
            ready.push(idx);
        }
    };
    for (i, host) in hosts.iter().enumerate() {
        record(
            i,
            host.group.as_deref().unwrap_or_default(),
            host.host_chain.as_ref(),
        );
    }
    for (i, group) in groups.iter().enumerate() {
        let parent = group.path.rsplit_once('/').map_or("", |(p, _)| p);
        record(i + hosts.len(), parent, group.host_chain.as_ref());
    }
    while let Some(i) = ready.pop() {
        for &child in &children[i] {
            remaining[child] -= 1;
            if remaining[child] == 0 {
                ready.push(child);
            }
        }
    }
    let mut unresolved = remaining.into_iter();
    hosts.retain(|_| unresolved.next() == Some(0));
    groups.retain(|group| {
        if unresolved.next() == Some(0) {
            return true;
        }
        blocked.insert(group.path.clone());
        false
    });
}
