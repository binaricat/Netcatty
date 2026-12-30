use super::*;

pub fn parse_optional_distro_output(raw: &str) -> Option<String> {
    let mut matched_id_line = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("ID") {
            continue;
        }
        let id = val
            .trim()
            .trim_matches(|c| matches!(c, '"' | '\''))
            .trim();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
            matched_id_line = true;
            let norm = netcatty_domain::host_tree::normalize_distro_id(Some(id));
            if !norm.is_empty() {
                return Some(norm.to_string());
            }
        }
    }
    if matched_id_line {
        return Some("linux".to_string());
    }
    let trimmed = raw.trim();
    if let Some(first_word) = trimmed.split_whitespace().next() {
        let lower = first_word.to_ascii_lowercase();
        if matches!(lower.as_str(), "linux" | "darwin" | "freebsd") {
            let norm = netcatty_domain::host_tree::normalize_distro_id(Some(&lower));
            if !norm.is_empty() {
                return Some(norm.to_string());
            }
        }
    }
    None
}

pub fn parse_distro_output(raw: &str) -> String {
    parse_optional_distro_output(raw).unwrap_or_else(|| "unknown".into())
}

#[derive(Debug, Clone, Default)]
pub struct NetCpuSample {
    pub cpu_total: u64,
    pub cpu_idle: u64,
    pub cores: std::collections::BTreeMap<u32, (u64, u64)>,
    pub interfaces: std::collections::HashMap<String, (u64, u64)>,
    pub net_rx: u64,
    pub net_tx: u64,
    pub timestamp: Option<std::time::Instant>,
}

// Read numeric fields from the right: NVIDIA names may contain commas.
fn gpu_sample(line: &str) -> Option<crate::types::ServerGpuSample> {
    let clean = |s: &str| s.trim_matches([' ', '\t', '"']).to_owned();
    let mut fields = line.strip_prefix("GPU ")?.rsplitn(4, ',');
    let memory_total_mb = clean(fields.next()?).parse().ok();
    let memory_used_mb = clean(fields.next()?).parse().ok();
    let utilization = clean(fields.next()?).parse::<u32>().ok();
    let (index, name) = fields.next()?.split_once(',')?;
    Some(crate::types::ServerGpuSample {
        index: clean(index).parse().ok()?,
        name: clean(name).replace('|', "/").replace('\t', " ").replace(" ;; ", " "),
        utilization,
        memory_used_mb,
        memory_total_mb,
    })
}

