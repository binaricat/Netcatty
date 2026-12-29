use super::*;

/// Opt-in Test Lab snapshot (`NETCATTY_GPUI_SEED_TEST_LAB=1`) containing ONLY
/// the 3 local verification container hosts (SSH, Telnet, VNC). Zero demo/fixture
/// hosts are seeded into normal production vaults.
pub fn build_test_lab_snapshot() -> VaultSnapshot {
    let now = Utc::now().timestamp_millis();
    let mut hosts = Vec::new();
    let custom_groups = vec!["Test Lab".to_string()];

    // Ready-to-test OrbStack/Docker local SSH lab host (`127.0.0.1:22222`)
    hosts.push(Host {
        id: "host-orbstack-test-lab".into(),
        label: "OrbStack Test Lab (127.0.0.1:22222)".into(),
        hostname: "127.0.0.1".into(),
        port: Some(22222),
        username: "testuser".into(),
        group: Some("Test Lab".into()),
        tags: vec!["lab".into(), "ssh".into(), "sftp".into()],
        os: "linux".into(),
        distro: Some("alpine".into()),
        protocol: Some(DomainProto::BuiltIn(BuiltInHostProtocol::Ssh)),
        password: Some("testpass".into()),
        save_password: Some(true),
        created_at: Some(now),
        pinned: Some(true),
        notes: Some("Local isolated OpenSSH + SFTP + HTTP echo test container.".into()),
        ..Host::default()
    });

    // Ready-to-test Telnet lab host (`127.0.0.1:22223`)
    hosts.push(Host {
        id: "host-telnet-test-lab".into(),
        label: "Telnet Lab (127.0.0.1:22223)".into(),
        hostname: "127.0.0.1".into(),
        port: Some(22223),
        username: "testuser".into(),
        group: Some("Test Lab".into()),
        tags: vec!["lab".into(), "telnet".into()],
        os: "linux".into(),
        distro: Some("linux".into()),
        protocol: Some(DomainProto::BuiltIn(BuiltInHostProtocol::Telnet)),
        created_at: Some(now),
        notes: Some("Local isolated Telnet RFC 854/NAWS echo test container.".into()),
        ..Host::default()
    });

    // Ready-to-test VNC Desktop lab host (`127.0.0.1:15900`)
    hosts.push(Host {
        id: "host-vnc-test-lab".into(),
        label: "VNC Desktop Lab (127.0.0.1:15900)".into(),
        hostname: "127.0.0.1".into(),
        port: Some(15900),
        username: String::new(),
        group: Some("Test Lab".into()),
        tags: vec!["lab".into(), "vnc".into()],
        os: "linux".into(),
        distro: Some("ubuntu".into()),
        protocol: Some(DomainProto::BuiltIn(BuiltInHostProtocol::Vnc)),
        password: Some("netcatty".into()),
        save_password: Some(true),
        created_at: Some(now),
        notes: Some("Local isolated TigerVNC + XFCE4 desktop container (1280x800).".into()),
        ..Host::default()
    });

    VaultSnapshot {
        inactive_known_hosts: Vec::new(),
        recovery_hosts: Vec::new(),
        manual_recovery_ids: Vec::new(),
        manual_forward_ids: Vec::new(),
        local_restore_id: None,
        desktop_history_import: None,
        schema_version: 1,
        payload: SyncPayload {
            hosts,
            custom_groups,
            group_configs: vec![GroupConfig {
                path: "Test Lab".into(),
                notes: Some("Local container & VM verification hosts".into()),
                ..GroupConfig::default()
            }],
            synced_at: now,
            ..SyncPayload::default()
        },
        connection_logs: Vec::new(),
        shell_history: Vec::new(),
        completion_history: Vec::new(),
        completion_seeded_hosts:Vec::new(),
        completion_history_cleared:false,
        pending_host_password_deletions:Vec::new(),
    }
}

