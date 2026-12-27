use super::*;

pub fn parse_extended_capabilities(
    stdout: &str,
    is_local: bool,
    local_platform: &str,
) -> ExtendedSystemCapabilities {
    let mut target_os = "unknown".to_string();
    let mut distro: Option<String> = None;

    for line in stdout.lines() {
        let t = line.trim();
        if t.starts_with("ID=") {
            distro = Some(parse_distro_output(t));
        }
    }

    if is_local {
        target_os = match local_platform {
            "linux" => "linux".into(),
            "darwin" => "darwin".into(),
            "win32" => "win32".into(),
            _ => "unknown".into(),
        };
    } else {
        for line in stdout.lines() {
            let t = line.trim();
            let uname = t
                .strip_prefix("__NC_OS__=")
                .or_else(|| t.strip_prefix("OS="));
            if let Some(u) = uname {
                let low = u.trim().to_ascii_lowercase();
                if low.contains("linux") {
                    target_os = "linux".into();
                } else if low.contains("darwin") {
                    target_os = "darwin".into();
                } else if low.contains("windows") || low.contains("mingw") {
                    target_os = "win32".into();
                }
                break;
            }
        }
    }

    let rt = parse_runtime_probe(stdout);
    ExtendedSystemCapabilities {
        target_os,
        distro,
        has_tmux: has_line_anchored_flag(stdout, "__NC_TMUX__")
            || has_line_anchored_flag(stdout, "CAP_TMUX"),
        has_docker: rt.docker || has_line_anchored_flag(stdout, "CAP_DOCKER"),
        has_podman: rt.podman,
        has_nerdctl: rt.nerdctl,
        has_kubectl: rt.kubernetes || has_line_anchored_flag(stdout, "CAP_KUBECTL"),
        has_nvidia_smi: has_line_anchored_flag(stdout, "__NC_NVIDIA_SMI__")
            || has_line_anchored_flag(stdout, "CAP_GPU"),
        has_npu_smi: has_line_anchored_flag(stdout, "__NC_NPU_SMI__"),
        has_ss: has_line_anchored_flag(stdout, "__NC_SS__")
            || has_line_anchored_flag(stdout, "CAP_SS"),
        has_netstat: has_line_anchored_flag(stdout, "__NC_NETSTAT__"),
        has_lsof: has_line_anchored_flag(stdout, "__NC_LSOF__"),
        has_systemctl: has_line_anchored_flag(stdout, "__NC_SYSTEMCTL__")
            || has_line_anchored_flag(stdout, "CAP_SYSTEMD"),
        probed_at: now_epoch_ms(),
    }
}

pub fn parse_capabilities(raw: &str) -> SystemCapabilities {
    parse_extended_capabilities(raw, false, "").to_legacy()
}

pub(super) fn parse_unit_kb(raw: &str) -> u64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0;
    }
    let last = s.chars().last().unwrap_or(' ').to_ascii_lowercase();
    let (num_str, mult): (&str, f64) = match last {
        'm' => (&s[..s.len() - 1], 1024.0),
        'g' => (&s[..s.len() - 1], 1024.0_f64.powi(2)),
        't' => (&s[..s.len() - 1], 1024.0_f64.powi(3)),
        'p' => (&s[..s.len() - 1], 1024.0_f64.powi(4)),
        'e' => (&s[..s.len() - 1], 1024.0_f64.powi(5)),
        'z' => (&s[..s.len() - 1], 1024.0_f64.powi(6)),
        'y' => (&s[..s.len() - 1], 1024.0_f64.powi(7)),
        _ => (s, 1.0),
    };
    let val = num_str.parse::<f64>().unwrap_or(0.0);
    (val * mult).round().max(0.0) as u64
}

