use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    OpenSshConfig,
    Csv,
    PuttyReg,
    MobaxtermIni,
    SecureCrt,
    FinalShell,
    RdpFile,
    NetcattyJson,
}

/// Import counters with the meaning Electron gives them in `domain/vaultImport.ts`:
/// `parsed` counts source entries that carried a hostname, `skipped` the entries the
/// importer dropped, `imported` the hosts kept after in-source duplicates were merged
/// and `duplicates` how many in-source duplicates were merged. Hosts that already exist
/// in the vault are not part of these numbers; they are reported by the apply step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VaultImportStats {
    pub parsed: usize,
    pub skipped: usize,
    pub imported: usize,
    pub duplicates: usize,
}

#[derive(Debug, Clone, Default)]
pub struct VaultImportResult {
    pub hosts: Vec<Host>,
    pub keys: Vec<SshKey>,
    pub groups: Vec<String>,
    pub warnings: Vec<String>,
    pub csv_passphrases: Vec<(String, String)>,
    pub stats: VaultImportStats,
}

pub trait VaultImporter: Send + Sync {
    fn format(&self) -> ImportFormat;
    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError>;
    fn export_hosts(&self, hosts: &[Host]) -> Result<String, DomainError>;
}

/// Non-destructive managed source detachment (#15 #9, #3428/#3429):
/// detaches `managed_source_id` metadata from vault hosts ONLY — never touches disk files.
pub fn detach_managed_source(hosts: &mut [Host], source_id: &str) -> usize {
    let mut detached = 0;
    for host in hosts.iter_mut() {
        if host.managed_source_id.as_deref() == Some(source_id) {
            host.managed_source_id = None;
            detached += 1;
        }
    }
    detached
}

/// OpenSSH `~/.ssh/config` importer & serializer with repeated-`Host` merging (first-match-wins).
#[derive(Debug, Clone, Default)]
pub struct OpenSshConfigImporter {
    pub managed_source_id: Option<String>,
    pub default_group: Option<String>,
}

impl VaultImporter for OpenSshConfigImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::OpenSshConfig
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        ssh_import::parse(input, self)
    }

    fn export_hosts(&self, hosts: &[Host]) -> Result<String, DomainError> {
        serialize_ssh_hosts(hosts, hosts)
    }
}

/// CSV host importer (`label,hostname,port,username,protocol,group,tags`).
#[derive(Debug, Clone, Default)]
pub struct CsvImporter;

impl VaultImporter for CsvImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::Csv
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        host_csv::import_csv_with_existing(input, &[])
    }

    fn export_hosts(&self, hosts: &[Host]) -> Result<String, DomainError> {
        Ok(export_csv(hosts, &[], &[], &[], &[], &BTreeMap::new()))
    }
}

/// Match the session fields checked by Electron's buildVaultHostFromDraft
/// before merging records or attaching any saved credentials.
pub(super) fn validate_session_draft(host: &Host) -> Result<(), DomainError> {
    if host.hostname.is_empty() {
        return Err(DomainError::Import("hostname is required.".into()));
    }
    for (field, value) in [
        ("hostname", &host.hostname),
        ("label", &host.label),
        ("username", &host.username),
    ] {
        if value.contains(['\r', '\n', '\0']) {
            return Err(DomainError::Import(format!(
                "{field} must not contain line breaks or null bytes."
            )));
        }
        if field == "hostname" && value.contains(char::is_whitespace) {
            return Err(DomainError::Import("hostname must not contain whitespace.".into()));
        }
    }
    Ok(())
}

/// PuTTY Windows `.reg` session export importer.
#[derive(Debug, Clone, Default)]
pub struct PuttyRegImporter;

impl VaultImporter for PuttyRegImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::PuttyReg
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        let mut result = VaultImportResult::default();
        let mut current_name: Option<String> = None;
        let mut fields: BTreeMap<String, String> = BTreeMap::new();

        let flush = |name: Option<String>,
                     map: &mut BTreeMap<String, String>,
                     out: &mut VaultImportResult| {
            let Some(session_name) = name else {
                map.clear();
                return;
            };
            if let Some(hostname) = map.get("HostName").filter(|h| !h.is_empty()).map(|s| s.trim()) {
                let protocol = map.get("Protocol").map(|s| s.trim().to_ascii_lowercase());
                let (protocol, default_port) = match protocol.as_deref() {
                    Some("telnet") => (BuiltInHostProtocol::Telnet, 23),
                    Some("rdp" | "vnc" | "local") => {
                        out.stats.skipped += 1;
                        out.warnings.push(format!(
                            "PuTTY session \"{session_name}\": unsupported protocol."
                        ));
                        map.clear();
                        return;
                    }
                    _ => (BuiltInHostProtocol::Ssh, 22),
                };
                let port = map.get("PortNumber")
                    .and_then(|v| v.strip_prefix("dword:"))
                    .filter(|hex| hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok())
                    .filter(|port| *port > 0)
                    .unwrap_or(default_port);
                out.hosts.push(Host {
                    id: Uuid::new_v4().to_string(),
                    label: match session_name.trim() {
                        "" => hostname,
                        label => label,
                    }.to_owned(),
                    created_at: Some(chrono::Utc::now().timestamp_millis()),
                    hostname: hostname.to_owned(),
                    port: Some(port),
                    username: map.get("UserName").map(|u| u.trim().to_owned()).unwrap_or_default(),
                    protocol: Some(HostProtocol::BuiltIn(protocol)),
                    ssh_input_compatibility: Some(false),
                    os_override: Some("auto".into()),
                    ..Host::default()
                });
            }
            map.clear();
        };

        const ROOTS: [&str; 2] = [
            r"HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\",
            r"HKEY_LOCAL_MACHINE\Software\SimonTatham\PuTTY\Sessions\",
        ];
        for line in input.lines() {
            let t = line.trim().trim_start_matches('\u{feff}').trim_start();
            if let Some(section) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                flush(current_name.take(), &mut fields, &mut result);
                current_name = ROOTS.iter().find_map(|root| {
                    let prefix = section.get(..root.len())?;
                    let name = &section[root.len()..];
                    (prefix.eq_ignore_ascii_case(root) && !name.is_empty())
                        .then(|| decode_uri_component(name).unwrap_or_else(|| name.to_owned()))
                });
            } else if current_name.is_some() {
                let Some((key, raw)) = t.strip_prefix('"').and_then(|t| t.split_once("\"=")) else {
                    continue;
                };
                if !matches!(key, "HostName" | "UserName" | "Protocol" | "PortNumber") {
                    continue;
                }
                let value = raw.trim();
                let decoded = if key == "PortNumber" {
                    value.to_owned()
                } else if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
                    inner.replace("\\\\", "\\").replace("\\\"", "\"")
                } else {
                    value.to_owned()
                };
                fields.insert(key.to_owned(), decoded);
            }
        }
        flush(current_name, &mut fields, &mut result);
        for host in &result.hosts {
            validate_session_draft(host)?;
        }
        result.finalize_stats();
        Ok(result)
    }

    fn export_hosts(&self, _hosts: &[Host]) -> Result<String, DomainError> {
        Err(DomainError::Import(
            "PuTTY .reg export is not supported".into(),
        ))
    }
}

// ============================================================================
// MobaXterm Crypto & Importer (`02d-133`, `02d-135`, `02d-150`)
// ============================================================================