pub(super) fn connection_log_item(l: &ConnectionLog) -> ConnectionLogItem {
    ConnectionLogItem {
        session_id:l.session_id.clone(),
        theme_id: l.theme_id.clone(),
        font_size: l.font_size,
        id: l.id.clone(),
        host_label: l.host_label.clone(),
        hostname: l.hostname.clone(),
        username: l.username.clone(),
        protocol: domain_proto_to_ui(Some(&l.protocol)),
        start_time: l.start_time,
        // Both the history row and replay treat a zero endTime as ongoing.
        end_time: l.end_time.filter(|end| *end != 0),
        local_username: l.local_username.clone(),
        local_hostname: l.local_hostname.clone(),
        avatar: {
            let host = Host {
                os: l.host_os.clone().unwrap_or_else(|| "linux".into()),
                distro: l.host_distro.clone(),
                icon_id: l.host_icon_id,
                icon_mode: l.host_icon_mode,
                icon_color_mode: l.host_icon_color_mode,
                icon_color: l.host_icon_color,
                icon_color_custom: l.host_icon_color_custom.clone(),
                ..Host::default()
            };
            let custom = crate::shell::host_avatar_override(&host);
            (custom.is_some() || l.host_distro.as_ref().is_some_and(|d| !d.is_empty()))
                .then(|| (l.host_distro.clone(), custom))
        },
        clips: netcatty_domain::session_log::recording_clips(l),
        desktop: l.remote_desktop_meta.clone(),
        events: l.remote_desktop_events.clone().unwrap_or_default(),
        starred: l.saved,
        transcript: l.terminal_data.clone().unwrap_or_default(),
    }
}

pub fn domain_proto_to_ui(proto: Option<&DomainProto>) -> HostProtocol {
    match proto {
        Some(DomainProto::Plugin(_)) => HostProtocol::Plugin,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Mosh)) => HostProtocol::Mosh,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Et)) => HostProtocol::Et,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Telnet)) => HostProtocol::Telnet,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Rdp)) => HostProtocol::Rdp,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Vnc)) => HostProtocol::Vnc,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Serial)) => HostProtocol::Serial,
        Some(DomainProto::BuiltIn(BuiltInHostProtocol::Local)) => HostProtocol::Local,
        _ => HostProtocol::Ssh,
    }
}

pub fn ui_proto_to_domain(proto: HostProtocol) -> DomainProto {
    DomainProto::BuiltIn(match proto {
        HostProtocol::Plugin => return DomainProto::Plugin("plugin:".into()),
        HostProtocol::Ssh => BuiltInHostProtocol::Ssh,
        HostProtocol::Mosh => BuiltInHostProtocol::Mosh,
        HostProtocol::Et => BuiltInHostProtocol::Et,
        HostProtocol::Telnet => BuiltInHostProtocol::Telnet,
        HostProtocol::Rdp => BuiltInHostProtocol::Rdp,
        HostProtocol::Vnc => BuiltInHostProtocol::Vnc,
        HostProtocol::Serial => BuiltInHostProtocol::Serial,
        HostProtocol::Local => BuiltInHostProtocol::Local,
    })
}

/// Electron `hasCompanionRdp` / `hasCompanionVnc` (`domain/remoteDesktop.ts`): a host whose
/// SSH-style protocol has an enabled RDP or VNC companion config shows a `+RDP` / `+VNC` badge.
pub(crate) fn companion_desktops(protocol: HostProtocol, rdp_enabled: bool, vnc_enabled: bool) -> (bool, bool) {
    let eligible = !matches!(protocol, HostProtocol::Serial | HostProtocol::Local | HostProtocol::Plugin);
    (
        eligible && protocol != HostProtocol::Rdp && rdp_enabled,
        eligible && protocol != HostProtocol::Vnc && vnc_enabled,
    )
}