/// Full official `parseProcessLines` supporting POSIX `ps -eo`, BusyBox `top -b -n 1`
/// (with/without CPU col, with/without `%`, unit-suffixed VSZ), and BusyBox `ps`/`ps ww`.
pub fn parse_process_lines(stdout: &str) -> Vec<ExtendedProcessInfo> {
    let re_posix = Regex::new(
        r"^(\d+)\s+(\d+)\s+(\S+)\s+(\S+)\s+([\d.]+)\s+([\d.]+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(.+)$",
    )
    .unwrap();
    let re_bb_top = Regex::new(
        r"(?i)^(\d+)\s+(\d+)\s+(\S+)\s+(\S+)\s+(\d+(?:\.\d+)?[mgtpezy]?)\s+([\d.]+)%?\s+(?:\d+\s+)?([\d.]+)%?\s+(.+)$",
    )
    .unwrap();
    let re_bb_ps = Regex::new(r"(?i)^(\d+)\s+(\S+)\s+(\d+(?:\.\d+)?[mgtpezy]?)\s+(\S+)\s+(.+)$")
        .unwrap();

    let mut processes = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(c) = re_posix.captures(trimmed) {
            processes.push(ExtendedProcessInfo {
                pid: c[1].parse().unwrap_or(0),
                ppid: c[2].parse().unwrap_or(0),
                user: c[3].to_string(),
                stat: c[4].to_string(),
                cpu_percent: c[5].parse().unwrap_or(0.0),
                mem_percent: c[6].parse().unwrap_or(0.0),
                rss_kb: c[7].parse().unwrap_or(0),
                vsz_kb: c[8].parse().unwrap_or(0),
                elapsed: c[9].to_string(),
                command: c[10].to_string(),
            });
            continue;
        }
        if let Some(c) = re_bb_top.captures(trimmed) {
            processes.push(ExtendedProcessInfo {
                pid: c[1].parse().unwrap_or(0),
                ppid: c[2].parse().unwrap_or(0),
                user: c[3].to_string(),
                stat: c[4].to_string(),
                cpu_percent: c[7].parse().unwrap_or(0.0),
                mem_percent: c[6].parse().unwrap_or(0.0),
                rss_kb: 0,
                vsz_kb: parse_unit_kb(&c[5]),
                elapsed: String::new(),
                command: c[8].to_string(),
            });
            continue;
        }
        if let Some(c) = re_bb_ps.captures(trimmed) {
            processes.push(ExtendedProcessInfo {
                pid: c[1].parse().unwrap_or(0),
                ppid: 0,
                user: c[2].to_string(),
                stat: c[4].to_string(),
                cpu_percent: 0.0,
                mem_percent: 0.0,
                rss_kb: 0,
                vsz_kb: parse_unit_kb(&c[3]),
                elapsed: String::new(),
                command: c[5].to_string(),
            });
        }
    }
    processes
}

