//! OpenSSH text export, matching domain/sshConfigSerializer.ts.
use super::{DomainError, Host, HostProtocol};
use std::collections::{HashMap, HashSet};

fn validate(value: &str, field: &str) -> Result<(), DomainError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(DomainError::Validation(format!(
            "{field} contains an invalid control character."
        )));
    }
    Ok(())
}

fn argument(value: &str) -> String {
    if value
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\\' | '#'))
    {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.into()
    }
}

pub fn safe_ssh_alias(label: &str, hostname: &str) -> Result<String, DomainError> {
    validate(label, "Host label")?;
    validate(hostname, "Host hostname")?;
    let compact = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{feff}')
            .collect::<String>()
    };
    let mut alias = compact(label);
    if alias.is_empty() {
        alias = compact(hostname);
    }
    if alias.is_empty() {
        return Err(DomainError::Validation(
            "Host alias must not be empty.".into(),
        ));
    }
    if alias.starts_with('-')
        || alias.starts_with("netcatty-encoded-")
        || alias.contains(['"', '\\', '*', '?', '!', ',', '[', ']', '@', '#'])
    {
        let mut encoded = String::from("netcatty-encoded-");
        use std::fmt::Write;
        for byte in alias.bytes() {
            write!(encoded, "{byte:02x}").expect("writing to String");
        }
        Ok(encoded)
    } else {
        Ok(alias)
    }
}

fn jump(host: &Host, managed: &HashSet<&str>) -> Result<String, DomainError> {
    validate(&host.label, "Jump host label")?;
    validate(&host.hostname, "Jump host hostname")?;
    validate(&host.username, "Jump host username")?;
    if host.username.starts_with('-')
        || host
            .username
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ',' | '#'))
    {
        return Err(DomainError::Validation("Jump host username contains SSH ProxyJump separator characters.".into()));
    }
    let name = if managed.contains(host.id.as_str()) && !host.label.is_empty() {
        safe_ssh_alias(&host.label, &host.hostname)?
    } else {
        if host.hostname.starts_with('-')
            || host
                .hostname
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, ',' | '@' | '#'))
        {
            return Err(DomainError::Validation("Jump host hostname contains SSH ProxyJump separator characters.".into()));
        }
        host.hostname.clone()
    };
    let mut text = if host.username.is_empty() {
        String::new()
    } else {
        format!("{}@", host.username)
    };
    if name.contains(':') && !name.starts_with('[') {
        text.push_str(&format!("[{name}]"));
    } else {
        text.push_str(&name);
    }
    if let Some(port) = host.port.filter(|n| *n != 0 && *n != 22) {
        text.push_str(&format!(":{port}"));
    }
    Ok(text)
}

pub fn serialize_ssh_hosts(hosts: &[Host], all_hosts: &[Host]) -> Result<String, DomainError> {
    let ssh = |host: &Host| {
        host.protocol
            .as_ref()
            .map(HostProtocol::as_str)
            .unwrap_or("ssh")
            == "ssh"
    };
    let managed: HashSet<_> = hosts
        .iter()
        .filter(|h| ssh(h))
        .map(|h| h.id.as_str())
        .collect();
    let all: HashMap<_, _> = all_hosts.iter().map(|h| (h.id.as_str(), h)).collect();
    let mut blocks = Vec::new();
    let yes_no = |enabled| if enabled { "yes" } else { "no" };
    for host in hosts.iter().filter(|h| ssh(h)) {
        let alias = safe_ssh_alias(&host.label, &host.hostname)?;
        validate(&host.username, "Host username")?;
        let mut lines = vec![format!("Host {alias}")];
        let mut push = |field: &str, value: String| lines.push(format!("    {field} {value}"));
        if host.hostname != alias {
            push("HostName", argument(&host.hostname));
        }
        if !host.username.is_empty() {
            push("User", argument(&host.username));
        }
        if let Some(port) = host.port.filter(|n| *n != 0 && *n != 22) {
            push("Port", port.to_string());
        }
        if host.x11_forwarding == Some(true) && host.mosh_enabled != Some(true) {
            push("ForwardX11", "yes".into());
        }
        for path in host.identity_file_paths.iter().flatten() {
            validate(path, "IdentityFile path")?;
            push("IdentityFile", argument(path));
        }
        let add_keys = host.effective_add_keys_to_agent();
        let keychain = host.effective_use_keychain();
        let uses_keychain =
            keychain == Some(true) && add_keys.is_some_and(|s| s.eq_ignore_ascii_case("yes"));
        let agent = match (host.use_ssh_agent, host.identity_agent.as_deref()) {
            (Some(false), _) => Some("none"),
            (Some(true), Some(s)) if s.eq_ignore_ascii_case("none") => Some("${SSH_AUTH_SOCK}"),
            (Some(true), None) if !uses_keychain => Some("${SSH_AUTH_SOCK}"),
            (_, agent) => agent,
        };
        if let Some(agent) = agent {
            validate(agent, "IdentityAgent")?;
            push("IdentityAgent", argument(agent));
        }
        if let Some(flag) = host.identities_only {
            push("IdentitiesOnly", yes_no(flag).into());
        }
        if let Some(value) = add_keys {
            validate(value, "AddKeysToAgent")?;
            push("AddKeysToAgent", value.into());
        }
        if let Some(flag) = keychain {
            push("UseKeychain", yes_no(flag).into());
        }
        if let Some(chain) = &host.host_chain {
            let hops = chain
                .host_ids
                .iter()
                .filter_map(|id| all.get(id.as_str()))
                .map(|h| jump(h, &managed))
                .collect::<Result<Vec<_>, _>>()?;
            if !hops.is_empty() {
                push("ProxyJump", hops.join(","));
            }
        }
        blocks.push(lines.join("\n"));
    }
    Ok(blocks.join("\n\n") + "\n")
}

