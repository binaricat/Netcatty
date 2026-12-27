use super::*;

pub(super) fn is_moba_bookmark_section(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case("bookmarks") {
        return true;
    }
    trimmed
        .get(..10)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bookmarks_"))
        && !trimmed[10..].is_empty()
        && trimmed[10..].bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn is_moba_candidate_section(name: &str) -> bool {
    let trimmed = name.trim();
    is_moba_bookmark_section(trimmed)
        || trimmed.eq_ignore_ascii_case("sessions")
        || trimmed.eq_ignore_ascii_case("bookmarks2")
        || trimmed.eq_ignore_ascii_case("bookmark")
}

pub(super) fn is_standard_moba_session(raw: &str) -> bool {
    let mut s = raw.trim_start();
    if let Some(after_semi) = s.strip_prefix(';') {
        let after_ws = after_semi.trim_start();
        if after_ws
            .get(..6)
            .is_some_and(|w| w.eq_ignore_ascii_case("logout"))
        {
            s = after_ws[6..].trim_start();
        }
    }
    let Some(after_hash) = s.strip_prefix('#') else {
        return false;
    };
    let digit_len = after_hash
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_len == 0 {
        return false;
    }
    let rest = &after_hash[digit_len..];
    rest.is_empty() || rest.starts_with('#')
}

pub(super) fn is_signed_integer(raw: &str) -> bool {
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn parse_legacy_moba_proto(tok: &str) -> Option<BuiltInHostProtocol> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "ssh" | "ssh2" | "ssh-2" => Some(BuiltInHostProtocol::Ssh),
        "rdp" => Some(BuiltInHostProtocol::Rdp),
        "vnc" => Some(BuiltInHostProtocol::Vnc),
        "telnet" => Some(BuiltInHostProtocol::Telnet),
        "local" => Some(BuiltInHostProtocol::Local),
        _ => None,
    }
}

pub(super) fn strip_legacy_moba_scheme(tok: &str) -> &str {
    for prefix in ["ssh:", "rdp:", "vnc:"] {
        if tok
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        {
            return tok[prefix.len()..].trim();
        }
    }
    tok
}

/// MobaXterm `.mxtsessions` / `MobaXterm.ini` importer (`02d-133`, `02d-135`, `02d-150`).
#[derive(Debug, Clone, Default)]
pub struct MobaXtermImporter;

impl MobaXtermImporter {
    pub fn import_with_master_password(
        &self,
        input: &str,
        master_password: Option<&str>,
    ) -> Result<VaultImportResult, DomainError> {
        let mut result = VaultImportResult::default();
        let mut section_groups: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut password_entries: Vec<(String, String)> = Vec::new();
        let mut credential_entries: Vec<(String, MobaCredentialEntry)> = Vec::new();
        let mut misc: BTreeMap<String, String> = BTreeMap::new();
        let mut has_sesspass = false;
        let mut entries: Vec<(String, String, String)> = Vec::new();

        let mut section = String::new();
        for line in input.trim_start_matches('\u{feff}').lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 3 {
                section = trimmed[1..trimmed.len() - 1].to_string();
                continue;
            }
            let Some((raw_k, raw_v)) = trimmed.split_once('=') else {
                continue;
            };
            let key = raw_k.trim();
            let value = raw_v.trim();
            if key.is_empty() {
                continue;
            }
            let section_name = section.trim();
            let is_bookmark = is_moba_bookmark_section(section_name);

            if is_bookmark && key.eq_ignore_ascii_case("subrep") {
                section_groups.insert(section.clone(), import_group_name(value));
                continue;
            }
            if is_bookmark && key.eq_ignore_ascii_case("imgnum") {
                continue;
            }
            if section_name.eq_ignore_ascii_case("passwords") && !value.is_empty() {
                upsert_kv(&mut password_entries, key.to_string(), value.to_string());
                continue;
            }
            if section_name.eq_ignore_ascii_case("credentials") && !value.is_empty() {
                if let Some((user, cipher)) = value.split_once(':') {
                    if !user.is_empty() {
                        upsert_kv(
                            &mut credential_entries,
                            key.to_string(),
                            MobaCredentialEntry {
                                username: user.to_string(),
                                ciphertext: cipher.to_string(),
                            },
                        );
                    }
                }
                continue;
            }
            if section_name.eq_ignore_ascii_case("misc") {
                misc.insert(key.to_ascii_lowercase(), value.to_string());
                continue;
            }
            if section_name.eq_ignore_ascii_case("sesspass") {
                has_sesspass = true;
                continue;
            }
            entries.push((section.clone(), key.to_string(), value.to_string()));
        }