pub fn parse_windows_processes_json(stdout: &str) -> Result<Vec<ExtendedProcessInfo>, String> {
    let raw = if stdout.trim().is_empty() {
        "[]"
    } else {
        stdout
    };
    let parsed: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let list: Vec<&Value> = match &parsed {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![&parsed],
        _ => Vec::new(),
    };
    Ok(list
        .into_iter()
        .filter_map(|p| {
            let pid = p.get("ProcessId")?.as_u64()? as u32;
            Some(ExtendedProcessInfo {
                pid,
                ppid: p.get("ParentProcessId").and_then(Value::as_u64).unwrap_or(0) as u32,
                user: String::new(),
                stat: "R".to_string(),
                cpu_percent: 0.0,
                mem_percent: 0.0,
                rss_kb: p
                    .get("WorkingSetSize")
                    .and_then(Value::as_u64)
                    .map(|b| (b as f64 / 1024.0).round() as u64)
                    .unwrap_or(0),
                vsz_kb: 0,
                elapsed: String::new(),
                command: p
                    .get("Name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect())
}

pub fn parse_processes(raw: &str) -> Vec<ProcessInfo> {
    parse_process_lines(raw)
        .into_iter()
        .map(|p| p.to_legacy())
        .collect()
}

pub const ALLOWED_SIGNALS: &[&str] = &[
    "TERM", "KILL", "STOP", "CONT", "HUP", "INT", "USR1", "USR2", "1", "2", "9", "15", "18", "19",
];

/// Exact parity with `systemManagerBridge.cjs:buildProcessSignalCommand`.
pub fn build_process_signal_command(
    pid: u32,
    signal: Option<&str>,
    nice: Option<i32>,
) -> Result<String, String> {
    if pid == 0 {
        return Err("Invalid pid".into());
    }
    if let Some(n) = nice {
        if !(-20..=19).contains(&n) {
            return Err("Invalid nice value".into());
        }
        return Ok(format!("renice {n} -p {pid}"));
    }
    let sig = signal.unwrap_or("TERM").to_ascii_uppercase();
    if !ALLOWED_SIGNALS.contains(&sig.as_str()) {
        return Err("Invalid signal".into());
    }
    if sig == "KILL" || sig == "9" {
        return Ok(format!("kill -9 {pid}"));
    }
    if sig == "TERM" || sig == "15" {
        return Ok(format!("kill -15 {pid}"));
    }
    if sig.chars().all(|c| c.is_ascii_digit()) {
        return Ok(format!("kill -{sig} {pid}"));
    }
    Ok(format!("kill -s {sig} {pid}"))
}

// ===========================================================================
// Pure Parsers: Docker / Podman / Nerdctl (`dockerOps.cjs`)
// ===========================================================================

pub fn parse_json_records(stdout: &str) -> Vec<Value> {
    let raw = stdout.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    if raw.starts_with('[') || raw.starts_with('{') {
        if let Ok(parsed) = serde_json::from_str::<Value>(raw) {
            if let Some(arr) = parsed.as_array() {
                return arr.iter().filter(|v| v.is_object()).cloned().collect();
            }
            if parsed.is_object() {
                return vec![parsed];
            }
        }
    }
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim().trim_end_matches(',');
        if trimmed.is_empty() || trimmed == "[" || trimmed == "]" {
            continue;
        }
        if let Ok(row) = serde_json::from_str::<Value>(trimmed) {
            if let Some(arr) = row.as_array() {
                rows.extend(arr.iter().filter(|v| v.is_object()).cloned());
            } else if row.is_object() {
                rows.push(row);
            }
        }
    }
    rows
}

pub(super) fn port_in_range(val: Option<&Value>) -> Option<u32> {
    let n = val.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    })?;
    if (1..=65535).contains(&n) {
        Some(n as u32)
    } else {
        None
    }
}

pub(super) fn format_host_bind(ip: &str, host_label: &str) -> String {
    let bind = if ip.is_empty() { "0.0.0.0" } else { ip };
    let host = if bind.contains(':') && !bind.starts_with('[') {
        format!("[{bind}]")
    } else {
        bind.to_string()
    };
    format!("{host}:{host_label}")
}

pub(super) fn format_port_mapping(mapping: &Value) -> Vec<(String, Vec<String>)> {
    let Some(obj) = mapping.as_object() else {
        return Vec::new();
    };
    let Some(container_port) = port_in_range(
        obj.get("container_port")
            .or_else(|| obj.get("containerPort"))
            .or_else(|| obj.get("ContainerPort"))
            .or_else(|| obj.get("PrivatePort")),
    ) else {
        return Vec::new();
    };
    let host_port = port_in_range(
        obj.get("host_port")
            .or_else(|| obj.get("hostPort"))
            .or_else(|| obj.get("HostPort"))
            .or_else(|| obj.get("PublicPort")),
    );
    let range = obj
        .get("range")
        .or_else(|| obj.get("Range"))
        .and_then(Value::as_u64)
        .filter(|&r| r > 1)
        .unwrap_or(1) as u32;
    if container_port + range - 1 > 65535 {
        return Vec::new();
    }
    if let Some(hp) = host_port {
        if hp + range - 1 > 65535 {
            return Vec::new();
        }
    }
    let host_ip = obj
        .get("host_ip")
        .or_else(|| obj.get("hostIP"))
        .or_else(|| obj.get("HostIP"))
        .or_else(|| obj.get("HostIp"))
        .or_else(|| obj.get("IP"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let proto_raw = obj
        .get("protocol")
        .or_else(|| obj.get("Protocol"))
        .or_else(|| obj.get("Type"))
        .and_then(Value::as_str)
        .unwrap_or("tcp");
    let mut protocols: Vec<&str> = proto_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if protocols.is_empty() {
        protocols.push("tcp");
    }
    let container_label = if range > 1 {
        format!("{container_port}-{}", container_port + range - 1)
    } else {
        container_port.to_string()
    };
    let host_label = match host_port {
        None => String::new(),
        Some(hp) if range > 1 => format!("{hp}-{}", hp + range - 1),
        Some(hp) => hp.to_string(),
    };
    protocols
        .into_iter()
        .map(|proto| {
            let keys: Vec<String> = (0..range)
                .map(|off| format!("{}/{proto}", container_port + off))
                .collect();
            let label = if host_label.is_empty() {
                format!("{container_label}/{proto}")
            } else {
                format!(
                    "{}->{container_label}/{proto}",
                    format_host_bind(host_ip, &host_label)
                )
            };
            (label, keys)
        })
        .collect()
}

pub(super) fn format_exposed_ports(exposed: Option<&Value>, published: &HashSet<String>) -> Vec<String> {
    let Some(obj) = exposed.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut entries: Vec<(u32, String)> = Vec::new();
    for (key, value) in obj {
        if let Some((port_s, proto_s)) = key.split_once('/') {
            if let Ok(port) = port_s.parse::<u32>() {
                if (1..=65535).contains(&port) {
                    let proto = if proto_s.trim().is_empty() {
                        "tcp"
                    } else {
                        proto_s.trim()
                    };
                    entries.push((port, proto.to_string()));
                }
            }
            continue;
        }
        let Ok(port) = key.parse::<u32>() else {
            continue;
        };
        if !(1..=65535).contains(&port) {
            continue;
        }
        let protocols: Vec<String> = value
            .as_array()
            .filter(|a| !a.is_empty())
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_else(|| vec!["tcp".to_string()]);
        for proto in protocols {
            entries.push((port, proto));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut labels = Vec::new();
    for (port, proto) in entries {
        let label = format!("{port}/{proto}");
        if !published.contains(&label) && !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels
}

pub fn format_container_ports(row: &Value) -> String {
    let ports = row.get("Ports").or_else(|| row.get("ports"));
    if let Some(s) = ports.and_then(Value::as_str) {
        return s.to_string();
    }
    let mut labels: Vec<String> = Vec::new();
    let mut published: HashSet<String> = HashSet::new();
    if let Some(arr) = ports.and_then(Value::as_array) {
        for mapping in arr {
            for (label, keys) in format_port_mapping(mapping) {
                if labels.contains(&label) {
                    continue;
                }
                labels.push(label);
                for k in keys {
                    published.insert(k);
                }
            }
        }
    }
    let exposed = row.get("ExposedPorts").or_else(|| row.get("exposedPorts"));
    labels.extend(format_exposed_ports(exposed, &published));
    labels.join(", ")
}

pub fn parse_docker_containers_rich(stdout: &str) -> Vec<RichDockerContainerInfo> {
    let records = parse_json_records(stdout);
    if !records.is_empty() {
        return records
            .into_iter()
            .filter_map(|row| {
                let id = row
                    .get("ID")
                    .or_else(|| row.get("Id"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let raw_name = match row.get("Names").or_else(|| row.get("Name")) {
                    Some(Value::Array(arr)) => arr.first().and_then(Value::as_str).unwrap_or(""),
                    Some(Value::String(s)) => s.as_str(),
                    _ => "",
                };
                let name = raw_name.trim_start_matches('/').to_string();
                if id.is_empty() && name.is_empty() {
                    return None;
                }
                let state = row
                    .get("State")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let status = row
                    .get("Status")
                    .and_then(Value::as_str)
                    .unwrap_or(&state)
                    .to_string();
                let image = row
                    .get("Image")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let created_at = row
                    .get("CreatedAt")
                    .or_else(|| row.get("Created"))
                    .map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                Some(RichDockerContainerInfo {
                    id,
                    name,
                    image,
                    status,
                    state,
                    ports: format_container_ports(&row),
                    created_at,
                })
            })
            .collect();
    }

    // Legacy tab-separated fallback
    stdout
        .lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 7 {
                return None;
            }
            Some(RichDockerContainerInfo {
                id: cols[0].to_string(),
                name: cols[1].trim_start_matches('/').to_string(),
                image: cols[2].to_string(),
                state: cols[3].to_string(),
                status: cols[4].to_string(),
                ports: cols[5].to_string(),
                created_at: cols[6].to_string(),
            })
        })
        .collect()
}

pub fn parse_docker_containers(raw: &str) -> Vec<DockerContainerInfo> {
    parse_docker_containers_rich(raw)
        .into_iter()
        .map(|c| c.to_legacy())
        .collect()
}

pub fn format_image_size_bytes(size: f64) -> String {
    if !size.is_finite() {
        return String::new();
    }
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut value = size;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 10.0 {
        format!("{}{}", value.round() as i64, UNITS[unit])
    } else {
        let rounded = (value * 10.0).round() / 10.0;
        if (rounded.fract()).abs() < f64::EPSILON {
            format!("{}{}", rounded as i64, UNITS[unit])
        } else {
            format!("{rounded:.1}{}", UNITS[unit])
        }
    }
}

pub(super) fn format_image_size_val(val: Option<&Value>) -> String {
    match val {
        Some(Value::Number(n)) => n
            .as_f64()
            .map(format_image_size_bytes)
            .unwrap_or_default(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

pub(super) fn format_image_created(row: &Value) -> String {
    if let Some(s) = row.get("CreatedAt").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return s.to_string();
    }
    if let Some(s) = row.get("CreatedSince").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return s.to_string();
    }
    if let Some(num) = row.get("Created").and_then(Value::as_i64) {
        let ms = if num > 1_000_000_000_000 {
            num
        } else {
            num * 1000
        };
        if let Some(dt) = DateTime::from_timestamp_millis(ms) {
            return dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        }
    }
    if let Some(s) = row.get("Created").and_then(Value::as_str) {
        return s.to_string();
    }
    String::new()
}

pub(super) fn split_image_name(name: &str) -> (String, String) {
    let slash = name.rfind('/');
    let colon = name.rfind(':');
    match (colon, slash) {
        (Some(c), Some(s)) if c > s => (name[..c].to_string(), name[c + 1..].to_string()),
        (Some(c), None) => (name[..c].to_string(), name[c + 1..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

pub(super) fn image_aliases(row: &Value) -> Vec<(String, String)> {
    let repo = row.get("Repository").and_then(Value::as_str).unwrap_or("");
    let tag = row.get("Tag").and_then(Value::as_str).unwrap_or("");
    if !repo.is_empty() || !tag.is_empty() {
        return vec![(repo.to_string(), tag.to_string())];
    }
    let names = row
        .get("Names")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .or_else(|| row.get("RepoTags").and_then(Value::as_array));
    if let Some(arr) = names {
        let aliases: Vec<(String, String)> = arr
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(split_image_name)
            .collect();
        if !aliases.is_empty() {
            return aliases;
        }
    }
    vec![(String::new(), String::new())]
}

pub fn parse_docker_images_rich(stdout: &str) -> Vec<RichDockerImageInfo> {
    let records = parse_json_records(stdout);
    if !records.is_empty() {
        let mut images = Vec::new();
        for row in records {
            let id = row
                .get("ID")
                .or_else(|| row.get("Id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let size = format_image_size_val(row.get("Size"));
            let created_at = format_image_created(&row);
            let digest = row
                .get("Digest")
                .and_then(Value::as_str)
                .or_else(|| {
                    row.get("RepoDigests")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                })
                .unwrap_or("")
                .to_string();
            for (repository, tag) in image_aliases(&row) {
                let name = if !repository.is_empty() && !tag.is_empty() {
                    format!("{repository}:{tag}")
                } else if !repository.is_empty() {
                    repository.clone()
                } else if !tag.is_empty() {
                    tag.clone()
                } else {
                    id.clone()
                };
                if id.is_empty() && name.is_empty() {
                    continue;
                }
                images.push(RichDockerImageInfo {
                    id: id.clone(),
                    repository,
                    tag,
                    size: size.clone(),
                    created_at: created_at.clone(),
                    digest: digest.clone(),
                    name,
                });
            }
        }
        return images;
    }

    // Legacy tab-separated fallback
    stdout
        .lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 5 {
                return None;
            }
            let name = if !cols[1].is_empty() && !cols[2].is_empty() {
                format!("{}:{}", cols[1], cols[2])
            } else {
                cols[1].to_string()
            };
            Some(RichDockerImageInfo {
                id: cols[0].to_string(),
                repository: cols[1].to_string(),
                tag: cols[2].to_string(),
                size: cols[3].to_string(),
                created_at: cols[4].to_string(),
                digest: String::new(),
                name,
            })
        })
        .collect()
}

pub fn parse_docker_images(raw: &str) -> Vec<DockerImageInfo> {
    parse_docker_images_rich(raw)
        .into_iter()
        .map(|i| i.to_legacy())
        .collect()
}

pub(super) fn parse_percent_val(val: Option<&Value>) -> f64 {
    match val {
        Some(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite()).unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().trim_end_matches('%').trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub(super) fn sum_network_bytes(network: Option<&Value>) -> Option<(f64, f64)> {
    let obj = network?.as_object()?;
    let mut rx = 0.0;
    let mut tx = 0.0;
    let mut saw = false;
    for stats in obj.values() {
        let Some(s) = stats.as_object() else {
            continue;
        };
        if let Some(v) = s
            .get("RxBytes")
            .or_else(|| s.get("rx_bytes"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            rx += v;
            saw = true;
        }
        if let Some(v) = s
            .get("TxBytes")
            .or_else(|| s.get("tx_bytes"))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            tx += v;
            saw = true;
        }
    }
    saw.then_some((rx, tx))
}

pub fn parse_docker_stats_rich(stdout: &str) -> Vec<RichDockerStatInfo> {
    let records = parse_json_records(stdout);
    if !records.is_empty() {
        return records
            .into_iter()
            .filter_map(|row| {
                let id = row
                    .get("ID")
                    .or_else(|| row.get("Id"))
                    .or_else(|| row.get("id"))
                    .or_else(|| row.get("ContainerID"))
                    .or_else(|| row.get("Container"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = row
                    .get("Name")
                    .or_else(|| row.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() && name.is_empty() {
                    return None;
                }
                let mem_usage = match (
                    row.get("MemUsage").and_then(Value::as_f64),
                    row.get("MemLimit").and_then(Value::as_f64),
                ) {
                    (Some(u), Some(l)) => {
                        format!(
                            "{} / {}",
                            format_image_size_bytes(u),
                            format_image_size_bytes(l)
                        )
                    }
                    _ => row
                        .get("MemUsage")
                        .or_else(|| row.get("mem_usage"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                };
                let net_io = row
                    .get("NetIO")
                    .or_else(|| row.get("net_io"))
                    .or_else(|| row.get("netio"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| {
                        sum_network_bytes(row.get("Network").or_else(|| row.get("network"))).map(
                            |(rx, tx)| {
                                format!(
                                    "{} / {}",
                                    format_image_size_bytes(rx),
                                    format_image_size_bytes(tx)
                                )
                            },
                        )
                    })
                    .or_else(|| {
                        match (
                            row.get("NetInput").and_then(Value::as_f64),
                            row.get("NetOutput").and_then(Value::as_f64),
                        ) {
                            (Some(i), Some(o)) => Some(format!(
                                "{} / {}",
                                format_image_size_bytes(i),
                                format_image_size_bytes(o)
                            )),
                            _ => None,
                        }
                    })
                    .unwrap_or_default();
                let block_io = row
                    .get("BlockIO")
                    .or_else(|| row.get("block_io"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| {
                        match (
                            row.get("BlockInput").and_then(Value::as_f64),
                            row.get("BlockOutput").and_then(Value::as_f64),
                        ) {
                            (Some(i), Some(o)) => Some(format!(
                                "{} / {}",
                                format_image_size_bytes(i),
                                format_image_size_bytes(o)
                            )),
                            _ => None,
                        }
                    })
                    .unwrap_or_default();
                let pids = row
                    .get("PIDs")
                    .or_else(|| row.get("Pids"))
                    .or_else(|| row.get("pids"))
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                    })
                    .unwrap_or(0);
                Some(RichDockerStatInfo {
                    id,
                    name,
                    cpu_percent: parse_percent_val(
                        row.get("CPUPerc")
                            .or_else(|| row.get("cpu_percent"))
                            .or_else(|| row.get("CPU")),
                    ),
                    mem_usage,
                    mem_percent: parse_percent_val(
                        row.get("MemPerc").or_else(|| row.get("mem_percent")),
                    ),
                    net_io,
                    block_io,
                    pids,
                })
            })
            .collect();
    }

    // Legacy tab-separated fallback
    stdout
        .lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 7 {
                return None;
            }
            Some(RichDockerStatInfo {
                id: cols[0].to_string(),
                name: cols[1].to_string(),
                cpu_percent: cols[2].trim_end_matches('%').parse().unwrap_or(0.0),
                mem_usage: cols[3].to_string(),
                mem_percent: cols[4].trim_end_matches('%').parse().unwrap_or(0.0),
                net_io: cols[5].to_string(),
                block_io: cols[6].to_string(),
                pids: 0,
            })
        })
        .collect()
}

pub fn parse_docker_stats(raw: &str) -> Vec<DockerContainerStats> {
    parse_docker_stats_rich(raw)
        .into_iter()
        .map(|s| s.to_legacy())
        .collect()
}

pub fn summarize_container_inspect(info: &Value) -> Option<Value> {
    if !info.is_object() {
        return None;
    }
    Some(serde_json::json!({
        "id": info.get("Id"),
        "name": info.get("Name"),
        "image": info.pointer("/Config/Image"),
        "state": info.get("State"),
        "network": info.get("NetworkSettings"),
        "mounts": info.get("Mounts"),
        "env": info.pointer("/Config/Env"),
        "labels": info.pointer("/Config/Labels"),
        "created": info.get("Created"),
        "path": info.get("Path"),
        "args": info.get("Args"),
        "restartPolicy": info.pointer("/HostConfig/RestartPolicy"),
    }))
}

pub fn summarize_image_inspect(info: &Value) -> Option<Value> {
    if !info.is_object() {
        return None;
    }
    let history = info
        .get("History")
        .and_then(Value::as_array)
        .map(|a| Value::Array(a.iter().take(5).cloned().collect()));
    Some(serde_json::json!({
        "id": info.get("Id"),
        "repoTags": info.get("RepoTags"),
        "repoDigests": info.get("RepoDigests"),
        "created": info.get("Created"),
        "size": info.get("Size"),
        "architecture": info.get("Architecture"),
        "os": info.get("Os"),
        "config": {
            "env": info.pointer("/Config/Env"),
            "cmd": info.pointer("/Config/Cmd"),
            "entrypoint": info.pointer("/Config/Entrypoint"),
            "workingDir": info.pointer("/Config/WorkingDir"),
            "exposedPorts": info.pointer("/Config/ExposedPorts"),
            "labels": info.pointer("/Config/Labels"),
        },
        "rootfs": info.get("RootFS"),
        "history": history,
    }))
}

// ===========================================================================
// Pure Parsers: GPU / Accelerator (`gpuOps.cjs`: NVIDIA + Huawei Ascend NPU)
// ===========================================================================

