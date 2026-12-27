use super::*;
use crate::importers::{destination::normalize_key_path_key, ssh_import};
use netcatty_quick_connect::{is_quick_connect_input, parse_quick_connect_input, QuickConnectProtocol};

pub(in crate::importers) fn resolve_hops_with_existing(
    hosts: &mut Vec<Host>,
    requested: &[(String, String, usize)],
    warnings: &mut Vec<String>,
    existing_hosts: &[Host],
) {
    let mut inline_hosts: Vec<Host> = Vec::new();

    for (host_id, raw, csv_row) in requested {
        let Some(host_idx) = hosts.iter().position(|h| &h.id == host_id) else {
            continue;
        };
        let decoded = decode("proxyjump", raw);
        let specs: Vec<&str> = decoded
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty() && !part.eq_ignore_ascii_case("none"))
            .collect();
        if specs.is_empty() {
            continue;
        }

        let host_group = hosts[host_idx].group.clone();
        let host_label = hosts[host_idx].label.clone();
        let mut resolved_ids: Vec<String> = Vec::new();
        let mut unresolved_names: Vec<String> = Vec::new();
        let inline_count_before = inline_hosts.len();
        let mut chain_rejected = false;

        for spec in specs {
            let Some(jump) = ssh_import::hop(spec) else {
                warnings.push(format!(
                    "CSV row {csv_row}: ProxyJump hop \"{spec}\" was ignored because it is not a valid jump host."
                ));
                chain_rejected = true;
                continue;
            };

            // An existing label can contain characters that are not valid in
            // a new hostname. Resolve endpoints first, then labels, then inline.
            let resolved_id = [false, true].into_iter().find_map(|by_label| {
                let matches: Vec<_> = hosts.iter()
                    .chain(&inline_hosts)
                    .chain(existing_hosts)
                    .filter(|cand| csv_jump_matches(&jump, cand, by_label))
                    .collect();
                (!matches.is_empty()).then(|| {
                    pick_csv_jump_candidate(&matches, host_group.as_deref()).id.clone()
                })
            });
            let resolved_id = resolved_id.or_else(|| {
                if !is_quick_connect_input(&jump.hostname) {
                    return None;
                }
                // Only an unmatched hop creates a draft. A malformed draft
                // rolls back this row's new hops without aborting CSV import.
                let mut jump = jump;
                let original = jump.hostname;
                jump.hostname = original.trim().to_owned();
                jump.label.clone_from(&jump.hostname);
                jump.username = jump.username.trim().to_owned();
                if jump.port == Some(0) || validate_session_draft(&jump).is_err() {
                    return None;
                }
                let id = jump.id.clone();
                unresolved_names.push(original);
                inline_hosts.push(jump);
                Some(id)
            });

            let Some(resolved_id) = resolved_id else {
                warnings.push(format!(
                    "CSV row {csv_row}: ProxyJump hop \"{spec}\" was ignored because it is not a valid jump host."
                ));
                chain_rejected = true;
                continue;
            };

            if !resolved_ids.contains(&resolved_id) {
                resolved_ids.push(resolved_id);
            }
        }

        if chain_rejected || resolved_ids.contains(host_id) {
            inline_hosts.truncate(inline_count_before);
            if resolved_ids.contains(host_id) {
                warnings.push(format!(
                    "CSV: detected circular reference in ProxyJump for \"{host_label}\", skipping chain."
                ));
            }
            continue;
        }

        if !resolved_ids.is_empty() {
            hosts[host_idx].host_chain = Some(HostChainConfig {
                host_ids: resolved_ids,
                ..Default::default()
            });
        }
        if !unresolved_names.is_empty() {
            warnings.push(format!(
                "CSV: created inline jump host(s) for \"{host_label}\": {}",
                unresolved_names.join(", ")
            ));
        }
    }

    hosts.extend(inline_hosts);

    let snapshot = hosts.clone();
    for host in hosts.iter_mut() {
        let has_chain = host
            .host_chain
            .as_ref()
            .is_some_and(|c| !c.host_ids.is_empty());
        if has_chain && participates_in_cycle(&host.id, &snapshot, &mut HashSet::new()) {
            warnings.push(format!(
                "CSV: detected circular dependency in jump chain for \"{}\", removing chain.",
                host.label
            ));
            host.host_chain = None;
        }
    }
}