pub fn parse_server_stats(raw: &str, prev: Option<&mut NetCpuSample>) -> ServerStats {
    let mut stats = ServerStats::default();
    let mut cpu_total = 0u64;
    let mut cpu_idle = 0u64;
    let mut mem_total_kb = 0u64;
    let mut mem_avail_kb: Option<u64> = None;
    let mut cores = std::collections::BTreeMap::new();
    let mut mem_free_kb = None;
    let mut swap_free_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut mem_buf_kb = 0u64;
    let mut mem_cached_kb = 0u64;
    let mut interfaces = Vec::new();
    let mut net_rx = 0u64;
    let mut net_tx = 0u64;

    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "FD" if parts.len() == 4 => {
                if let (Ok(allocated), Ok(free), Ok(limit)) = (
                    parts[1].parse::<u64>(),
                    parts[2].parse::<u64>(),
                    parts[3].parse::<u64>(),
                ) {
                    if let Some(used) = allocated.checked_sub(free).filter(|_| limit > 0) {
                        stats.fd_used = Some(used);
                        stats.fd_max = Some(limit);
                    }
                }
            }
            "CPU" if parts.len() >= 5 => {
                let nums: Vec<u64> = parts[1..]
                    .iter()
                    .filter_map(|s| s.parse::<u64>().ok())
                    .collect();
                cpu_idle = nums.get(3).copied().unwrap_or(0);
                cpu_total = nums.into_iter().fold(0u64, u64::saturating_add);
            }
            "CORE" if parts.len() == 4 => {
                if let (Some(index), Ok(total), Ok(idle)) = (
                    parts[1].strip_prefix("cpu").and_then(|s| s.parse::<u32>().ok()),
                    parts[2].parse::<u64>(), parts[3].parse::<u64>(),
                ) {
                    cores.insert(index, (total, idle));
                }
            }
            "CPU_PCT" if parts.len() == 3 => {
                if let Ok(percent) = parts[1].parse::<u8>() {
                    stats.cpu_percent = percent.min(100) as f32;
                    stats.cpu_instant = true;
                }
                stats.cpu_cores = parts[2].parse().ok();
            }
            "MEM_MB" if parts.len() == 7 => {
                let kb = |i: usize| parts[i].parse::<u64>().unwrap_or_default().saturating_mul(1024);
                mem_total_kb = kb(1);
                mem_free_kb = Some(kb(2));
                mem_buf_kb = kb(3);
                mem_cached_kb = kb(4);
                swap_total_kb = kb(5);
                swap_free_kb = kb(6);
            }
            "PROCS" => {
                stats.top_processes = line.trim().trim_start_matches("PROCS").trim().split(',')
                    .filter_map(|entry| {
                        let mut fields = entry.splitn(3, ';');
                        let _pid = fields.next()?.parse::<u32>().ok()?;
                        let percent = fields.next()?.parse::<f32>().ok()?;
                        let command = fields.next()?.trim();
                        (percent.is_finite() && percent >= 0. && !command.is_empty())
                            .then(|| (percent, command.to_owned()))
                    }).take(10).collect();
            }
            "DISKS" => {
                stats.disks = netcatty_domain::system_disk::parse_mounts(line.trim().trim_start_matches("DISKS").trim());
            }
            "MEM" if parts.len() >= 3 => {
                let val = parts[2].parse::<u64>().unwrap_or(0);
                match parts[1] {
                    "MemTotal:" => mem_total_kb = val,
                    "MemAvailable:" => mem_avail_kb = Some(val),
                    "MemFree:" => mem_free_kb = Some(val),
                    "Buffers:" => mem_buf_kb = val,
                    "Cached:" | "SReclaimable:" => mem_cached_kb = mem_cached_kb.saturating_add(val),
                    "SwapTotal:" => swap_total_kb = val,
                    "SwapFree:" => swap_free_kb = val,
                    _ => {}
                }
            }
            "DISK" if parts.len() >= 3 => {
                stats.disk_total_bytes = parts[1].parse::<u64>().unwrap_or(0).saturating_mul(1024);
                stats.disk_used_bytes = parts[2].parse::<u64>().unwrap_or(0).saturating_mul(1024);
            }
            "IFACES" => {
                for item in line.trim().trim_start_matches("IFACES").trim().split(',') {
                    let mut fields = item.rsplitn(3, ':');
                    let counter = |s: Option<&str>| s.and_then(|v| v.parse::<f64>().ok())
                        .filter(|v| v.is_finite() && *v >= 0.).map(|v| v as u64);
                    if let (Some(tx), Some(rx), Some(name)) =
                        (counter(fields.next()), counter(fields.next()), fields.next())
                    {
                        if !name.is_empty() {
                            interfaces.push((name.to_owned(), rx, tx));
                        }
                    }
                }
            }
            "NET" if parts.len() >= 3 => {
                net_rx = parts[1].parse::<u64>().unwrap_or(0);
                net_tx = parts[2].parse::<u64>().unwrap_or(0);
            }
            "UP" if parts.len() >= 2 => {
                stats.uptime_secs = parts[1].parse::<f64>().unwrap_or(0.0) as u64;
            }
            "GPU" => stats.gpus.extend(gpu_sample(line)),
            "LOAD" if parts.len() >= 4 => {
                stats.load_avg = [
                    parts[1].parse::<f32>().unwrap_or(0.0),
                    parts[2].parse::<f32>().unwrap_or(0.0),
                    parts[3].parse::<f32>().unwrap_or(0.0),
                ];
            }
            _ => {}
        }
    }

    // The legend partitions RAM. MemAvailable already includes reclaimable
    // memory, so only use it when the collector has no free-page count.
    let bytes = |kb: u64| kb.saturating_mul(1024);
    let free = mem_free_kb.unwrap_or_default();
    stats.mem_total_bytes = bytes(mem_total_kb);
    stats.mem_free_bytes = bytes(free);
    stats.mem_buffers_bytes = bytes(mem_buf_kb);
    stats.mem_cached_bytes = bytes(mem_cached_kb);
    let unused = free.saturating_add(mem_buf_kb).saturating_add(mem_cached_kb);
    let unused = if mem_free_kb.is_some() { unused } else { mem_avail_kb.unwrap_or(unused) };
    stats.mem_used_bytes = bytes(mem_total_kb.saturating_sub(unused));
    stats.swap_total_bytes = bytes(swap_total_kb);
    stats.swap_used_bytes = bytes(swap_total_kb.saturating_sub(swap_free_kb));
    if !cores.is_empty() {
        stats.cpu_cores = Some(cores.len() as u32);
        stats.cpu_per_core = cores.iter().map(|(id, &(total, idle))| {
            let Some(&(old_total, old_idle)) = prev.as_deref().and_then(|p| p.cores.get(id)) else {
                return 0.;
            };
            let delta = total.saturating_sub(old_total);
            if delta == 0 || idle < old_idle { return 0.; }
            (100. - (idle - old_idle) as f64 / delta as f64 * 100.).round().clamp(0., 100.) as f32
        }).collect();
    }

    let now = std::time::Instant::now();
    if !interfaces.is_empty() {
        // Do not count a newly attached interface's entire lifetime as traffic.
        let previous = prev.as_deref();
        let interval = previous.and_then(|p| p.timestamp)
            .map(|t| now.duration_since(t).as_secs_f64()).unwrap_or_default();
        for (name, rx, tx) in &interfaces {
            let (old_rx, old_tx) = previous.and_then(|p| p.interfaces.get(name)).copied()
                .unwrap_or((*rx, *tx));
            let rate = |v: u64, old: u64| if interval > 0. {
                (v.saturating_sub(old) as f64 / interval).round() as u64
            } else { 0 };
            let (down, up) = (rate(*rx, old_rx), rate(*tx, old_tx));
            stats.net_rx_bytes_per_sec = stats.net_rx_bytes_per_sec.saturating_add(down);
            stats.net_tx_bytes_per_sec = stats.net_tx_bytes_per_sec.saturating_add(up);
            stats.net_interfaces.push((name.clone(), down, up));
        }
    }
    if let Some(p) = prev {
        if let Some(prev_ts) = p.timestamp {
            let dt = now.duration_since(prev_ts).as_secs_f64().max(0.001);
            let d_total = cpu_total.saturating_sub(p.cpu_total);
            let d_idle = cpu_idle.saturating_sub(p.cpu_idle);
            if d_total > 0 {
                stats.cpu_percent =
                    ((d_total.saturating_sub(d_idle)) as f32 / d_total as f32 * 100.0).clamp(0.0, 100.0);
            }
            if interfaces.is_empty() {
                stats.net_rx_bytes_per_sec = (net_rx.saturating_sub(p.net_rx) as f64 / dt) as u64;
                stats.net_tx_bytes_per_sec = (net_tx.saturating_sub(p.net_tx) as f64 / dt) as u64;
            }
        }
        p.cpu_total = cpu_total;
        p.cpu_idle = cpu_idle;
        p.cores = cores;
        p.interfaces = interfaces.into_iter().map(|(name, rx, tx)| (name, (rx, tx))).collect();
        p.net_rx = net_rx;
        p.net_tx = net_tx;
        p.timestamp = Some(now);
    } else if cpu_total > 0 {
        stats.cpu_percent =
            ((cpu_total.saturating_sub(cpu_idle)) as f32 / cpu_total as f32 * 100.0).clamp(0.0, 100.0);
    }

    stats
}

