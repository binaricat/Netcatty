//! Vault import reads literal Host declarations, without evaluating the file as a shell or following Include directives.
use super::{
    BuiltInHostProtocol, DomainError, Host, HostProtocol, OpenSshConfigImporter, VaultImportResult,
    validate_session_draft,
};
use crate::models::HostChainConfig;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Default)]
struct Block {
    aliases: Vec<String>,
    options: HashMap<String, String>,
    identities: Vec<String>,
    port: Option<u16>,
}

pub(super) fn port(value: &str) -> Option<u16> {
    let value = value.trim();
    let digits: String = value
        .strip_prefix('+')
        .unwrap_or(value)
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<u16>().ok().filter(|n| *n > 0)
}

fn unquote(value: &str) -> String {
    let value = value.strip_prefix(['\'', '"']).unwrap_or(value);
    value.strip_suffix(['\'', '"']).unwrap_or(value).to_owned()
}

fn blocks(text: &str) -> Vec<(String, Block)> {
    let mut raw: Vec<Block> = Vec::new();
    let mut current: Option<&mut Block> = None;
    for line in text.lines() {
        let mut words = line
            .split('#')
            .next()
            .unwrap_or("")
            .split(|c: char| c.is_whitespace() || c == '\u{feff}')
            .filter(|word| !word.is_empty());
        let Some(keyword) = words.next() else {
            continue;
        };
        let key = keyword.to_ascii_lowercase();
        if key == "host" {
            raw.push(Block {
                aliases: words
                    .filter(|s| !s.starts_with('!') && !s.contains(['*', '?']))
                    .map(str::to_owned)
                    .collect(),
                ..Default::default()
            });
            current = raw.last_mut();
            continue;
        }
        if key == "match" {
            current = None;
            continue;
        }
        let Some(block) = current.as_deref_mut() else {
            continue;
        };
        let value = words.collect::<Vec<_>>().join(" ");
        if value.is_empty() {
            continue;
        }
        match key.as_str() {
            "identityfile" => block.identities.push(unquote(&value)),
            "port" => block.port = port(&value),
            "hostname" | "user" | "proxyjump" | "identityagent" | "identitiesonly"
            | "addkeystoagent" | "usekeychain" | "forwardx11" => {
                block.options.insert(key, value);
            }
            _ => {}
        }
    }
    let mut by_alias: HashMap<String, usize> = HashMap::new();
    let mut merged: Vec<(String, Block)> = Vec::new();
    for block in raw {
        for alias in block.aliases {
            if let Some(&index) = by_alias.get(&alias) {
                let dest = &mut merged[index].1;
                dest.port = dest.port.or(block.port);
                for (k, v) in &block.options {
                    dest.options.entry(k.clone()).or_insert_with(|| v.clone());
                }
                for path in &block.identities {
                    if !dest.identities.contains(path) {
                        dest.identities.push(path.clone());
                    }
                }
            } else {
                by_alias.insert(alias.clone(), merged.len());
                merged.push((
                    alias,
                    Block {
                        options: block.options.clone(),
                        identities: block.identities.clone(),
                        port: block.port,
                        ..Default::default()
                    },
                ));
            }
        }
    }
    merged
}

fn ssh_host(label: &str, hostname: &str, username: &str, port: Option<u16>) -> Host {
    Host {
        id: Uuid::new_v4().to_string(),
        label: label.into(),
        hostname: hostname.into(),
        username: username.into(),
        port: Some(port.unwrap_or(22)),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
        ssh_input_compatibility: Some(false),
        os_override: Some("auto".into()),
        created_at: Some(chrono::Utc::now().timestamp_millis()),
        ..Default::default()
    }
}

pub(super) fn hop(value: &str) -> Option<Host> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("none") {
        return None;
    }
    if value.starts_with("ssh://") {
        let url = url::Url::parse(value).ok()?;
        // A parsed hostless URI still reaches draft validation in Electron.
        // Dropping it here could silently import the destination without its jump.
        let hostname = url.host_str().unwrap_or_default();
        return Some(ssh_host(hostname, hostname, url.username(), url.port()));
    }
    let (user, address) = value.split_once('@').unwrap_or(("", value));
    let (hostname, p) =
        if let Some(bracketed) = address.strip_prefix('[') {
            // A missing closing bracket does not turn the final IPv6 segment into a port.
            match bracketed.split_once(']') {
                Some((host, suffix)) => (host, suffix.strip_prefix(':').and_then(port)),
                None => (address, None),
            }
        } else if let Some((host, p)) = address
            .rsplit_once(':')
            .and_then(|(s, n)| port(n).map(|v| (s, v)))
        {
            (host, Some(p))
        } else {
            (address, None)
        };
    (!hostname.is_empty()).then(|| ssh_host(hostname, hostname, user, p))
}

// Walk the current links without recursing on the size of the imported file.
fn contains_cycle(
    start: usize,
    hosts: &[Host],
    positions: &HashMap<String, usize>,
    acyclic: &mut HashSet<usize>,
) -> bool {
    let mut path = HashSet::new();
    let mut stack = vec![(start, false)];
    while let Some((index, leave)) = stack.pop() {
        if leave {
            path.remove(&index);
            acyclic.insert(index);
            continue;
        }
        if acyclic.contains(&index) {
            continue;
        }
        if !path.insert(index) {
            return true;
        }
        stack.push((index, true));
        if let Some(chain) = &hosts[index].host_chain {
            stack.extend(
                chain
                    .host_ids
                    .iter()
                    .rev()
                    .filter_map(|id| positions.get(id).map(|&i| (i, false))),
            );
        }
    }
    false
}

