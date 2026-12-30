use super::*;

pub fn normalize_protocol(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tcp" | "tcp4" => "tcp",
        "tcp6" | "tcp46" => "tcp6",
        "udp" | "udp4" => "udp",
        "udp6" | "udp46" => "udp6",
        _ => "unknown",
    }
}

pub fn parse_listen_address(addr: &str) -> Option<(String, u16)> {
    let text = addr.trim();
    if text.is_empty() {
        return None;
    }
    // macOS / BSD netstat dotted port: "*.22", "127.0.0.1.631", "::1.631", "fe80::1%lo0.22"
    if let Some(dot) = text.rfind('.') {
        let port_part = &text[dot + 1..];
        if !port_part.is_empty() && port_part.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(port) = port_part.parse::<u16>() {
                let mut address = &text[..dot];
                if address.is_empty() {
                    address = "*";
                }
                if let Some((before_zone, _)) = address.split_once('%') {
                    address = before_zone;
                }
                let normalized = if matches!(address, "*" | "0.0.0.0" | "::") {
                    "*".to_string()
                } else {
                    address.to_string()
                };
                return Some((normalized, port));
            }
        }
    }

    let last_colon = text.rfind(':')?;
    if last_colon == 0 {
        return None;
    }
    let port_text = &text[last_colon + 1..];
    if port_text.is_empty() || !port_text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let port = port_text.parse::<u16>().ok()?;
    let mut address = &text[..last_colon];
    if address.starts_with('[') && address.ends_with(']') {
        address = &address[1..address.len() - 1];
    }
    if let Some((before_zone, _)) = address.split_once('%') {
        address = before_zone;
    }
    let normalized = if matches!(address, "*" | "0.0.0.0" | "::") {
        "*".to_string()
    } else {
        address.to_string()
    };
    Some((normalized, port))
}

pub fn is_wildcard_peer(peer: &str) -> bool {
    matches!(
        peer.trim(),
        "*.*" | "*:*" | "0.0.0.0:*" | ":::*" | "[::]:*" | "*."
    )
}

pub fn parse_ss_processes(info: &str) -> Vec<(String, Option<u32>)> {
    let re = Regex::new(r#"\("([^"]+)",pid=(\d+)"#).unwrap();
    let entries: Vec<(String, Option<u32>)> = re
        .captures_iter(info)
        .map(|c| (c[1].to_string(), c[2].parse::<u32>().ok()))
        .collect();
    if entries.is_empty() {
        vec![(String::new(), None)]
    } else {
        entries
    }
}

pub(super) fn port_key(protocol: &str, address: &str, port: u16, pid: Option<u32>) -> String {
    let pid_part = pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into());
    format!(
        "{}|{}|{}|{}",
        normalize_protocol(protocol),
        if address.is_empty() { "*" } else { address },
        port,
        pid_part
    )
}

pub(super) fn push_port(
    entries: &mut Vec<RichListeningPortInfo>,
    by_key: &mut HashMap<String, usize>,
    protocol_raw: &str,
    address_raw: &str,
    port: u16,
    pid_raw: Option<u32>,
    process_name: &str,
) {
    let protocol = normalize_protocol(protocol_raw);
    let address = if address_raw.is_empty() {
        "*"
    } else {
        address_raw
    };
    let pid = pid_raw.filter(|&p| p > 0);

    if pid.is_some() {
        let anon_key = port_key(protocol, address, port, None);
        if let Some(anon_idx) = by_key.remove(&anon_key) {
            entries.remove(anon_idx);
            by_key.clear();
            for (i, e) in entries.iter().enumerate() {
                by_key.insert(e.id.clone(), i);
            }
        }
    } else {
        for e in entries.iter() {
            if e.protocol == protocol && e.address == address && e.port == port && e.pid.is_some() {
                return;
            }
        }
    }

    let key = port_key(protocol, address, port, pid);
    if let Some(&idx) = by_key.get(&key) {
        if entries[idx].process_name.is_empty() && !process_name.is_empty() {
            entries[idx].process_name = process_name.to_string();
        }
        return;
    }
    let idx = entries.len();
    entries.push(RichListeningPortInfo {
        id: key.clone(),
        protocol: protocol.to_string(),
        address: address.to_string(),
        port,
        pid,
        process_name: process_name.to_string(),
    });
    by_key.insert(key, idx);
}