        for (entry_section, raw_key, raw_value) in entries {
            if !is_moba_candidate_section(&entry_section) || raw_value.is_empty() {
                continue;
            }

            let is_bookmark = is_moba_bookmark_section(&entry_section);
            let has_bookmark_group = section_groups.contains_key(&entry_section);
            let normalized_key = raw_key.replace('\\', "/");
            let key_parts: Vec<&str> = normalized_key
                .split('/')
                .filter(|s| !s.is_empty())
                .collect();
            let label = if is_bookmark && has_bookmark_group {
                raw_key.clone()
            } else {
                key_parts
                    .last()
                    .copied()
                    .unwrap_or(raw_key.as_str())
                    .to_string()
            };
            let group = if is_bookmark && has_bookmark_group {
                section_groups.get(&entry_section).cloned().flatten()
            } else if key_parts.len() > 1 {
                import_group_name(&key_parts[..key_parts.len() - 1].join("/"))
            } else {
                None
            };

            let mut protocol: Option<BuiltInHostProtocol> = None;
            let mut hostname: Option<String> = None;
            let mut username: String = String::new();
            let mut port: Option<u16> = None;
            let mut rdp_config: Option<RdpConfig> = None;
            let mut vnc_config: Option<VncConfig> = None;

            if is_standard_moba_session(&raw_value) {
                let outer_fields: Vec<&str> = raw_value.split('#').collect();
                let session_fields: Vec<&str> = if outer_fields.len() >= 3 {
                    outer_fields[2].split('%').collect()
                } else {
                    Vec::new()
                };
                let session_type = session_fields.first().map(|s| s.trim()).unwrap_or("");
                if session_type.is_empty() || !session_type.bytes().all(|b| b.is_ascii_digit()) {
                    result
                        .warnings
                        .push(format!("MobaXterm entry \"{label}\": invalid session type."));
                    result.stats.skipped += 1;
                    continue;
                }
                if !matches!(session_type, "0" | "4" | "5" | "7") {
                    result.warnings.push(format!(
                        "MobaXterm entry \"{label}\": unsupported session type."
                    ));
                    result.stats.skipped += 1;
                    continue;
                }

                if session_type == "4" {
                    protocol = Some(BuiltInHostProtocol::Rdp);
                    hostname = session_fields
                        .get(1)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let rdp_port = session_fields
                        .get(2)
                        .and_then(|s| ssh_import::port(s))
                        .unwrap_or(crate::remote_desktop::DEFAULT_RDP_PORT);
                    port = Some(rdp_port);
                    let raw_user = session_fields
                        .get(3)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty() && *s != "<default>");
                    if let Some(u) = raw_user {
                        let (split_user, split_domain) =
                            crate::remote_desktop::split_windows_user_domain(Some(u), None);
                        username = split_user;
                        rdp_config = Some(RdpConfig {
                            port: Some(rdp_port),
                            domain: (!split_domain.is_empty()).then_some(split_domain),
                            ..Default::default()
                        });
                    } else {
                        rdp_config = Some(RdpConfig {
                            port: Some(rdp_port),
                            ..Default::default()
                        });
                    }
                } else if session_type == "5" {
                    protocol = Some(BuiltInHostProtocol::Vnc);
                    hostname = session_fields
                        .get(1)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let vnc_port = session_fields
                        .get(2)
                        .and_then(|s| crate::remote_desktop::parse_vnc_port_or_display(s))
                        .unwrap_or(crate::remote_desktop::DEFAULT_VNC_PORT);
                    port = Some(vnc_port);
                    let raw_user = session_fields
                        .get(3)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty() && *s != "<default>" && !is_signed_integer(s));
                    if let Some(u) = raw_user {
                        username = u.to_string();
                    }
                    vnc_config = Some(VncConfig {
                        port: Some(vnc_port),
                        ..Default::default()
                    });
                } else {
                    protocol = Some(BuiltInHostProtocol::Ssh);
                    hostname = session_fields
                        .get(1)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    port = Some(
                        session_fields
                            .get(2)
                            .and_then(|s| ssh_import::port(s))
                            .unwrap_or(22),
                    );
                    if let Some(u) = session_fields
                        .get(3)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty() && *s != "<default>")
                    {
                        username = u.to_string();
                    }
                }
            } else {
                let tokens: Vec<&str> = raw_value
                    .split('#')
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .collect();
                if !tokens.is_empty() {
                    protocol = parse_legacy_moba_proto(tokens[0])
                        .or_else(|| tokens.iter().find_map(|t| parse_legacy_moba_proto(t)));
                    for tok in &tokens {
                        // Electron shares parseTarget with CSV, including SSH commands,
                        // bracketed IPv6, JumpServer logins and protocol suffixes.
                        if let Some(target) = host_csv::parse_import_target(strip_legacy_moba_scheme(tok)) {
                            hostname = Some(target.hostname);
                            username = target.username.unwrap_or_default();
                            port = target.port;
                            if let Some(tp) = target.protocol.and_then(|p| p.built_in()) {
                                protocol = Some(tp);
                            }
                            break;
                        }
                    }
                    if let Some(num_port) = tokens.iter().find_map(|t| ssh_import::port(t)) {
                        port = Some(num_port);
                    }
                    if username.is_empty() {
                        if let Some(user_tok) = tokens.iter().find(|t| t.contains('@')) {
                            if let Some((u, _)) = user_tok.split_once('@') {
                                username = u.to_string();
                            }
                        }
                    }
                }
            }

            let Some(hostname) = hostname else {
                result
                    .warnings
                    .push(format!("MobaXterm entry \"{label}\": missing hostname."));
                result.stats.skipped += 1;
                continue;
            };

            let effective_proto = protocol.unwrap_or(BuiltInHostProtocol::Ssh);
            let mut os = "linux".to_string();
            let mut os_override = Some("auto".to_string());
            if effective_proto == BuiltInHostProtocol::Rdp {
                os = "windows".to_string();
                os_override = Some("windows".to_string());
                if rdp_config.is_none() {
                    let (split_user, split_domain) =
                        crate::remote_desktop::split_windows_user_domain(Some(&username), None);
                    username = split_user;
                    let rdp_port = port.unwrap_or(crate::remote_desktop::DEFAULT_RDP_PORT);
                    port = Some(rdp_port);
                    rdp_config = Some(RdpConfig {
                        port: Some(rdp_port),
                        domain: (!split_domain.is_empty()).then_some(split_domain),
                        ..Default::default()
                    });
                }
            } else if effective_proto == BuiltInHostProtocol::Vnc && vnc_config.is_none() {
                let vnc_port = port.unwrap_or(crate::remote_desktop::DEFAULT_VNC_PORT);
                port = Some(vnc_port);
                vnc_config = Some(VncConfig {
                    port: Some(vnc_port),
                    ..Default::default()
                });
            }

            // Local shells use the same merge key as CSV local entries (default 22).
            let default_port = match effective_proto {
                BuiltInHostProtocol::Local => 22,
                _ => effective_proto.default_port(),
            };
            let host = Host {
                id: Uuid::new_v4().to_string(),
                label: match label.trim() {
                    "" => hostname.trim(),
                    value => value,
                }.to_owned(),
                hostname: hostname.trim().to_owned(),
                port: Some(port.unwrap_or(default_port)),
                username: username.trim().to_owned(),
                created_at: Some(chrono::Utc::now().timestamp_millis()),
                group,
                os,
                os_override,
                protocol: Some(HostProtocol::BuiltIn(effective_proto)),
                rdp_config,
                vnc_config,
                ssh_input_compatibility: Some(false),
                ..Host::default()
            };
            validate_session_draft(&host)?;
            result.hosts.push(host);
        }

        result.stats.duplicates += result.dedupe_source_hosts();
        let ini_sections = MobaIniSections {
            passwords: password_entries,
            credentials: credential_entries,
            session_p: misc.get("sessionp").cloned(),
            sys_username: misc.get("mpsetaccount").cloned(),
            sys_hostname: misc.get("mpsetcomputer").cloned(),
            passwords_in_registry: misc.get("passwordsinregistry").map(String::as_str) == Some("1"),
            has_sesspass,
        };
        attach_mobaxterm_passwords(
            &mut result.hosts,
            &ini_sections,
            master_password,
            &mut result.warnings,
        );

        let mut seen_groups = BTreeSet::new();
        for host in &result.hosts {
            if let Some(ref g) = host.group {
                if !g.is_empty() && seen_groups.insert(g.clone()) {
                    result.groups.push(g.clone());
                }
            }
        }
        result.finalize_stats();
        Ok(result)
    }
}

impl VaultImporter for MobaXtermImporter {
    fn format(&self) -> ImportFormat {
        ImportFormat::MobaxtermIni
    }

    fn import_str(&self, input: &str) -> Result<VaultImportResult, DomainError> {
        self.import_with_master_password(input, None)
    }

    fn export_hosts(&self, _hosts: &[Host]) -> Result<String, DomainError> {
        Err(DomainError::Import(
            "MobaXterm export is not supported".into(),
        ))
    }
}