#[allow(dead_code)]
pub(in crate::importers) fn resolve_hops(hosts: &mut [Host], requested: &[(usize, String)]) {
    let mut vec_hosts = hosts.to_vec();
    let req: Vec<(String, String, usize)> = requested
        .iter()
        .filter_map(|(idx, raw)| {
            vec_hosts
                .get(*idx)
                .map(|h| (h.id.clone(), raw.clone(), *idx + 2))
        })
        .collect();
    let mut warnings = Vec::new();
    resolve_hops_with_existing(&mut vec_hosts, &req, &mut warnings, &[]);
    for (dst, src) in hosts.iter_mut().zip(vec_hosts.iter()) {
        dst.host_chain = src.host_chain.clone();
    }
}

/// Retarget `host_chain.host_ids` using a dropped-id -> retained/existing-id map,
/// removing self-references, duplicate hop IDs, or empty chains.
pub fn retarget_jump_host_ids(hosts: &mut [Host], remap: &HashMap<String, String>) {
    if remap.is_empty() {
        return;
    }
    for host in hosts.iter_mut() {
        let Some(chain) = &mut host.host_chain else {
            continue;
        };
        if chain.host_ids.is_empty() {
            continue;
        }
        let mut seen = HashSet::new();
        let mut next_ids = Vec::with_capacity(chain.host_ids.len());
        for hop_id in &chain.host_ids {
            let mapped = remap.get(hop_id).unwrap_or(hop_id);
            if mapped.is_empty() || mapped == &host.id || !seen.insert(mapped.clone()) {
                continue;
            }
            next_ids.push(mapped.clone());
        }
        if next_ids.is_empty() {
            host.host_chain = None;
        } else if next_ids != chain.host_ids {
            chain.host_ids = next_ids;
            chain.extras.clear();
        }
    }
}

/// Apply imported hosts onto an existing vault host/group slice, skipping duplicates by
/// endpoint+group+local-shell merge key (unless `skip_duplicates` is `false`), retargeting
/// `host_chain.host_ids` from dropped duplicate hop IDs to existing vault host IDs, and
/// sanitizing all resulting hosts (`02d-154`).
#[derive(Debug, Clone)]
pub struct AppliedVaultHostImport {
    pub hosts: Vec<Host>,
    pub custom_groups: Vec<String>,
    pub added_count: usize,
    pub skipped_existing_count: usize,
    pub added_hosts: Vec<Host>,
    pub csv_passphrases: Vec<(String, String)>,
}

pub fn apply_vault_host_import(
    existing_hosts: &[Host],
    existing_groups: &[String],
    import_result: &VaultImportResult,
    skip_duplicates: bool,
) -> AppliedVaultHostImport {
    apply_vault_host_import_as(
        ImportFormat::Csv,
        existing_hosts,
        existing_groups,
        import_result,
        skip_duplicates,
    )
}

pub fn apply_vault_host_import_as(
    format: ImportFormat,
    existing_hosts: &[Host],
    existing_groups: &[String],
    import_result: &VaultImportResult,
    skip_duplicates: bool,
) -> AppliedVaultHostImport {
    let mut temp = import_result.clone();
    let skipped_existing_count = if skip_duplicates {
        temp.skip_existing(format, existing_hosts)
    } else {
        0
    };
    let added_hosts: Vec<Host> = temp
        .hosts
        .into_iter()
        .map(|mut host| {
            host.managed_source_id = None;
            crate::models::sanitize_host(host)
        })
        .collect();
    let added_count = added_hosts.len();

    let mut custom_groups = Vec::new();
    let mut seen_groups = HashSet::new();
    for g in existing_groups
        .iter()
        .chain(import_result.groups.iter())
        .chain(added_hosts.iter().filter_map(|h| h.group.as_ref()))
    {
        if !g.is_empty() && seen_groups.insert(g.clone()) {
            custom_groups.push(g.clone());
        }
    }

    let mut hosts: Vec<Host> = existing_hosts
        .iter()
        .cloned()
        .map(crate::models::sanitize_host)
        .collect();
    hosts.extend(added_hosts.iter().cloned());

    let csv_passphrases = temp.csv_passphrases;
    AppliedVaultHostImport {
        hosts,
        custom_groups,
        added_count,
        skipped_existing_count,
        added_hosts,
        csv_passphrases,
    }
}

pub(in crate::importers) struct ImportTarget {
    pub(in crate::importers) hostname: String,
    pub(in crate::importers) username: Option<String>,
    pub(in crate::importers) domain: Option<String>,
    pub(in crate::importers) port: Option<u16>,
    pub(in crate::importers) protocol: Option<HostProtocol>,
}

