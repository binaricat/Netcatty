use super::*;

pub(super) const HEADER: &str = "Groups,Label,Tags,Notes,Hostname/IP,Protocol,Port,Username,Password,KeyPath,Passphrase,Proxy,ProxyJump,LocalShell,SshInputCompatibility";

/// Electron's import template has no BOM and omits unused trailing example columns.
pub fn get_vault_csv_template(include_example_rows: bool) -> String {
    let mut text = format!("{HEADER}\r\n");
    if include_example_rows {
        text.push_str(concat!(
            "Project/Dev,Web Server (dev),\"dev,web\",Dev web tier,192.168.1.10,ssh,22,root,,~/.ssh/id_ed25519,,socks5://127.0.0.1:1080\r\n",
            "Project/Prod,Web Server (prod),\"prod,web\",Production,server-a.example.com,ssh,22,ubuntu,,,\r\n",
            "Database,DB,\"db,mysql\",MySQL primary,db.example.com,ssh,4567,admin,,,\r\n",
        ));
    }
    text
}

pub(super) fn formula(s: &str) -> bool {
    s.starts_with(['=', '+', '-', '@', '\t', '\r'])
}
pub(super) fn uri(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(out, "%{byte:02X}").unwrap();
        }
    }
    out
}
pub(super) fn marked(field: &str, value: &str) -> String {
    let marker = format!("__netcatty_csv_{field}_v1__:");
    if formula(value) || value.starts_with(&marker) {
        format!("{marker}{}", uri(value))
    } else {
        value.to_owned()
    }
}
pub(in crate::importers) fn decode(field: &str, value: &str) -> String {
    let Some(encoded) = value.strip_prefix(&format!("__netcatty_csv_{field}_v1__:")) else {
        return value.to_owned();
    };
    decode_uri_component(encoded).unwrap_or_else(|| value.to_owned())
}

pub(super) fn with_brackets(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}
pub(super) fn safe_hop(target: &Host) -> Option<String> {
    if !crate::protocol::can_serve_as_ssh_jump_host(target.protocol.as_ref()) {
        return None;
    }
    let raw = trim_csv_field(&target.hostname);
    let hostname = raw.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(raw);
    let user = trim_csv_field(&target.username);
    if hostname.is_empty()
        || [hostname, user]
            .iter()
            .any(|s| s.chars().any(|c| csv_whitespace(c) || ",#@".contains(c)))
    {
        return None;
    }
    let port = target.port.unwrap_or(22);
    if port == 0 {
        return None;
    }
    let mut hop = if hostname.contains(':') { format!("[{hostname}]") } else { hostname.to_owned() };
    if !user.is_empty() {
        hop = format!("{user}@{hop}");
    }
    if port != 22 {
        hop.push_str(&format!(":{port}"));
    }
    Some(hop)
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LocalSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    shell: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shell_args: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shell_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shell_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    os: Option<String>,
}

impl LocalSpec {
    // csvCredentialFields.ts validates fields independently. A bad optional icon
    // or argument list must not erase the shell used to distinguish local hosts.
    pub(super) fn decode(raw: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(&decode("localshell", raw.trim())).ok()?;
        let fields = value.as_object()?;
        let non_blank = |value: &serde_json::Value| {
            value.as_str().filter(|s| !s.trim().is_empty()).map(str::to_owned)
        };
        let text = |key: &str| fields.get(key).and_then(non_blank);
        let spec = Self {
            shell: text("shell"),
            shell_args: fields.get("shellArgs")
                .and_then(serde_json::Value::as_array)
                .filter(|args| !args.is_empty())
                .and_then(|args| args.iter().map(non_blank).collect()),
            shell_name: text("shellName"),
            shell_icon: text("shellIcon"),
            start_dir: text("startDir"),
            os: text("os").filter(|os| matches!(os.as_str(), "linux" | "windows" | "macos")),
        };
        (spec.shell.is_some()
            || spec.shell_args.is_some()
            || spec.shell_name.is_some()
            || spec.shell_icon.is_some()
            || spec.start_dir.is_some()
            || spec.os.is_some()).then_some(spec)
    }