const MANAGED_START: &str = "# BEGIN NETCATTY MANAGED - DO NOT EDIT THIS BLOCK";
const MANAGED_END: &str = "# END NETCATTY MANAGED";

/// Reauthorization is stricter than an update: no inferred host matching,
/// incomplete blocks, duplicate delimiters or ignored directives.
pub fn matches_managed_ssh_projection(text: &str, projection: &str) -> bool {
    if text == projection { return true; }
    let block = format!("{MANAGED_START}\n{projection}{MANAGED_END}");
    text.matches(MANAGED_START).count() == 1
        && text.matches(MANAGED_END).count() == 1
        && text.split_once(&block).is_some_and(|(before, after)| {
            (before.is_empty() || before.ends_with('\n'))
                && (after.is_empty() || after.starts_with('\n') || after.starts_with("\r\n"))
        })
}

fn literal_match(value: &str) -> bool {
    !value.chars().any(|c| {
        c.is_whitespace() || matches!(c, '\0' | '*' | '?' | '!' | ',' | '[' | ']' | '@' | '#')
    })
}

/// Replace the managed block, preserving unrelated hosts, comments and Match clauses.
pub fn merge_managed_ssh_config(
    existing: &str,
    hosts: &[Host],
    all: &[Host],
) -> Result<String, DomainError> {
    let serialized = serialize_ssh_hosts(hosts, all)?;
    let block = format!("{MANAGED_START}\n{serialized}{MANAGED_END}");
    if let Some((before, after)) = existing
        .split_once(MANAGED_START)
        .and_then(|(before, rest)| {
            rest.split_once(MANAGED_END)
                .map(|(_, after)| (before, after))
        })
    {
        return Ok(format!("{before}{block}{after}"));
    }
    let mut names = HashSet::new();
    for host in hosts.iter().filter(|h| {
        h.protocol
            .as_ref()
            .map(HostProtocol::as_str)
            .unwrap_or("ssh")
            == "ssh"
    }) {
        if literal_match(&host.hostname) {
            names.insert(host.hostname.to_lowercase());
        }
        if !host.label.is_empty() {
            names.insert(safe_ssh_alias(&host.label, &host.hostname)?.to_lowercase());
        }
    }
    let lines: Vec<_> = existing
        .split('\n')
        .map(|s| s.strip_suffix('\r').unwrap_or(s))
        .collect();
    let mut starts = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        let Some(key) = words.next() else {
            continue;
        };
        if key.eq_ignore_ascii_case("host") || key.eq_ignore_ascii_case("match") {
            starts.push((
                i,
                key.eq_ignore_ascii_case("host"),
                words.collect::<Vec<_>>(),
            ));
        }
    }
    let mut result = Vec::new();
    let preamble = lines[..starts.first().map_or(lines.len(), |s| s.0)].join("\n");
    if !preamble.trim().is_empty() {
        result.push(preamble);
    }
    for (pos, (i, is_host, patterns)) in starts.iter().enumerate() {
        let end = starts.get(pos + 1).map_or(lines.len(), |s| s.0);
        let keep: Vec<_> = patterns
            .iter()
            .copied()
            .filter(|name| !names.contains(&name.to_lowercase()))
            .collect();
        if !is_host || keep.len() == patterns.len() {
            result.push(lines[*i..end].join("\n"));
        } else if !keep.is_empty() {
            let mut rest = vec![format!("Host {}", keep.join(" "))];
            rest.extend(lines[i + 1..end].iter().map(|s| s.to_string()));
            result.push(rest.join("\n"));
        }
    }
    result.push(block + "\n");
    Ok(result.join("\n\n"))
}