fn csv_protocol(value: &str) -> Option<HostProtocol> {
    let name = value.trim().to_ascii_lowercase();
    match name.as_str() {
        "ssh" | "ssh2" | "ssh-2" | "telnet" | "local" | "rdp" | "vnc" => Some(parse_protocol_name(&name)),
        _ => None,
    }
}

pub(in crate::importers) fn parse_import_target(raw: &str) -> Option<ImportTarget> {
    let trimmed = raw.trim();
    let quick = |input: &str| {
        let target = parse_quick_connect_input(input)?;
        Some(ImportTarget {
            hostname: target.hostname,
            username: target.username,
            domain: target.domain,
            port: target.port,
            protocol: target.protocol.map(|p| HostProtocol::BuiltIn(match p {
                QuickConnectProtocol::Rdp => BuiltInHostProtocol::Rdp,
                QuickConnectProtocol::Vnc => BuiltInHostProtocol::Vnc,
            })),
        })
    };
    if trimmed.contains("://") {
        // Desktop URIs carry domain information and VNC display numbers.
        if let Some(target) = quick(trimmed).filter(|t| t.protocol.is_some()) {
            return Some(target);
        }
        if let Ok(url) = url::Url::parse(trimmed) {
            return Some(ImportTarget {
                hostname: url.host_str()?.to_owned(),
                username: (!url.username().is_empty()).then(|| url.username().to_owned()),
                domain: None,
                port: url.port().filter(|p| *p != 0),
                protocol: csv_protocol(url.scheme()),
            });
        }
    }
    if let Some((left, suffix)) = trimmed.rsplit_once(|c: char| c == ':' || c.is_whitespace()) {
        // vaultImport accepts ssh-2 as a URI scheme / protocol column only.
        if let Some(protocol) = csv_protocol(suffix).filter(|_| !suffix.eq_ignore_ascii_case("ssh-2")) {
            if let Some(mut target) = quick(left.trim()) {
                // A protocol suffix takes only the parsed endpoint and user.
                // Domain inference from a URI belongs to the URI-only path.
                target.domain = None;
                target.protocol = Some(protocol);
                return Some(target);
            }
        }
    }
    quick(trimmed)
}