    pub(super) fn apply(self, host: &mut Host) {
        host.local_shell = self.shell;
        host.local_shell_args = self.shell_args;
        host.local_shell_name = self.shell_name;
        host.local_shell_icon = self.shell_icon;
        host.local_start_dir = self.start_dir;
        if let Some(os) = self.os {
            host.os = os;
        }
    }
}

pub(super) fn format_proxy(proxy: &ProxyConfig, identities: &[Identity], unreadable: &mut usize) -> String {
    let identity = proxy
        .identity_id
        .as_ref()
        .and_then(|id| identities.iter().find(|i| &i.id == id));
    let (username, password) = if proxy
        .identity_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
    {
        (
            identity.map(|i| i.username.as_str()),
            identity.and_then(|i| i.password.as_deref()),
        )
    } else {
        (proxy.username.as_deref(), proxy.password.as_deref())
    };
    let username = trim_csv_field(username.unwrap_or(""));
    let password = if crate::credentials::is_encrypted_credential_placeholder(password) {
        if !username.is_empty() {
            *unreadable += 1;
        }
        None
    } else {
        password
    };
    if matches!(proxy.kind, ProxyType::Command) {
        return format!("command://{}", proxy.command.as_deref().unwrap_or(""));
    }
    let mut auth = String::new();
    if !username.is_empty() {
        auth = uri(username);
        if let Some(p) = password.filter(|p| !p.is_empty()) {
            auth.push(':');
            auth.push_str(&uri(p));
        }
        auth.push('@');
    }
    let scheme = if matches!(proxy.kind, ProxyType::Socks5) {
        "socks5"
    } else {
        "http"
    };
    format!(
        "{scheme}://{auth}{}:{}",
        with_brackets(trim_csv_field(&proxy.host)),
        proxy.port
    )
}
pub fn export_csv(
    hosts: &[Host],
    groups: &[GroupConfig],
    keys: &[SshKey],
    profiles: &[ProxyProfile],
    identities: &[Identity],
    path_passphrases: &BTreeMap<String, String>,
) -> String {
    export_csv_with_stats(hosts, groups, keys, profiles, identities, path_passphrases).text
}

/// Resolve the same reference and path for credential collection and CSV output.
pub fn csv_key_path<'a>(h: &'a Host, keys: &'a [SshKey]) -> (Option<&'a SshKey>, &'a str) {
    let key = h.identity_file_id.as_ref().filter(|id| !id.is_empty()).and_then(|id| {
        keys.iter()
            .find(|k| &k.id == id && k.source == KeySource::Reference)
    });
    let key_path = key
        .and_then(|k| k.file_path.as_deref())
        .into_iter()
        .chain(h.identity_file_paths.iter().flatten().map(String::as_str))
        .map(trim_csv_field)
        .find(|path| !path.is_empty())
        .unwrap_or("");
    (key, key_path)
}