pub fn domain_host_to_ui(host: &Host) -> HostEntry {
    let protocol = domain_proto_to_ui(host.protocol.as_ref());
    let port = host.port.unwrap_or_else(|| protocol.default_port());
    let distro = netcatty_domain::host_tree::get_effective_host_distro(host).to_string();
    let (companion_rdp, companion_vnc) = companion_desktops(
        protocol,
        host.rdp_config.as_ref().is_some_and(|c| c.enabled == Some(true)),
        host.vnc_config.as_ref().is_some_and(|c| c.enabled == Some(true)),
    );
    HostEntry {
        vault_index: usize::MAX,
        notes: host.notes.clone(),
        avatar: crate::shell::host_avatar_override(host),
        id: host.id.clone(),
        label: host.label.clone(),
        hostname: host.hostname.clone(),
        username: host.username.clone(),
        port,
        distro,
        protocol,
        domain: host.rdp_config.as_ref().and_then(|r| r.domain.clone()),
        local_shell_name: host.local_shell_name.clone(),
        tags: host.tags.clone(),
        group: host.group.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(str::to_owned),
        companion_rdp,
        companion_vnc,
        created_at: host.created_at.unwrap_or(0).max(0) as u64,
    }
}

pub(crate) fn merge_ui_host_into_domain(
    entry: &HostEntry,
    group: Option<String>,
    existing: Option<Host>,
) -> Host {
    let mut host = existing.unwrap_or_else(|| Host {
        ssh_input_compatibility: (entry.protocol == HostProtocol::Ssh).then_some(false),
        ..Host::default()
    });
    host.id = entry.id.clone();
    host.label = entry.label.clone();
    host.hostname = entry.hostname.clone();
    host.username = entry.username.clone();
    host.port = Some(entry.port);
    host.group = group;
    host.tags = entry.tags.clone();
    if entry.protocol != HostProtocol::Plugin {
        host.protocol = Some(ui_proto_to_domain(entry.protocol));
    } else {
        netcatty_domain::plugin_connection::strip_builtin_fields(&mut host);
    }
    host.distro = Some(entry.distro.clone());
    host.local_shell_name = entry.local_shell_name.clone();
    if entry.created_at > 0 {
        host.created_at = Some(entry.created_at as i64);
    }
    if entry.protocol == HostProtocol::Rdp {
        let mut rdp = host.rdp_config.unwrap_or_default();
        rdp.enabled = Some(true);
        rdp.port = Some(entry.port);
        if entry.domain.is_some() {
            rdp.domain = entry.domain.clone();
        }
        host.rdp_config = Some(rdp);
    } else if entry.protocol == HostProtocol::Vnc {
        let mut vnc = host.vnc_config.unwrap_or_default();
        vnc.enabled = Some(true);
        vnc.port = Some(entry.port);
        host.vnc_config = Some(vnc);
    }
    host
}

pub(super) fn clear_ssh_key_references(payload: &mut SyncPayload, id: &str) {
    for host in &mut payload.hosts {
        if host.identity_file_id.as_deref() == Some(id) {
            host.identity_file_id = None;
        }
    }
    for identity in &mut payload.identities {
        if identity.key_id.as_deref() == Some(id) {
            identity.key_id = None;
        }
    }
}

pub(super) fn wait_for_security_keygen_cancellable(
    child: &mut std::process::Child,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<std::process::ExitStatus, DomainError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    loop {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(DomainError::Crypto("ssh-keygen cancelled by user".into()));
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                let reason = result.err().map_or_else(|| "key generation timed out".into(), |e| e.to_string());
                return Err(DomainError::Crypto(format!("ssh-keygen: {reason}")));
            }
        }
    }
}

pub(super) fn security_keygen_binary() -> PathBuf {
    if let Ok(path) = std::env::var("NETCATTY_SSH_KEYGEN_PATH") {
        if !path.trim().is_empty() { return PathBuf::from(path.trim()); }
    }
    #[cfg(target_os = "macos")]
    for path in ["/opt/homebrew/bin/ssh-keygen", "/usr/local/bin/ssh-keygen", "/usr/bin/ssh-keygen"] {
        if Path::new(path).is_file() { return path.into(); }
    }
    "ssh-keygen".into()
}