pub fn import_csv_with_existing(
    input: &str,
    existing_hosts: &[Host],
) -> Result<VaultImportResult, DomainError> {
    let parsed_rows = rows(input);
    let Some((raw_header, data)) = parsed_rows.split_first() else {
        return Err(DomainError::Import("CSV is empty.".into()));
    };
    let headers: Vec<String> = raw_header.iter().map(|s| normalize_header_key(s)).collect();

    let groups_idx = find_header_index(&headers, &["groups", "group", "folder", "path"]);
    let label_idx = find_header_index(&headers, &["label", "name"])
        .or_else(|| find_exact_header_index(&headers, &["title"]));
    let tags_idx = find_header_index(&headers, &["tags", "tag"]);
    let notes_idx =
        find_header_index(&headers, &["notes", "note", "remark", "description", "memo"]);
    let hostname_idx = find_header_index(&headers, &["hostname", "host", "server"])
        .or_else(|| find_exact_header_index(&headers, &["address", "ip"]));
    let protocol_idx = find_header_index(&headers, &["protocol", "proto", "scheme"])
        .or_else(|| find_exact_header_index(&headers, &["type"]));
    let port_idx = find_header_index(&headers, &["port"]);
    let username_idx = find_header_index(&headers, &["username", "user", "login"]);
    let key_path_idx =
        find_exact_header_index(&headers, &["keypath", "identityfile", "privatekeypath"]);
    let explicit_passphrase_idx =
        find_exact_header_index(&headers, &["passphrase", "keypassphrase"]);
    let proxy_idx = find_exact_header_index(&headers, &["proxy", "proxyserver"]);
    let proxy_jump_idx = find_exact_header_index(&headers, &["proxyjump", "jumphost"]);
    let local_shell_idx = find_exact_header_index(&headers, &["localshell"]);
    let input_compat_idx = find_exact_header_index(&headers, &["sshinputcompatibility"]);

    let passphrase_idx = if key_path_idx.is_some() {
        explicit_passphrase_idx
    } else {
        None
    };
    let exact_password_idx = find_exact_header_index(&headers, &["password", "pass", "passwd"]);
    let fuzzy_named_password_idx = find_header_index(&headers, &["password", "passwd"]);
    let fuzzy_pass_idx = raw_header.iter().position(|raw| {
        let norm = normalize_ascii_header_key(raw);
        if !norm.starts_with("pass") {
            return false;
        }
        if !norm.starts_with("passphrase") {
            return true;
        }
        let suffix = &norm["passphrase".len()..];
        key_path_idx.is_none() && matches!(suffix, "" | "optional" | "value")
    });
    let fuzzy_password_idx = fuzzy_named_password_idx.or(fuzzy_pass_idx);
    let password_idx = exact_password_idx
        .or_else(|| {
            if key_path_idx.is_none() {
                explicit_passphrase_idx
            } else {
                None
            }
        })
        .or(fuzzy_password_idx);

    let Some(host_col) = hostname_idx else {
        return Err(DomainError::Import(
            "CSV header must include a Hostname column (e.g. Hostname, Host).".into(),
        ));
    };

    let mut result = VaultImportResult::default();
    let mut requested_hops: Vec<(String, String, usize)> = Vec::new();

    struct PassphraseCandidate {
        host_id: String,
        key_path_key: String,
    }
    struct KeyPathPassphraseState {
        key_path: String,
        passphrase: String,
        conflict: bool,
    }
    let mut candidates: Vec<PassphraseCandidate> = Vec::new();
    let mut by_key_path: HashMap<String, KeyPathPassphraseState> = HashMap::new();

    for (row_num, cells) in data.iter().enumerate() {
        let csv_row = row_num + 2;
        let raw_cell = |idx: Option<usize>| -> &str {
            idx.and_then(|i| cells.get(i))
                .map(String::as_str)
                .unwrap_or("")
        };

        let cell = |idx| trim_csv_field(raw_cell(idx));
        let hostname_raw = cell(Some(host_col));
        // Electron ignores rows without a hostname silently: neither parsed nor skipped.
        if hostname_raw.is_empty() {
            continue;
        }

        result.stats.parsed += 1;
        let Some(target) = parse_import_target(hostname_raw) else {
            result.warnings.push(format!(
                "CSV row {csv_row}: invalid hostname value \"{hostname_raw}\"."
            ));
            result.stats.skipped += 1;
            continue;
        };

        let group_path = cell(groups_idx)
            .split(['/', '\\'])
            .map(trim_csv_field)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        let group = (!group_path.is_empty()).then_some(group_path);
        let label = {
            let trimmed = cell(label_idx);
            if trimmed.is_empty() {
                target.hostname.clone()
            } else {
                trimmed.to_string()
            }
        };
        let raw_proto = cell(protocol_idx).to_ascii_lowercase();
        let protocol = match raw_proto.as_str() {
            // Keep the native extended protocol names for existing GPUI exports.
            "mosh" | "et" | "serial" => parse_protocol_name(&raw_proto),
            name if name.starts_with("plugin:") => parse_protocol_name(name),
            name => csv_protocol(name).or(target.protocol).unwrap_or_default(),
        };
        let port = ssh_import::port(cell(port_idx)).or(target.port).or_else(|| {
            match protocol.as_str() {
                "ssh" | "local" => Some(22),
                "telnet" => Some(23),
                "rdp" => Some(3389),
                "vnc" => Some(5900),
                _ => None,
            }
        });
        let raw_username = {
            let u = cell(username_idx);
            if !u.is_empty() {
                u.to_string()
            } else {
                target.username.unwrap_or_default()
            }
        };
        let mut seen_tags = HashSet::new();
        let tags: Vec<String> = cell(tags_idx)
            .split([',', ';', '，'])
            .map(trim_csv_field)
            .filter(|t| !t.is_empty() && seen_tags.insert(*t))
            .map(ToString::to_string)
            .collect();
        let notes = {
            let n = cell(notes_idx);
            (!n.is_empty()).then(|| n.to_string())
        };
        let password = {
            let p = raw_cell(password_idx);
            (!p.is_empty()).then(|| p.to_string())
        };
        let key_path = {
            let raw = cell(key_path_idx);
            let decoded = decode("keypath", raw);
            let trimmed = decoded.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };

        let passphrase_raw = raw_cell(passphrase_idx);
        let decoded_passphrase = decode("passphrase", passphrase_raw);
        let valid_passphrase = if decoded_passphrase.is_empty() {
            None
        } else if crate::credentials::is_encrypted_credential_placeholder(Some(&decoded_passphrase)) {
            result.warnings.push(format!(
                "CSV row {csv_row}: Passphrase was ignored because encrypted credential values cannot be imported."
            ));
            None
        } else if key_path.is_none() {
            result.warnings.push(format!(
                "CSV row {csv_row}: Passphrase was ignored because KeyPath is empty."
            ));
            None
        } else {
            Some(decoded_passphrase)
        };

        let kind = protocol.as_str().to_string();
        let mut username = raw_username.clone();
        let mut rdp_config = None;
        let mut vnc_config = None;
        let mut telnet_port = None;
        let mut telnet_username = None;
        // Match buildVaultHostFromDraft defaults for Electron CSV protocols.
        let os_override = match kind.as_str() {
            "rdp" => Some("windows"),
            "ssh" | "vnc" | "local" | "telnet" => Some("auto"),
            _ => None,
        };
        let mut ssh_input_compatibility = os_override.map(|_| false);
        if kind == "ssh" {
            ssh_input_compatibility = Some(
                cell(input_compat_idx)
                    .to_ascii_lowercase()
                    .parse::<bool>()
                    .unwrap_or(false),
            );
        } else if kind == "telnet" {
            telnet_port = port;
            telnet_username = (!username.is_empty()).then(|| username.clone());
        } else if kind == "rdp" {
            let (split_user, split_domain) = crate::remote_desktop::split_windows_user_domain(
                Some(&raw_username),
                target.domain.as_deref(),
            );
            username = split_user;
            rdp_config = Some(RdpConfig {
                port: Some(port.unwrap_or(3389)),
                domain: (!split_domain.is_empty()).then_some(split_domain),
                ..Default::default()
            });
        } else if kind == "vnc" {
            vnc_config = Some(VncConfig {
                port: Some(port.unwrap_or(5900)),
                ..Default::default()
            });
        }

        let auth_method;
        let auth_policy_version;
        let use_ssh_agent;
        if key_path.is_some() {
            auth_method = Some(HostAuthMethod::Key);
            auth_policy_version = Some(1);
            use_ssh_agent = Some(false);
        } else if matches!(kind.as_str(), "rdp" | "vnc") && password.is_some() {
            auth_method = Some(HostAuthMethod::Password);
            auth_policy_version = Some(1);
            use_ssh_agent = None;
        } else {
            auth_method = None;
            auth_policy_version = None;
            use_ssh_agent = None;
        }

        let save_password = password.as_ref().map(|_| true);
        let identity_file_paths = key_path.as_ref().map(|kp| vec![kp.clone()]);

        let mut host = Host {
            id: Uuid::new_v4().to_string(),
            label,
            hostname: target.hostname,
            port,
            username,
            group,
            tags,
            os: if kind == "rdp" { "windows" } else { "linux" }.into(),
            os_override: os_override.map(str::to_owned),
            notes,
            password,
            save_password,
            identity_file_paths,
            auth_method,
            auth_policy_version,
            use_ssh_agent,
            protocol: Some(protocol),
            telnet_port,
            telnet_username,
            rdp_config,
            vnc_config,
            ssh_input_compatibility,
            ..Host::default()
        };

        if csv_protocol(&kind).is_some() {
            validate_session_draft(&host)?;
            if key_path.as_deref().is_some_and(|path| path.contains(['\r', '\n', '\0'])) {
                return Err(DomainError::Import(
                    "keyPath must not contain line breaks or null bytes.".into(),
                ));
            }
        }

        let proxy_raw = decode("proxy", cell(proxy_idx));
        if !proxy_raw.is_empty() && apply_proxy_string(&mut host, &proxy_raw).is_err() {
            result.warnings.push(format!(
                "CSV row {csv_row}: Proxy was ignored because it is not a valid http://, socks5://, or command:// value."
            ));
        }

        let local_raw = cell(local_shell_idx);
        if !local_raw.is_empty() {
            match LocalSpec::decode(local_raw) {
                Some(spec) if kind == "local" => spec.apply(&mut host),
                Some(_) => {}
                None => result.warnings.push(format!(
                    "CSV row {csv_row}: LocalShell was ignored because it is not a valid encoded local-shell value."
                )),
            }
        }

        // The resolver decodes this marker once. A nested prefix is literal text.
        let jump = cell(proxy_jump_idx).to_owned();
        if !jump.is_empty() && !jump.eq_ignore_ascii_case("none") {
            requested_hops.push((host.id.clone(), jump, csv_row));
        }

        if let (Some(kp), Some(pass)) = (key_path, valid_passphrase) {
            let key_path_key = normalize_key_path_key(&kp);
            match by_key_path.get_mut(&key_path_key) {
                None => {
                    by_key_path.insert(
                        key_path_key.clone(),
                        KeyPathPassphraseState {
                            key_path: kp.clone(),
                            passphrase: pass.clone(),
                            conflict: false,
                        },
                    );
                }
                Some(state) => {
                    if state.passphrase != pass && !state.conflict {
                        state.conflict = true;
                        result.warnings.push(format!(
                            "CSV: Conflicting passphrases for KeyPath \"{kp}\"; no passphrase was saved for that path."
                        ));
                    }
                }
            }
            candidates.push(PassphraseCandidate {
                host_id: host.id.clone(),
                key_path_key,
            });
        }

        result.hosts.push(host);
    }

    // Deduplicate same-endpoint hosts within the CSV before resolving jump chains,
    // and track dropped->retained host ID remaps so candidates stay attached.
    let mut original_id_to_retained: HashMap<String, String> = HashMap::new();
    {
        let snapshot_ids: Vec<(String, String)> = result
            .hosts
            .iter()
            .map(|h| (h.id.clone(), host_merge_identity_key(h)))
            .collect();
        result.stats.duplicates += result.dedupe_source_hosts();
        let retained_by_merge_key: HashMap<String, String> = result
            .hosts
            .iter()
            .map(|h| (host_merge_identity_key(h), h.id.clone()))
            .collect();
        for (orig_id, mkey) in snapshot_ids {
            if let Some(retained_id) = retained_by_merge_key.get(&mkey) {
                original_id_to_retained.insert(orig_id, retained_id.clone());
            }
        }
    }

    resolve_hops_with_existing(
        &mut result.hosts,
        &requested_hops,
        &mut result.warnings,
        existing_hosts,
    );

    let mut seen_passphrases: HashSet<(String, String)> = HashSet::new();
    for host in &result.hosts {
        let Some(selected_path) = host
            .identity_file_paths
            .as_ref()
            .and_then(|paths| paths.iter().find(|p| !p.trim().is_empty()))
            .map(|s| s.trim())
        else {
            continue;
        };
        let selected_key = normalize_key_path_key(selected_path);
        let Some(state) = by_key_path.get(&selected_key) else {
            continue;
        };
        if state.conflict {
            continue;
        }
        let has_matching_candidate = candidates.iter().any(|c| {
            original_id_to_retained
                .get(&c.host_id)
                .map(String::as_str)
                == Some(host.id.as_str())
                && c.key_path_key == selected_key
        });
        if has_matching_candidate
            && seen_passphrases.insert((state.key_path.clone(), state.passphrase.clone()))
        {
            result
                .csv_passphrases
                .push((state.key_path.clone(), state.passphrase.clone()));
        }
    }

    let mut groups_seen = HashSet::new();
    for host in &result.hosts {
        if let Some(ref g) = host.group {
            if !g.is_empty() && groups_seen.insert(g.clone()) {
                result.groups.push(g.clone());
            }
        }
    }

    // Inline hops add hosts but do not count as parsed CSV rows.
    result.stats.imported = result.hosts.len();
    Ok(result)
}

pub(crate) fn host_merge_identity_key(host: &Host) -> String {
    let protocol = host
        .protocol
        .as_ref()
        .map(HostProtocol::as_str)
        .unwrap_or("ssh")
        .to_lowercase();
    let group = crate::host_tree::normalize_group_path(
        &host.group.as_deref().unwrap_or("").replace('\\', "/"),
    );
    let port_str = if protocol == "local" {
        host.port.unwrap_or(22).to_string()
    } else {
        host.port.map(|p| p.to_string()).unwrap_or_default()
    };
    let base = format!(
        "{}|{}|{}|{}|{}",
        protocol,
        host.hostname.to_lowercase(),
        port_str,
        host.username.to_lowercase(),
        group
    );
    if protocol != "local" {
        return base;
    }
    let args_json = host
        .local_shell_args
        .as_ref()
        .map(|a| serde_json::to_string(a).unwrap_or_default())
        .unwrap_or_default();
    format!(
        "{base}|{}|{}|{}|{}|{}",
        host.os,
        host.local_shell.as_deref().unwrap_or(""),
        host.local_shell_name.as_deref().unwrap_or(""),
        args_json,
        host.local_start_dir.as_deref().unwrap_or(""),
    )
}