pub fn export_csv_with_stats(
    hosts: &[Host],
    groups: &[GroupConfig],
    keys: &[SshKey],
    profiles: &[ProxyProfile],
    identities: &[Identity],
    path_passphrases: &BTreeMap<String, String>,
) -> HostExport {
    let mut report = HostExport::default();
    let mut out = format!("\u{feff}{HEADER}\r\n");
    for h in hosts {
        let protocol = h
            .protocol
            .as_ref()
            .map(HostProtocol::as_str)
            .unwrap_or("ssh");
        if protocol == "serial" || h.protocol.as_ref().is_some_and(HostProtocol::is_plugin) {
            continue;
        }
        report.exported += 1;
        let effective = crate::host_tree::resolve_effective_host(h, groups, None);
        let proxy = match effective.effective_proxy {
            Some(ProxySelection::Inline(ref p)) => Some(p),
            Some(ProxySelection::Profile(ref id)) => {
                profiles.iter().find(|p| &p.id == id).map(|p| &p.config)
            }
            _ => None,
        };
        let proxy_text = if effective.host.direct_proxy == Some(true) {
            "direct".into()
        } else if proxy.is_some_and(|p| p.kind == ProxyType::OpenVpn) {
            // A VPN file and credentials are device-local. Keep the saved
            // reference so importing without the profile cannot dial directly.
            match &effective.effective_proxy {
                Some(ProxySelection::Profile(id)) => format!("openvpn://{}", uri(id)),
                _ => "openvpn://unavailable".into(),
            }
        } else {
            proxy
                .map(|p| format_proxy(p, identities, &mut report.unreadable_proxy_credentials))
                .unwrap_or_default()
        };
        let jumps = effective
            .host
            .host_chain
            .as_ref()
            .and_then(|c| {
                c.host_ids
                    .iter()
                    .map(|id| hosts.iter().find(|h| &h.id == id).and_then(safe_hop))
                    .collect::<Option<Vec<_>>>()
            })
            .unwrap_or_default()
            .join(",");
        let port = match protocol {
            "telnet" => h.telnet_port.or(h.port).unwrap_or(23),
            "rdp" => h
                .rdp_config
                .as_ref()
                .and_then(|r| r.port)
                .or(h.port)
                .unwrap_or(3389),
            "vnc" => h
                .vnc_config
                .as_ref()
                .and_then(|r| r.port)
                .or(h.port)
                .unwrap_or(5900),
            _ => h.port.unwrap_or(22),
        };
        let mut user = h.username.clone();
        if protocol == "telnet" {
            if let Some(name) = &h.telnet_username {
                user = name.clone();
            }
        }
        if protocol == "rdp" && !user.is_empty() && !user.contains('\\') {
            if let Some(domain) = h
                .rdp_config
                .as_ref()
                .and_then(|r| r.domain.as_deref())
                .map(trim_csv_field)
                .filter(|s| !s.is_empty())
            {
                user = format!("{domain}\\{user}");
            }
        }
        let (key, key_path) = csv_key_path(h, keys);
        let remembered = || path_passphrases.get(key_path).map(String::as_str)
            .filter(|p| !crate::credentials::is_encrypted_credential_placeholder(Some(p)));
        let pass = if key_path.is_empty() {
            None
        } else if h.identity_file_id.as_ref().is_some_and(|id| !id.is_empty()) {
            key.filter(|k| k.save_passphrase != Some(false))
                .and_then(|k| {
                    let own = k.passphrase.as_deref().filter(|s| {
                        !s.is_empty()
                            && !crate::credentials::is_encrypted_credential_placeholder(Some(s))
                    });
                    own.or_else(|| {
                        (k.save_passphrase == Some(true))
                            .then(|| remembered())
                            .flatten()
                    })
                })
        } else {
            remembered()
        }
        .unwrap_or("");
        let shell = if protocol == "local" {
            let valid = |s: &Option<String>| s.clone().filter(|v| !v.is_empty());
            let spec = LocalSpec {
                shell: valid(&h.local_shell),
                shell_args: h.local_shell_args.clone().filter(|a| !a.is_empty()),
                shell_name: valid(&h.local_shell_name),
                shell_icon: valid(&h.local_shell_icon),
                start_dir: valid(&h.local_start_dir),
                os: matches!(h.os.as_str(), "macos" | "windows").then(|| h.os.clone()),
            };
            let encoded = serde_json::to_string(&spec).expect("string-only local shell settings");
            if encoded == "{}" {
                String::new()
            } else {
                encoded
            }
        } else {
            String::new()
        };
        let compat = if protocol == "ssh" {
            h.ssh_input_compatibility
                .unwrap_or(true)
                .to_string()
        } else {
            String::new()
        };
        let fields = [
            h.group.clone().unwrap_or_default(),
            h.label.clone(),
            h.tags.join(","),
            h.notes.clone().unwrap_or_default(),
            with_brackets(&h.hostname),
            protocol.into(),
            port.to_string(),
            user,
            h.password.clone().unwrap_or_default(),
            marked("keypath", key_path),
            marked("passphrase", pass),
            marked("proxy", &proxy_text),
            marked("proxyjump", &jumps),
            shell,
            compat,
        ];
        out.push_str(
            &fields
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    if !(8..=12).contains(&i) && formula(s) {
                        csv_escape(&format!("'{s}"))
                    } else {
                        csv_escape(s)
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    report.text = out;
    report.skipped = hosts.len() - report.exported;
    report
}

// Electron trims pasted CSV fields with String.trim(), including embedded
// file signatures at cell boundaries. Credentials must bypass this step.
pub(super) fn trim_csv_field(value: &str) -> &str {
    value.trim_matches(csv_whitespace)
}

fn csv_whitespace(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

pub(in crate::importers) fn rows(raw: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = raw.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\r' | '\n' if !quoted => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    row.push(field);
    rows.push(row);
    rows.retain(|r| r.iter().any(|s| !trim_csv_field(s).is_empty()));
    rows
}

pub(super) fn normalize_header_key(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(super) fn normalize_ascii_header_key(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub(super) fn find_header_index(headers: &[String], candidates: &[&str]) -> Option<usize> {
    for cand in candidates {
        if let Some(idx) = headers
            .iter()
            .position(|h| h == cand || h.starts_with(cand))
        {
            return Some(idx);
        }
    }
    None
}

pub(super) fn find_exact_header_index(headers: &[String], candidates: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|h| candidates.iter().any(|cand| h == cand))
}

pub(super) fn csv_jump_matches(hop: &Host, candidate: &Host, by_label: bool) -> bool {
    if !crate::protocol::can_serve_as_ssh_jump_host(candidate.protocol.as_ref()) {
        return false;
    }
    let name = if by_label { &candidate.label } else { &candidate.hostname };
    let port = |p: Option<u16>| p.filter(|n| *n > 0).unwrap_or(22);
    name.trim().to_lowercase() == hop.hostname.to_lowercase()
        && port(candidate.port) == port(hop.port)
        && (hop.username.is_empty() || candidate.username.trim().to_lowercase() == hop.username.to_lowercase())
}

pub(super) fn pick_csv_jump_candidate<'a>(matches: &[&'a Host], group: Option<&str>) -> &'a Host {
    let target_group = group.unwrap_or("");
    matches
        .iter()
        .copied()
        .find(|cand| cand.group.as_deref().unwrap_or("") == target_group)
        .unwrap_or(matches[0])
}

#[allow(dead_code)]
pub(in crate::importers) fn apply_fields(h: &mut Host, get: impl Fn(&[&str]) -> String) {
    let not_blank = |s: String| (!s.trim().is_empty()).then_some(s);
    h.notes = not_blank(
        get(&["notes", "note", "remark", "description", "memo"])
            .trim()
            .into(),
    );
    h.password = Some(get(&["password", "pass"])).filter(|p| !p.is_empty());
    if h.password.is_some() {
        h.save_password = Some(true);
    }
    let key = decode(
        "keypath",
        get(&["keypath", "identityfile", "privatekeypath"]).trim(),
    );
    if !key.is_empty() {
        h.identity_file_paths = Some(vec![key]);
    }
    let kind = h
        .protocol
        .as_ref()
        .map(HostProtocol::as_str)
        .unwrap_or("ssh");
    if kind == "ssh" {
        h.ssh_input_compatibility = Some(
            get(&["sshinputcompatibility"])
                .trim()
                .to_ascii_lowercase()
                .parse::<bool>()
                .unwrap_or(false),
        );
    }
    if kind == "telnet" {
        h.telnet_port = h.port;
        h.telnet_username = not_blank(h.username.clone());
    }
    if kind == "rdp" {
        let split = h
            .username
            .split_once('\\')
            .map(|(d, u)| (d.to_owned(), u.to_owned()));
        let mut cfg = RdpConfig {
            port: Some(h.port.unwrap_or(3389)),
            ..Default::default()
        };
        if let Some((domain, user)) = split {
            cfg.domain = Some(domain);
            h.username = user;
        }
        h.rdp_config = Some(cfg);
    }
    if kind == "vnc" {
        h.vnc_config = Some(VncConfig {
            port: Some(h.port.unwrap_or(5900)),
            ..Default::default()
        });
    }
    if kind == "local" {
        if let Some(spec) = LocalSpec::decode(&get(&["localshell"])) {
            spec.apply(h);
        }
    }
    let value = decode("proxy", get(&["proxy"]).trim());
    let _ = apply_proxy_string(h, &value);
}

pub(super) fn apply_proxy_string(h: &mut Host, value: &str) -> Result<(), ()> {
    if value.is_empty() {
        return Ok(());
    }
    if value == "direct" {
        h.direct_proxy = Some(true);
        return Ok(());
    }
    let (scheme, rest) = value.split_once("://").ok_or(())?;
    let mut proxy = ProxyConfig {
        kind: ProxyType::Command,
        host: String::new(),
        port: 0,
        command: None,
        username: None,
        password: None,
        identity_id: None,
        extras: Default::default(),
    };
    if scheme.eq_ignore_ascii_case("openvpn") {
        h.proxy_profile_id = Some(decode_uri_component(rest).filter(|id| !id.is_empty()).ok_or(())?);
        return Ok(());
    }
    if scheme.eq_ignore_ascii_case("command") {
        if rest.trim().is_empty() {
            return Err(());
        }
        proxy.command = Some(rest.trim().to_owned());
    } else {
        proxy.kind = if scheme.eq_ignore_ascii_case("socks5") {
            ProxyType::Socks5
        } else if scheme.eq_ignore_ascii_case("http") {
            ProxyType::Http
        } else {
            return Err(());
        };
        if rest.contains(['/', '?', '#', '\0']) || rest.contains(char::is_whitespace) {
            return Err(());
        }
        let endpoint = if let Some((auth, endpoint)) = rest.split_once('@') {
            let (name, pass) = auth.split_once(':').unwrap_or((auth, ""));
            if name.is_empty() || endpoint.contains('@') {
                return Err(());
            }
            // decodeURIComponent leaves the entire component intact on malformed input.
            let decode_part = |s: &str| decode_uri_component(s).unwrap_or_else(|| s.to_owned());
            proxy.username = Some(decode_part(name));
            proxy.password = (!pass.is_empty()).then(|| decode_part(pass));
            endpoint
        } else {
            rest
        };
        let (host, port) = endpoint.rsplit_once(':').ok_or(())?;
        let host = if let Some(inner) = host.strip_prefix('[') {
            inner.strip_suffix(']').ok_or(())?
        } else if host.contains(':') {
            return Err(());
        } else {
            host
        };
        if host.is_empty() || host.contains(['[', ']']) || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        proxy.host = host.to_owned();
        proxy.port = port.parse::<u16>().ok().filter(|port| *port > 0).ok_or(())?;
    }
    h.proxy_config = Some(proxy);
    Ok(())
}

pub(super) fn participates_in_cycle(host_id: &str, all_hosts: &[Host], visited: &mut HashSet<String>) -> bool {
    if !visited.insert(host_id.to_string()) {
        return true;
    }
    if let Some(current) = all_hosts.iter().find(|item| item.id == host_id) {
        if let Some(chain) = &current.host_chain {
            for chain_id in &chain.host_ids {
                if !all_hosts.iter().any(|item| &item.id == chain_id) {
                    continue;
                }
                if participates_in_cycle(chain_id, all_hosts, visited) {
                    return true;
                }
            }
        }
    }
    visited.remove(host_id);
    false
}