pub(super) fn parse(
    text: &str,
    settings: &OpenSshConfigImporter,
) -> Result<VaultImportResult, DomainError> {
    let mut result = VaultImportResult::default();
    result.groups.extend(settings.default_group.clone());
    let mut hops = HashMap::new();
    for (alias, block) in blocks(text) {
        result.stats.parsed += 1;
        let read = |key: &str| block.options.get(key).map(String::as_str);
        let hostname = read("hostname").unwrap_or(&alias);
        if !netcatty_quick_connect::is_quick_connect_input(hostname) {
            result.warnings.push(format!(
                "ssh_config: skipped host \"{alias}\" (invalid hostname)."
            ));
            result.stats.skipped += 1;
            continue;
        }
        let mut h = ssh_host(&alias, hostname, read("user").unwrap_or(""), block.port);
        validate_session_draft(&h)?;
        h.group = settings.default_group.clone();
        h.managed_source_id = settings.managed_source_id.clone();
        if !block.identities.is_empty() {
            h.identity_file_paths = Some(block.identities);
        }
        h.identity_agent = read("identityagent").map(unquote);
        let flag = |key| read(key).map(|s| s.eq_ignore_ascii_case("yes"));
        h.identities_only = flag("identitiesonly");
        h.x11_forwarding = flag("forwardx11");
        let keys = read("addkeystoagent").map(str::to_lowercase);
        let keychain = flag("usekeychain");
        h.add_keys_to_agent = keys.clone();
        h.use_keychain = keychain;
        h.use_ssh_agent = h
            .identity_agent
            .as_ref()
            .map(|s| !s.eq_ignore_ascii_case("none"))
            .or_else(|| (keychain == Some(true) && keys.as_deref() == Some("yes")).then_some(true));
        // A later duplicate with ProxyJump none must not clear a routed
        // endpoint when its aliases are merged.
        if let Some(jumps) = read("proxyjump").filter(|s| !s.eq_ignore_ascii_case("none")) {
            hops.insert((h.hostname.to_lowercase(), h.port), jumps.to_owned());
        }
        result.hosts.push(h);
    }
    result.stats.duplicates += result.dedupe_source_hosts();
    let mut by_label: HashMap<_, _> = result
        .hosts
        .iter()
        .map(|h| (h.label.to_lowercase(), h.id.clone()))
        .collect();
    let mut by_name: HashMap<_, _> = result
        .hosts
        .iter()
        .map(|h| (h.hostname.to_lowercase(), h.id.clone()))
        .collect();
    let mut inline = Vec::new();
    for h in &mut result.hosts {
        let Some(jumps) = hops.get(&(h.hostname.to_lowercase(), h.port)) else {
            continue;
        };
        let mut chain = Vec::new();
        let mut added = Vec::new();
        for mut item in jumps.split(',').filter_map(hop) {
            let name = item.hostname.to_lowercase();
            let id = if let Some(id) = by_label.get(&name).or_else(|| by_name.get(&name)) {
                id.clone()
            } else {
                // Electron resolves named hops first. Only an unmatched hop creates
                // a new connection, so validate its endpoint before attaching it.
                added.push(item.hostname.clone());
                item.hostname = item.hostname.trim().to_owned();
                item.label.clone_from(&item.hostname);
                item.username = item.username.trim().to_owned();
                validate_session_draft(&item)?;
                if item.port == Some(0) {
                    return Err(DomainError::Import(
                        "port must be an integer between 1 and 65535.".into(),
                    ));
                }
                let name = item.hostname.to_lowercase();
                let id = item.id.clone();
                item.group = settings.default_group.clone();
                item.managed_source_id = settings.managed_source_id.clone();
                by_label.insert(name.clone(), id.clone());
                by_name.insert(name, id.clone());
                inline.push(item);
                id
            };
            if !chain.contains(&id) {
                chain.push(id);
            }
        }
        if chain.contains(&h.id) {
            result.warnings.push(format!(
                "ssh_config: detected circular reference in ProxyJump for \"{}\", skipping chain.",
                h.label
            ));
            continue;
        }
        if !chain.is_empty() {
            h.host_chain = Some(HostChainConfig {
                host_ids: chain,
                ..Default::default()
            });
        }
        if !added.is_empty() {
            result.warnings.push(format!(
                "ssh_config: created inline jump host(s) for \"{}\": {}",
                h.label,
                added.join(", ")
            ));
        }
    }
    result.hosts.extend(inline);
    let index = result
        .hosts
        .iter()
        .enumerate()
        .map(|(i, h)| (h.id.clone(), i))
        .collect();
    let mut acyclic = HashSet::new();
    for i in 0..result.hosts.len() {
        if result.hosts[i].host_chain.is_some()
            && contains_cycle(i, &result.hosts, &index, &mut acyclic)
        {
            let host = &mut result.hosts[i];
            result.warnings.push(format!("ssh_config: detected circular dependency in jump chain for \"{}\", removing chain.",host.label));
            host.host_chain = None;
            acyclic.insert(i);
        }
    }
    // Inline jumps increase imported hosts without adding source patterns.
    result.stats.imported = result.hosts.len();
    Ok(result)
}