// Re-export broadcast helper for convenience
pub fn new_disconnect_broadcast() -> (broadcast::Sender<()>, broadcast::Receiver<()>) {
    broadcast::channel(8)
}

// ---------------------------------------------------------------------------
// Real `ssh_copy_id` & `test_ssh_connection` Utilities
// ---------------------------------------------------------------------------

/// Result of installing a public key into `~/.ssh/authorized_keys` on a remote host.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshCopyIdResult {
    pub added: bool,
    pub already_present: bool,
    pub remote_path: String,
}

/// Safely install an OpenSSH public key line into `~/.ssh/authorized_keys` over `russh`.
/// Creates `~/.ssh` (`0700`), checks for duplicate presence, appends cleanly, and enforces `0600`.
pub async fn ssh_copy_id(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
    public_key_line: &str,
) -> Result<SshCopyIdResult, TransportError> {
    ssh_copy_id_to(config, host_key_store, public_key_line, ".ssh", "authorized_keys").await
}

#[cfg(all(test, unix))]
pub(super) fn public_key_install_command(public_key_line: &str, directory: &str, filename: &str) -> Result<String, TransportError> {
    key_export_command(public_key_line, directory, filename, None)
}

pub(super) fn key_export_command(public_key_line: &str, directory: &str, filename: &str, script: Option<&str>) -> Result<String, TransportError> {
    let key_line = public_key_line.trim();
    if key_line.is_empty() || key_line.contains(['\0', '\n', '\r']) {
        return Err(TransportError::Protocol(
            "public_key_line must be a single non-empty OpenSSH public key line".into(),
        ));
    }

    if [directory, filename].iter().any(|value| value.trim().is_empty() || value.contains(['\0', '\n', '\r'])) {
        return Err(TransportError::Protocol("The directory and filename must each occupy a single line.".into()));
    }
    let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
    if let Some(script) = script {
        if script.trim().is_empty() || script.contains('\0') {
            return Err(TransportError::Protocol("The export script is empty or contains an invalid character.".into()));
        }
        return Ok(format!("sh -c {} netcatty-export {} {} {}", quote(script), quote(directory), quote(filename), quote(key_line)));
    }
    let directory_mode = if directory == ".ssh" { " && chmod 700 \"$DIR\"" } else { "" };
    let directory = quote(directory);
    let filename = quote(filename);
    let key = quote(key_line);
    Ok(format!(
        "umask 077 && DIR=\"$HOME/\"{directory} && mkdir -p \"$DIR\"{directory_mode} && \
         AK=\"$DIR/\"{filename} && touch \"$AK\" && chmod 600 \"$AK\" && \
         if grep -qxF {key} \"$AK\"; then \
           printf 'ALREADY_PRESENT\\n%s\\n' \"$AK\"; \
         else \
           printf '%s\\n' {key} >> \"$AK\" && chmod 600 \"$AK\" && \
           printf 'ADDED\\n%s\\n' \"$AK\"; \
         fi"
    ))
}