pub fn parse_ss_output(stdout: &str) -> Vec<RichListeningPortInfo> {
    let mut entries = Vec::new();
    let mut by_key = HashMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if low.starts_with("netid") || low.starts_with("state") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let proto = parts[0];
        let proto_low = proto.to_ascii_lowercase();
        if !proto_low.starts_with("tcp") && !proto_low.starts_with("udp") {
            continue;
        }
        let (state, local_addr, peer_addr, proc_field) =
            if parts.len() >= 6 && (parts[4].contains(':') || parts[4].contains('.')) {
                (parts[1], parts[4], parts[5], parts[6..].join(" "))
            } else {
                ("", parts[3], parts[4], parts[5..].join(" "))
            };
        let is_udp = proto_low.starts_with("udp");
        if !is_udp && !state.is_empty() && !state.eq_ignore_ascii_case("LISTEN") {
            continue;
        }
        if is_udp
            && !state.is_empty()
            && !state.eq_ignore_ascii_case("UNCONN")
            && !state.eq_ignore_ascii_case("IDLE")
            && !state.eq_ignore_ascii_case("LISTEN")
        {
            continue;
        }
        if is_udp && !peer_addr.is_empty() && !is_wildcard_peer(peer_addr) {
            continue;
        }
        let Some((address, port)) = parse_listen_address(local_addr) else {
            continue;
        };
        for (proc_name, pid) in parse_ss_processes(&proc_field) {
            push_port(
                &mut entries,
                &mut by_key,
                proto,
                &address,
                port,
                pid,
                &proc_name,
            );
        }
    }
    entries
}

pub fn parse_netstat_output(stdout: &str) -> Vec<RichListeningPortInfo> {
    let re = Regex::new(
        r"(?i)^(tcp46|udp46|tcp[46]?|udp[46]?)\s+\d+\s+\d+\s+(\S+)\s+(\S+)(?:\s+(.*))?$",
    )
    .unwrap();
    let re_pid = Regex::new(r"^(\d+)/(.+)$").unwrap();
    let mut entries = Vec::new();
    let mut by_key = HashMap::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if low.starts_with("proto") || low.starts_with("active") {
            continue;
        }
        let Some(c) = re.captures(trimmed) else {
            continue;
        };
        let proto = &c[1];
        let local = &c[2];
        let peer = &c[3];
        let rest = c.get(4).map(|m| m.as_str().trim()).unwrap_or("");
        let is_udp = proto.to_ascii_lowercase().starts_with("udp");
        let mut state = "";
        let mut pid_field = String::new();
        if !rest.is_empty() {
            let rest_parts: Vec<&str> = rest.split_whitespace().collect();
            if rest_parts[0].eq_ignore_ascii_case("LISTEN") {
                state = "LISTEN";
                pid_field = rest_parts[1..].join(" ");
            } else if is_udp && re_pid.is_match(rest_parts[0]) {
                pid_field = rest.to_string();
            } else if !is_udp {
                continue;
            }
        }
        if !is_udp {
            if !state.eq_ignore_ascii_case("LISTEN") {
                continue;
            }
        } else if !is_wildcard_peer(peer) {
            continue;
        }
        let Some((address, port)) = parse_listen_address(local) else {
            continue;
        };
        let (pid, proc_name) = if let Some(pm) = re_pid.captures(&pid_field) {
            (pm[1].parse::<u32>().ok(), pm[2].to_string())
        } else {
            (None, String::new())
        };
        push_port(
            &mut entries,
            &mut by_key,
            proto,
            &address,
            port,
            pid,
            &proc_name,
        );
    }
    entries
}

pub fn parse_lsof_output(stdout: &str) -> Vec<RichListeningPortInfo> {
    let re_prefix = Regex::new(r"(?i)^(?:TCP|UDP)\s+").unwrap();
    let re_suffix = Regex::new(r"(?i)\s+\((LISTEN|UDP)\)\s*$").unwrap();
    let re_listen = Regex::new(r"(?i)\(LISTEN\)").unwrap();
    let re_udp_word = Regex::new(r"\bUDP\b").unwrap();
    let re_tcp_word = Regex::new(r"\bTCP\b").unwrap();

    let mut entries = Vec::new();
    let mut by_key = HashMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.to_ascii_uppercase().starts_with("COMMAND") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 9 {
            continue;
        }
        let proc_name = parts[0];
        let pid = parts[1].parse::<u32>().ok();
        let type_field = parts[4].to_ascii_uppercase();
        let node_field = parts[7].to_ascii_uppercase();
        let name_field = parts[8..].join(" ");
        if name_field.contains("->") {
            continue;
        }
        let is_udp = node_field == "UDP" || re_udp_word.is_match(&name_field);
        let is_tcp =
            node_field == "TCP" || re_tcp_word.is_match(&name_field) || re_listen.is_match(&name_field);
        if !is_udp && !is_tcp {
            continue;
        }
        if is_tcp && !re_listen.is_match(&name_field) {
            continue;
        }
        let cleaned = re_prefix.replace(&name_field, "");
        let cleaned = re_suffix.replace(&cleaned, "");
        let Some((address, port)) = parse_listen_address(cleaned.trim()) else {
            continue;
        };
        let is_v6 = type_field.contains("IPV6") || address.contains(':');
        let protocol = match (is_udp, is_v6) {
            (true, true) => "udp6",
            (true, false) => "udp",
            (false, true) => "tcp6",
            (false, false) => "tcp",
        };
        push_port(
            &mut entries,
            &mut by_key,
            protocol,
            &address,
            port,
            pid,
            proc_name,
        );
    }
    entries
}