pub(crate) fn parse_single_import_source(
    seen: &[Host],
    format: ImportFormat,
    name: Option<&str>,
    text: &str,
    master_password: Option<&str>,
) -> Result<VaultImportResult, DomainError> {
    let mut parsed = match format {
        ImportFormat::Csv => netcatty_domain::importers::import_csv_with_existing(text, seen)?,
        ImportFormat::MobaxtermIni => {
            MobaXtermImporter.import_with_master_password(text, master_password)?
        }
        ImportFormat::OpenSshConfig => OpenSshConfigImporter::default().import_str(text)?,
        ImportFormat::PuttyReg => PuttyRegImporter.import_str(text)?,
        ImportFormat::SecureCrt => SecureCrtImporter.import_with_file_name(text, name)?,
        ImportFormat::FinalShell => FinalShellImporter.import_str(text)?,
        ImportFormat::RdpFile => RdpFileImporter.import_with_file_name(text, name)?,
        ImportFormat::NetcattyJson => NetcattyJsonImporter.import_str(text)?,
    };
    if let Some(name) = name {
        for warning in &mut parsed.warnings {
            *warning = format!("{name}: {warning}");
        }
    }
    Ok(parsed)
}

pub(crate) fn accumulate_parsed(result: &mut VaultImportResult, mut parsed: VaultImportResult) {
    result.hosts.append(&mut parsed.hosts);
    result.keys.append(&mut parsed.keys);
    result.groups.append(&mut parsed.groups);
    result.warnings.append(&mut parsed.warnings);
    result.csv_passphrases.append(&mut parsed.csv_passphrases);
    result.stats.parsed += parsed.stats.parsed;
    result.stats.skipped += parsed.stats.skipped;
    result.stats.imported += parsed.stats.imported;
    result.stats.duplicates += parsed.stats.duplicates;
}

pub(crate) fn finalize_parsed_import(
    mut result: VaultImportResult,
    format: ImportFormat,
    group: Option<&str>,
) -> VaultImportResult {
    if let Some(group) = group {
        result.apply_group(format, group);
    }
    if !matches!(
        format,
        ImportFormat::SecureCrt | ImportFormat::FinalShell | ImportFormat::NetcattyJson
    ) {
        result.stats.duplicates += result.dedupe_source_hosts();
    }
    if matches!(format, ImportFormat::OpenSshConfig | ImportFormat::RdpFile) {
        // Missing RDP addresses count as skipped, not parsed. Preserve the number of literal Host patterns from the input files.
        // Inline jump hosts count only toward the final imported total.
        result.stats.imported = result.hosts.len();
    } else {
        result.finish_stats();
    }
    result
}

pub(super) fn compute_pubkey_fingerprint(pubkey_line: &str) -> Option<String> {
    let b64 = pubkey_line.split_whitespace().nth(1)?;
    WebCryptoCompatibleCrypto::openssh_sha256_fingerprint(b64)
}

pub(super) fn preserve_optional<T: PartialEq>(stored:Option<T>, value:T, default:T) -> Option<T> {
    if stored.is_none() && value == default { None } else { Some(value) }
}

pub(super) fn split_endpoint(endpoint: &str, default_port: u16) -> (String, u16) {
    if let Some((h, p)) = endpoint.rsplit_once(':') {
        if let Ok(port) = p.parse::<u16>() {
            return (h.trim().to_string(), port);
        }
    }
    (endpoint.trim().to_string(), default_port)
}

pub(super) fn format_timestamp_short(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "Unknown".into())
}

pub(super) fn format_timestamp_date(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "Unknown".into())
}

pub(super) fn parse_rd_cert_expires_at(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Pinned") {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp_millis());
    }
    chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|dt| dt.and_utc().timestamp_millis())
}

pub(super) fn format_duration_ms(start: i64, end: Option<i64>) -> String {
    let Some(e) = end else {
        return "Live".into();
    };
    let secs = ((e - start).max(0) / 1000) as u64;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}


/// Outcome of [`VaultRuntime::agent_import_hosts`].
#[derive(Debug, Clone, Default)]
pub struct AgentHostImport {
    /// The parsed import result, exactly as the importer returned it (before duplicate
    /// skipping), matching what Electron's `host.import` reports as `stats` and `previewHosts`.
    pub parsed: VaultImportResult,
    pub added_count: usize,
    pub skipped_existing_count: usize,
    /// Hosts that were added to the vault (empty for a dry run).
    pub added_hosts: Vec<Host>,
}