#[cfg(all(test, unix))]
#[test]
pub(super) fn public_key_export_respects_literal_directory_filename_and_unchanged_parent_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let directory = "test keys '春季'";
    let filename = "keys $ archived";
    let folder = home.path().join(directory);
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o750)).unwrap();
    let key = "ssh-ed25519 example fixture's public key";
    let command = public_key_install_command(key, directory, filename).unwrap();
    for expected in ["ADDED", "ALREADY_PRESENT"] {
        let result = std::process::Command::new("/bin/sh").args(["-c", &command]).env("HOME", home.path()).output().unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
        assert_eq!(String::from_utf8(result.stdout).unwrap().lines().next(), Some(expected));
    }
    assert_eq!(std::fs::read_to_string(folder.join(filename)).unwrap(), format!("{key}\n"));
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o750);
    assert!(!home.path().join(".ssh").exists());
    assert!(public_key_install_command(key, "ok", "bad\nname").is_err());
}

pub async fn ssh_copy_id_to(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
    public_key_line: &str,
    directory: &str,
    filename: &str,
) -> Result<SshCopyIdResult, TransportError> {
    let (tx, rx) = async_channel::unbounded();
    let request = export_public_key_with_events(config, host_key_store, public_key_line, directory, filename, None, tx);
    let (result, ()) = tokio::join!(request, async { while rx.recv().await.is_ok() {} });
    result
}