pub fn parse_windows_ports_json(stdout: &str) -> Vec<RichListeningPortInfo> {
    let mut entries = Vec::new();
    let mut by_key = HashMap::new();
    let text = stdout.trim();
    if text.is_empty() {
        return entries;
    }
    let Ok(raw) = serde_json::from_str::<Value>(text) else {
        return entries;
    };
    let list: Vec<&Value> = match &raw {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![&raw],
        _ => Vec::new(),
    };
    for row in list {
        let Some(port) = row
            .get("LocalPort")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
        else {
            continue;
        };
        let pid = row
            .get("OwningProcess")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .filter(|&p| p > 0);
        let addr_raw = row
            .get("LocalAddress")
            .and_then(Value::as_str)
            .unwrap_or("*");
        let is_v6 = addr_raw.contains(':');
        let address = if matches!(addr_raw, "0.0.0.0" | "::" | "*") {
            "*"
        } else {
            addr_raw
        };
        let proto_raw = row
            .get("Protocol")
            .and_then(Value::as_str)
            .unwrap_or("tcp")
            .to_ascii_lowercase();
        let is_udp = proto_raw.starts_with("udp");
        let protocol = match (is_udp, is_v6) {
            (true, true) => "udp6",
            (true, false) => "udp",
            (false, true) => "tcp6",
            (false, false) => "tcp",
        };
        push_port(&mut entries, &mut by_key, protocol, address, port, pid, "");
    }
    entries
}

pub(super) fn extract_ports_section<'a>(stdout: &'a str, begin_marker: &str) -> &'a str {
    slice_marked_section(
        stdout,
        begin_marker,
        &[
            "\n__NC_SS__",
            "\n__NC_NETSTAT__",
            "\n__NC_LSOF__",
            "\n__NC_WIN__",
            "\n__NC_PORTS_END__",
        ],
    )
}

pub(super) fn sort_ports(entries: &mut [RichListeningPortInfo]) {
    entries.sort_by(|a, b| {
        a.port
            .cmp(&b.port)
            .then_with(|| a.protocol.cmp(&b.protocol))
    });
}

pub fn parse_listening_ports_rich(stdout: &str) -> Vec<RichListeningPortInfo> {
    let mut entries = Vec::new();
    let mut by_key = HashMap::new();

    let merge = |rows: Vec<RichListeningPortInfo>,
                 entries: &mut Vec<RichListeningPortInfo>,
                 by_key: &mut HashMap<String, usize>| {
        for row in rows {
            push_port(
                entries,
                by_key,
                &row.protocol,
                &row.address,
                row.port,
                row.pid,
                &row.process_name,
            );
        }
    };

    if stdout.contains("__NC_SS__") {
        merge(
            parse_ss_output(extract_ports_section(stdout, "__NC_SS__")),
            &mut entries,
            &mut by_key,
        );
    }
    if stdout.contains("__NC_NETSTAT__") {
        merge(
            parse_netstat_output(extract_ports_section(stdout, "__NC_NETSTAT__")),
            &mut entries,
            &mut by_key,
        );
    }
    if stdout.contains("__NC_LSOF__") {
        merge(
            parse_lsof_output(extract_ports_section(stdout, "__NC_LSOF__")),
            &mut entries,
            &mut by_key,
        );
    }
    if stdout.contains("__NC_WIN__") {
        merge(
            parse_windows_ports_json(extract_ports_section(stdout, "__NC_WIN__")),
            &mut entries,
            &mut by_key,
        );
    }

    if !entries.is_empty() {
        sort_ports(&mut entries);
        return entries;
    }

    // Bare output fallback without markers
    merge(parse_ss_output(stdout), &mut entries, &mut by_key);
    if !entries.is_empty() {
        sort_ports(&mut entries);
        return entries;
    }
    merge(parse_netstat_output(stdout), &mut entries, &mut by_key);
    if !entries.is_empty() {
        sort_ports(&mut entries);
        return entries;
    }
    merge(parse_lsof_output(stdout), &mut entries, &mut by_key);
    sort_ports(&mut entries);
    entries
}