/// Run the key export chosen in the Keychain and forward authentication questions to its window.
pub async fn export_public_key_with_events(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
    public_key_line: &str,
    directory: &str,
    filename: &str,
    script: Option<&str>,
    ev_tx: async_channel::Sender<TransportEvent>,
) -> Result<SshCopyIdResult, TransportError> {
    let cmd = key_export_command(public_key_line, directory, filename, script)?;
    let conn = SshClientConnection::connect(config, host_key_store, ev_tx).await?;
    let out = tokio::time::timeout(Duration::from_secs(30), conn.exec_one_shot(&cmd)).await;
    let _ = conn.disconnect().await;
    let out = out.map_err(|_| TransportError::Io("Key export timed out after 30 seconds.".into()))??;
    if out.exit_code != 0 {
        // Custom scripts may print their diagnostic to stdout (KeychainExportPanel).
        let detail = [out.stderr.trim(), out.stdout.trim()]
            .into_iter()
            .find(|text| !text.is_empty());
        let mut error = format!("ssh_copy_id failed (exit {})", out.exit_code);
        if let Some(detail) = detail {
            error.push_str(": ");
            error.extend(detail.chars().take(1024));
        }
        return Err(TransportError::Io(error));
    }

    if script.is_some() {
        return Ok(SshCopyIdResult { added: true, already_present: false, remote_path: format!("{directory}/{filename}") });
    }
    let mut lines = out.stdout.lines();
    let status = lines.next().unwrap_or("").trim();
    let remote_path = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("~/.ssh/authorized_keys")
        .to_string();

    match status {
        "ALREADY_PRESENT" => Ok(SshCopyIdResult {
            added: false,
            already_present: true,
            remote_path,
        }),
        "ADDED" => Ok(SshCopyIdResult {
            added: true,
            already_present: false,
            remote_path,
        }),
        other => Err(TransportError::Protocol(format!(
            "unexpected ssh_copy_id output: '{other}'"
        ))),
    }
}

/// Diagnostic telemetry produced by `test_ssh_connection` for the Host Connection Test panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestReport {
    pub ok: bool,
    pub tcp_connect_ms: Option<u64>,
    pub ssh_banner: Option<String>,
    pub handshake_ms: Option<u64>,
    pub auth_ok: bool,
    pub remote_uname: Option<String>,
    pub distro: Option<String>,
    pub total_ms: u64,
    pub error: Option<String>,
}

/// Probe an SSH host end-to-end: measures TCP latency + SSH banner (when direct),
/// full `russh` handshake + authentication latency, and remote `uname` + distro.
pub async fn test_ssh_connection(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
) -> ConnectionTestReport {
    let (tx,rx)=async_channel::unbounded();
    tokio::spawn(async move{while let Ok(event)=rx.recv().await{drop(event);}});
    run_connection_test(config, host_key_store, tx, ProbeKind::Diagnostics).await
}

/// Host editor "Test connection": use a fresh authenticated connection, then
/// disconnect. The interactive action must not pre-dial or execute commands.
pub async fn test_ssh_connection_with_events(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
    ev_tx: async_channel::Sender<TransportEvent>,
) -> ConnectionTestReport {
    run_connection_test(config, host_key_store, ev_tx, ProbeKind::Authentication).await
}