pub fn parse_listening_ports(raw: &str) -> Vec<ListeningPortInfo> {
    parse_listening_ports_rich(raw)
        .into_iter()
        .map(|p| p.to_legacy())
        .collect()
}

// ===========================================================================
// Pure Parsers: Systemd Services (`serviceOps.cjs`)
// ===========================================================================

pub(super) fn normalize_active_state(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "active" => "active",
        "inactive" => "inactive",
        "failed" => "failed",
        "activating" => "activating",
        "deactivating" => "deactivating",
        "reloading" => "reloading",
        _ => "unknown",
    }
}

pub(super) fn normalize_load_state(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "loaded" => "loaded",
        "not-found" => "not-found",
        "bad-setting" => "bad-setting",
        "error" => "error",
        "masked" => "masked",
        _ => "unknown",
    }
}

pub fn is_service_permission_denied(result: &BridgeExecResult) -> bool {
    let text = format!(
        "{}\n{}\n{}",
        result.stderr,
        result.stdout,
        result.error.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    text.contains("permission denied")
        || text.contains("access denied")
        || text.contains("authentication is required")
        || text.contains("interactive authentication required")
        || text.contains("not authorized")
}

pub fn parse_systemctl_list_units(stdout: &str, scope: ServiceScope) -> Vec<RichSystemdUnitInfo> {
    let re_row = Regex::new(r"^(\S+)\s+(\S+)\s+(\S+)\s+(\S+)(?:\s+(.*))?$").unwrap();
    let re_loaded_footer = Regex::new(r"(?i)^\d+ loaded units listed").unwrap();
    let mut units = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cleaned = trimmed.trim_start_matches('●').trim_start();
        if cleaned.is_empty() {
            continue;
        }
        let low = cleaned.to_ascii_lowercase();
        if low.starts_with("unit ")
            || low == "unit"
            || low.starts_with("legend:")
            || low.starts_with("to show all")
            || re_loaded_footer.is_match(cleaned)
        {
            continue;
        }
        let Some(c) = re_row.captures(cleaned) else {
            continue;
        };
        let name = &c[1];
        if !name.contains('.') {
            continue;
        }
        units.push(RichSystemdUnitInfo {
            name: name.to_string(),
            load_state: normalize_load_state(&c[2]).to_string(),
            active_state: normalize_active_state(&c[3]).to_string(),
            sub_state: c[4].to_string(),
            description: c.get(5).map(|m| m.as_str().trim()).unwrap_or("").to_string(),
            scope,
        });
    }
    units
}

pub fn parse_service_list(stdout: &str) -> Vec<RichSystemdUnitInfo> {
    if !stdout.contains("__NC_SYSTEM__") && !stdout.contains("__NC_USER__") {
        let mut units = parse_systemctl_list_units(stdout, ServiceScope::System);
        units.sort_by(|a, b| {
            let a_fail = a.active_state == "failed";
            let b_fail = b.active_state == "failed";
            b_fail.cmp(&a_fail)
                .then_with(|| netcatty_domain::collation::compare(&a.name, &b.name))
        });
        return units;
    }
    let system_part =
        slice_marked_section(stdout, "__NC_SYSTEM__", &["__NC_USER__", "__NC_SERVICES_END__"]);
    let user_part = slice_marked_section(stdout, "__NC_USER__", &["__NC_SERVICES_END__"]);
    let system_units = parse_systemctl_list_units(system_part, ServiceScope::System);
    let user_units = parse_systemctl_list_units(user_part, ServiceScope::User);

    let mut seen: HashSet<String> = system_units.iter().map(|u| u.name.clone()).collect();
    let mut merged = system_units;
    for u in user_units {
        if seen.insert(u.name.clone()) {
            merged.push(u);
        }
    }
    merged.sort_by(|a, b| {
        let a_fail = a.active_state == "failed";
        let b_fail = b.active_state == "failed";
        b_fail.cmp(&a_fail)
            .then_with(|| netcatty_domain::collation::compare(&a.name, &b.name))
    });
    merged
}

pub fn parse_systemd_units(raw: &str) -> Vec<SystemdUnitInfo> {
    parse_service_list(raw)
        .into_iter()
        .map(|u| u.to_legacy())
        .collect()
}

// ===========================================================================
// Pure Parsers: Tmux (`tmuxEnv.cjs`, `tmuxOps.cjs`, `tmuxShell.ts`)
// ===========================================================================