#[derive(PartialEq, Eq)]
enum ProbeKind {
    Authentication,
    Diagnostics,
}

async fn run_connection_test(
    config: &SshConnectConfig,
    host_key_store: Arc<dyn HostKeyStore>,
    ev_tx: async_channel::Sender<TransportEvent>,
    kind: ProbeKind,
) -> ConnectionTestReport {
    let total_start = std::time::Instant::now();
    let mut report = ConnectionTestReport::default();
    let prepared = match credential_reentry::prepare(config, &ev_tx, true).await {
        Ok(prepared) => prepared,
        Err(error) => return ConnectionTestReport { error: Some(error.to_string()), ..report },
    };
    let config = prepared.as_ref();
    let timeout = Duration::from_secs(config.connect_timeout_secs.max(1));

    // Step 1: Measure direct TCP connect + SSH banner when no proxy/jump chain is configured.
    if kind == ProbeKind::Diagnostics && config.proxy.is_none() && config.jump_chain.is_empty() {
        let addr = format_chain_hop_address(&config.hostname, config.port);
        emit_connection_progress(&ev_tx, 1, 1, &config.hostname, &addr, ConnectionStage::Connecting, None);
        let tcp_start = std::time::Instant::now();
        match tokio::time::timeout(timeout, TcpStream::connect(&addr)).await {
            Ok(Ok(mut stream)) => {
                report.tcp_connect_ms = Some(tcp_start.elapsed().as_millis() as u64);
                let mut banner_buf = [0u8; 256];
                if let Ok(Ok(n)) = tokio::time::timeout(
                    Duration::from_secs(3),
                    stream.read(&mut banner_buf),
                )
                .await
                {
                    if n > 0 {
                        let line = String::from_utf8_lossy(&banner_buf[..n])
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if !line.is_empty() {
                            report.ssh_banner = Some(line);
                        }
                    }
                }
                drop(stream);
            }
            Ok(Err(err)) => {
                report.error = Some(tcp_connect_error_text(&addr, &err));
                report.total_ms = total_start.elapsed().as_millis() as u64;
                return report;
            }
            Err(_) => {
                report.error = Some(format!("TCP connect timed out to {addr}"));
                report.total_ms = total_start.elapsed().as_millis() as u64;
                return report;
            }
        }
    }

    // Step 2: Full SSH handshake & authentication
    let hs_start = std::time::Instant::now();
    let conn = match SshClientConnection::connect(config, host_key_store, ev_tx).await {
        Ok(c) => c,
        Err(err) => {
            report.handshake_ms = Some(hs_start.elapsed().as_millis() as u64);
            report.error = Some(err.to_string());
            report.total_ms = total_start.elapsed().as_millis() as u64;
            return report;
        }
    };
    report.handshake_ms = Some(hs_start.elapsed().as_millis() as u64);
    report.auth_ok = true;

    if kind == ProbeKind::Diagnostics {
        collect_remote_system_info(&conn, &mut report).await;
    } else {
        let banner = conn.remote_ssh_version_banner();
        report.ssh_banner = (!banner.is_empty()).then_some(banner);
    }

    let _ = conn.disconnect().await;
    report.ok = true;
    report.total_ms = total_start.elapsed().as_millis() as u64;
    report
}


async fn collect_remote_system_info(conn: &SshClientConnection, report: &mut ConnectionTestReport) {
    if let Ok(out) = conn
        .exec_one_shot(
            "uname -sr 2>/dev/null || uname -s; printf '\\n---OS---\\n'; \
             if [ -f /etc/os-release ]; then cat /etc/os-release; else uname -s; fi",
        )
        .await
    {
        if let Some((uname_part, os_part)) = out.stdout.split_once("---OS---") {
            let uname_clean = uname_part.trim().to_string();
            if !uname_clean.is_empty() {
                report.remote_uname = Some(uname_clean);
            }
            report.distro = Some(parse_distro_output(os_part));
        }
    }
}

#[cfg(test)]
mod connection_test_tests;
