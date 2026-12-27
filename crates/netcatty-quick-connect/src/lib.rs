#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickConnectProtocol {
    Rdp,
    Vnc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectTarget {
    pub hostname: String,
    pub username: Option<String>,
    pub port: Option<u16>,
    pub protocol: Option<QuickConnectProtocol>,
    pub domain: Option<String>,
    pub is_jump_server_login: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectParseResult {
    pub target: Option<QuickConnectTarget>,
    pub warnings: Vec<String>,
}

// Pasted commands may carry a byte-order mark. JavaScript trim() and
// /\s/ include it but exclude NEXT LINE, unlike Rust's White_Space.
fn is_js_whitespace(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

fn is_bare_ipv6(s: &str) -> bool {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
        return false;
    }
    if s.contains("::") {
        return true;
    }
    s.bytes().filter(|&b| b == b':').count() == 7
}

fn is_valid_ipv4_syntax(s: &str) -> bool {
    let mut parts = s.split('.');
    let mut count = 0usize;
    for part in &mut parts {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    count == 4
}

fn is_valid_ipv6_syntax(s: &str) -> bool {
    let inner = s
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(s);
    !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')
}

fn is_valid_domain_syntax(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    for label in s.split('.') {
        if label.is_empty() {
            return false;
        }
        let bytes = label.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
            return false;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            return false;
        }
    }
    true
}

fn is_valid_host_token(s: &str) -> bool {
    is_valid_ipv4_syntax(s) || is_valid_ipv6_syntax(s) || is_valid_domain_syntax(s)
}

fn parse_direct_target(input: &str) -> Option<QuickConnectTarget> {
    let trimmed = input.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return None;
    }
    let (username, host_port) = match trimmed.find('@') {
        Some(at_idx) => {
            let user = &trimmed[..at_idx];
            let rest = &trimmed[at_idx + 1..];
            if user.is_empty() || rest.contains('@') {
                return None;
            }
            (Some(user), rest)
        }
        None => (None, trimmed),
    };

    if host_port.is_empty() || host_port.contains(is_js_whitespace) {
        return None;
    }

    let (hostname, port_str): (&str, Option<&str>) = if host_port.starts_with('[') {
        let close = host_port.find(']')?;
        let host = &host_port[..=close];
        let rest = &host_port[close + 1..];
        if rest.is_empty() {
            (host, None)
        } else if let Some(p) = rest.strip_prefix(':') {
            (host, Some(p))
        } else {
            return None;
        }
    } else if is_bare_ipv6(host_port) {
        return Some(QuickConnectTarget {
            hostname: host_port.to_string(),
            username: username.map(String::from),
            port: None,
            protocol: None,
            domain: None,
            is_jump_server_login: false,
        });
    } else if let Some(colon_idx) = host_port.find(':') {
        if host_port[colon_idx + 1..].contains(':') {
            return None;
        }
        (&host_port[..colon_idx], Some(&host_port[colon_idx + 1..]))
    } else {
        (host_port, None)
    };

    if !is_valid_host_token(hostname) {
        return None;
    }
    let port = match port_str {
        Some(ps) => {
            if ps.is_empty() || !ps.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let parsed = ps.parse::<u32>().ok()?;
            if !(1..=65535).contains(&parsed) {
                return None;
            }
            Some(parsed as u16)
        }
        None => None,
    };

    let clean_host = hostname
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(hostname);
    Some(QuickConnectTarget {
        hostname: clean_host.to_string(),
        username: username.map(String::from),
        port,
        protocol: None,
        domain: None,
        is_jump_server_login: false,
    })
}

fn parse_username_from_host_token(input: &str) -> Option<String> {
    let trimmed = input.trim_matches(is_js_whitespace);
    let segments: Vec<&str> = trimmed.split('@').collect();
    if segments.len() < 2 || segments.len() > 4 || segments.last().is_none_or(|s| s.is_empty()) {
        return None;
    }
    let user_segments = &segments[..segments.len() - 1];
    if user_segments
        .iter()
        .all(|seg| !seg.is_empty() && !seg.contains(is_js_whitespace))
    {
        Some(user_segments.join("@"))
    } else {
        None
    }
}

fn parse_jump_server_target(input: &str) -> Option<QuickConnectTarget> {
    let trimmed = input.trim_matches(is_js_whitespace);
    let at_count = trimmed.bytes().filter(|&b| b == b'@').count();
    if !(2..=3).contains(&at_count) {
        return None;
    }
    let last_at = trimmed.rfind('@')?;
    let host_part = &trimmed[last_at + 1..];
    let host = parse_direct_target(host_part)?;
    let username = parse_username_from_host_token(trimmed)?;
    Some(QuickConnectTarget {
        hostname: host.hostname,
        username: Some(username),
        port: host.port,
        protocol: None,
        domain: None,
        is_jump_server_login: true,
    })
}

fn parse_target_with_composite_user(input: &str) -> Option<QuickConnectTarget> {
    parse_jump_server_target(input).or_else(|| parse_direct_target(input))
}

fn is_ssh_arg_option(token: &str) -> bool {
    matches!(
        token,
        "-b" | "-c"
            | "-D"
            | "-E"
            | "-F"
            | "-i"
            | "-I"
            | "-J"
            | "-L"
            | "-m"
            | "-O"
            | "-P"
            | "-R"
            | "-S"
            | "-W"
            | "-w"
    )
}

fn parse_ssh_option(raw: &str, next_token: Option<&str>) -> Option<(String, String, bool)> {
    let trimmed = raw.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return None;
    }
    if let Some((k, v)) = trimmed.split_once('=') {
        let key = k.trim_matches(is_js_whitespace);
        let val = v.trim_matches(is_js_whitespace);
        if !key.is_empty() && !val.is_empty() {
            return Some((key.to_string(), val.to_string(), false));
        }
    }
    if let Some(next) = next_token {
        if !next.starts_with('-') {
            return Some((trimmed.to_string(), next.to_string(), true));
        }
    }
    None
}

// Electron uses parseInt(..., 10) for -p and -o Port only. Missing digits
// invalidate the entire command. Keep out-of-range numbers as zero until
// option precedence is resolved, since a later -p may replace them.
fn ssh_command_port(raw: &str) -> Option<u16> {
    let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    Some(if raw.starts_with('-') {
        0
    } else {
        unsigned[..digits].parse().unwrap_or(0)
    })
}

fn parse_ssh_command(input: &str) -> Option<QuickConnectParseResult> {
    let trimmed = input.trim_matches(is_js_whitespace);
    let mut tokens = trimmed.split(is_js_whitespace).filter(|s| !s.is_empty());
    let first = tokens.next()?;
    if !first.eq_ignore_ascii_case("ssh") {
        return None;
    }
    let rest: Vec<&str> = tokens.collect();
    if rest.is_empty() {
        return None;
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut username: Option<String> = None;
    let mut option_username: Option<String> = None;
    let mut port = None;
    let mut option_port = None;
    let mut option_hostname: Option<String> = None;
    let mut host_token: Option<&str> = None;

    let mut i = 0usize;
    while i < rest.len() {
        let token = rest[i];
        if token == "-p" {
            if let Some(value) = rest.get(i + 1) {
                port = Some(ssh_command_port(value)?);
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(raw_val) = token.strip_prefix("-p") {
            if !raw_val.is_empty() {
                let value = raw_val.strip_prefix('=').unwrap_or(raw_val);
                if !value.is_empty() {
                    port = Some(ssh_command_port(value)?);
                }
                i += 1;
                continue;
            }
        }
        if token == "-l" {
            if let Some(value) = rest.get(i + 1) {
                username = Some((*value).to_string());
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(raw_val) = token.strip_prefix("-l") {
            if !raw_val.is_empty() {
                let value = raw_val.strip_prefix('=').unwrap_or(raw_val);
                if !value.is_empty() {
                    username = Some(value.to_string());
                }
                i += 1;
                continue;
            }
        }
        if token == "-o" {
            if let Some(opt_tok) = rest.get(i + 1) {
                let next_tok = rest.get(i + 2).copied();
                if let Some((key, val, consumed_next)) = parse_ssh_option(opt_tok, next_tok) {
                    let key_lower = key.to_ascii_lowercase();
                    if key_lower == "port" {
                        option_port = Some(ssh_command_port(&val)?);
                    } else if key_lower == "user" {
                        option_username = Some(val);
                    } else if key_lower == "hostname" {
                        option_hostname = Some(val);
                    } else {
                        warnings.push(format!("-o {key}"));
                    }
                    i += if consumed_next { 3 } else { 2 };
                    continue;
                }
                warnings.push("-o".to_string());
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(opt_rest) = token.strip_prefix("-o") {
            if !opt_rest.is_empty() {
                let next_tok = rest.get(i + 1).copied();
                if let Some((key, val, consumed_next)) = parse_ssh_option(opt_rest, next_tok) {
                    let key_lower = key.to_ascii_lowercase();
                    if key_lower == "port" {
                        option_port = Some(ssh_command_port(&val)?);
                    } else if key_lower == "user" {
                        option_username = Some(val);
                    } else if key_lower == "hostname" {
                        option_hostname = Some(val);
                    } else {
                        warnings.push(format!("-o {key}"));
                    }
                    i += if consumed_next { 2 } else { 1 };
                    continue;
                }
                // Electron also reports the original attached token when
                // its value is missing. Fall through to the generic warning.
                warnings.push("-o".to_string());
            }
        }
        if is_ssh_arg_option(token) {
            warnings.push(token.to_string());
            i += if rest.get(i + 1).is_some() { 2 } else { 1 };
            continue;
        }
        if token.starts_with('-') {
            warnings.push(token.to_string());
            i += 1;
            continue;
        }
        if host_token.is_none() {
            host_token = Some(token);
        } else {
            warnings.push(token.to_string());
        }
        i += 1;
    }

    let host_tok = host_token?;
    let host_tok_target = parse_target_with_composite_user(host_tok);
    let at_count = host_tok.bytes().filter(|&b| b == b'@').count();
    let has_composite_host_tok =
        (2..=3).contains(&at_count) && parse_username_from_host_token(host_tok).is_some();

    let base = if let Some(ref opt_host) = option_hostname {
        let override_target = parse_direct_target(opt_host)?;
        QuickConnectTarget {
            hostname: override_target.hostname,
            username: host_tok_target
                .as_ref()
                .and_then(|t| t.username.clone())
                .or_else(|| parse_username_from_host_token(host_tok))
                .or(override_target.username),
            port: override_target.port,
            protocol: None,
            domain: None,
            is_jump_server_login: has_composite_host_tok,
        }
    } else {
        host_tok_target?
    };

    let resolved_port = port.or(option_port).or(base.port);
    if resolved_port == Some(0) {
        return None;
    }

    let has_explicit_user = option_username.is_some() || username.is_some();
    let resolved_user = option_username.or(username).or(base.username);
    let mut deduped_warnings = Vec::new();
    for w in warnings {
        if !deduped_warnings.contains(&w) {
            deduped_warnings.push(w);
        }
    }

    Some(QuickConnectParseResult {
        target: Some(QuickConnectTarget {
            hostname: base.hostname,
            username: resolved_user,
            port: resolved_port,
            protocol: None,
            domain: None,
            is_jump_server_login: base.is_jump_server_login && !has_explicit_user,
        }),
        warnings: deduped_warnings,
    })
}

fn percent_decode_safe(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            // Electron catches decodeURIComponent errors for the whole login.
            // Partial decoding can introduce a spurious Windows domain separator.
            let Some(pair) = raw.get(i + 1..i + 3) else {
                return raw.to_owned();
            };
            if !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
                return raw.to_owned();
            }
            out.push(u8::from_str_radix(pair, 16).expect("two ASCII hex digits"));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

fn split_windows_user_domain(raw: &str) -> (Option<String>, Option<String>) {
    let trimmed = raw.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return (None, None);
    }
    if let Some((dom, user)) = trimmed.split_once('\\') {
        let d = dom.trim_matches(is_js_whitespace);
        let u = user.trim_matches(is_js_whitespace);
        return (
            (!d.is_empty()).then(|| d.to_string()),
            (!u.is_empty()).then(|| u.to_string()),
        );
    }
    (None, Some(trimmed.to_string()))
}

pub const DEFAULT_VNC_PORT: u16 = 5900;

/// Official `parseVncPortOrDisplay` (`domain/remoteDesktop.ts:469-492`).
pub fn parse_vnc_port_or_display(input: &str) -> Option<u16> {
    let trimmed = input.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix(':') {
        if rest.is_empty() || rest.len() > 2 || !rest.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let disp: u16 = rest.parse().ok()?;
        return (disp <= 99).then_some(DEFAULT_VNC_PORT + disp);
    }
    if trimmed.len() > 5 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let parsed: u32 = trimmed.parse().ok()?;
    if parsed > 65535 {
        return None;
    }
    let port = if parsed <= 99 {
        DEFAULT_VNC_PORT + parsed as u16
    } else {
        parsed as u16
    };
    Some(port)
}

fn parse_remote_desktop_uri(input: &str) -> Option<QuickConnectTarget> {
    let lower_prefix = input.get(..6)?;
    let (protocol, rest) = if lower_prefix.eq_ignore_ascii_case("rdp://") {
        (QuickConnectProtocol::Rdp, &input[6..])
    } else if lower_prefix.eq_ignore_ascii_case("vnc://") {
        (QuickConnectProtocol::Vnc, &input[6..])
    } else {
        return None;
    };

    // Electron's (.+) URI capture excludes JS line terminators before
    // trimming the authority or removing trailing slashes.
    if rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let authority = rest.trim_end_matches('/').trim_matches(is_js_whitespace);
    if authority.is_empty() || authority.contains(is_js_whitespace) {
        return None;
    }
    let (raw_user_info, host_port) = match authority.rfind('@') {
        Some(idx) => (Some(&authority[..idx]), &authority[idx + 1..]),
        None => (None, authority),
    };
    if host_port.is_empty() {
        return None;
    }

    let (hostname, port_str): (&str, Option<&str>) = if host_port.starts_with('[') {
        let close = host_port.find(']')?;
        let host = &host_port[1..close];
        let tail = &host_port[close + 1..];
        if tail.is_empty() {
            (host, None)
        } else if let Some(p) = tail.strip_prefix(':') {
            (host, Some(p))
        } else {
            return None;
        }
    } else if is_bare_ipv6(host_port) {
        (host_port, None)
    } else if let Some(colon_idx) = host_port.find(':') {
        if host_port[colon_idx + 1..].contains(':') {
            return None;
        }
        (&host_port[..colon_idx], Some(&host_port[colon_idx + 1..]))
    } else {
        (host_port, None)
    };

    if hostname.is_empty() || !is_valid_host_token(hostname) {
        return None;
    }
    let port = match port_str {
        Some(ps) => {
            if ps.is_empty() || !ps.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            match protocol {
                QuickConnectProtocol::Vnc => Some(parse_vnc_port_or_display(ps)?),
                QuickConnectProtocol::Rdp => {
                    let p = ps.parse::<u32>().ok()?;
                    if !(1..=65535).contains(&p) {
                        return None;
                    }
                    Some(p as u16)
                }
            }
        }
        None => None,
    };

    let (domain, username) = match raw_user_info {
        Some(raw) if !raw.is_empty() => {
            let decoded = percent_decode_safe(raw);
            match protocol {
                QuickConnectProtocol::Rdp => split_windows_user_domain(&decoded),
                QuickConnectProtocol::Vnc => {
                    let u = decoded.trim_matches(is_js_whitespace);
                    (None, (!u.is_empty()).then(|| u.to_string()))
                }
            }
        }
        _ => (None, None),
    };

    Some(QuickConnectTarget {
        hostname: hostname.to_string(),
        username,
        port,
        protocol: Some(protocol),
        domain,
        is_jump_server_login: false,
    })
}

pub fn parse_quick_connect_input_with_warnings(input: &str) -> QuickConnectParseResult {
    let trimmed = input.trim_matches(is_js_whitespace);
    if trimmed.is_empty() {
        return QuickConnectParseResult {
            target: None,
            warnings: Vec::new(),
        };
    }
    if let Some(rd) = parse_remote_desktop_uri(trimmed) {
        return QuickConnectParseResult {
            target: Some(rd),
            warnings: Vec::new(),
        };
    }
    if let Some(ssh) = parse_ssh_command(trimmed) {
        return ssh;
    }
    QuickConnectParseResult {
        target: parse_target_with_composite_user(trimmed),
        warnings: Vec::new(),
    }
}

pub fn parse_quick_connect_input(input: &str) -> Option<QuickConnectTarget> {
    parse_quick_connect_input_with_warnings(input).target
}

pub fn is_quick_connect_input(input: &str) -> bool {
    parse_quick_connect_input(input).is_some()
}

pub fn is_switcher_quick_connect_input(input: &str) -> bool {
    if !is_quick_connect_input(input) {
        return false;
    }
    let trimmed = input.trim_matches(is_js_whitespace);
    if trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("rdp://") || p.eq_ignore_ascii_case("vnc://"))
    {
        return true;
    }
    if trimmed.contains('@') || trimmed.contains('.') {
        return true;
    }
    if let Some((_, p)) = trimmed.rsplit_once(':') {
        if (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(port) = p.parse::<u32>() {
                if (1..=65535).contains(&port) {
                    return true;
                }
            }
        }
    }
    let host_token = trimmed.rsplit(is_js_whitespace).next().unwrap_or(trimmed);
    let without_user = match host_token.rfind('@') {
        Some(idx) => &host_token[idx + 1..],
        None => host_token,
    };
    let without_port = match without_user.rsplit_once(':') {
        Some((h, p))
            if (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            h
        }
        _ => without_user,
    };
    let unbracketed = without_port
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(without_port);
    is_bare_ipv6(unbracketed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn ssh_command_port_accepts_decimal_prefix_only_in_command_options() {
        use super::{parse_quick_connect_input, parse_quick_connect_input_with_warnings};
        for (command, expected) in [
            ("ssh ops@relay -p 2222;", 2222),
            ("ssh ops@relay -p=+2222;", 2222),
            ("ssh ops@relay -oPort=2202;", 2202),
            ("ssh ops@relay -o Port 2202;", 2202),
            ("ssh -oPort=-1 -p 2223 ops@relay", 2223),
            ("ssh -oPort=2222foo -p 2223 ops@relay", 2223),
        ] {
            let parsed = parse_quick_connect_input_with_warnings(command);
            let target = parsed.target.unwrap();
            assert_eq!(target.hostname, "relay");
            assert_eq!(target.username.as_deref(), Some("ops"));
            assert_eq!(target.port, Some(expected), "{command}");
            assert!(parsed.warnings.is_empty());
        }
        let jump = parse_quick_connect_input("ssh -oPort=2222; root@db@relay").unwrap();
        assert!(jump.is_jump_server_login);
        assert_eq!(jump.port, Some(2222));
        for invalid in [
            "target:2222;",
            "ssh target:2222;",
            "ssh -p 0 target",
            "ssh -p 65536; target",
            "ssh -oPort=bad -p 2223 target",
        ] {
            assert_eq!(parse_quick_connect_input(invalid), None, "{invalid}");
        }
    }

    /// Port of `domain/quickConnect.test.ts:9-175`: plain targets, JumpServer 3/4-part logins,
    /// SSH command flags & warnings, malformed multi-@ rejection, switcher strictness,
    /// and rdp:// + vnc:// URI parsing with domain/display/IPv6.
    #[test]
    fn quick_connect_parser_matches_official_test_suite() {
        use super::{
            QuickConnectProtocol, is_quick_connect_input, is_switcher_quick_connect_input,
            parse_quick_connect_input, parse_quick_connect_input_with_warnings,
        };

        let plain = parse_quick_connect_input("root@10.2.0.8").unwrap();
        assert_eq!(plain.hostname, "10.2.0.8");
        assert_eq!(plain.username.as_deref(), Some("root"));
        assert_eq!(plain.port, None);
        assert!(!plain.is_jump_server_login);

        let with_port = parse_quick_connect_input("10.2.0.8:2200").unwrap();
        assert_eq!(with_port.hostname, "10.2.0.8");
        assert_eq!(with_port.username, None);
        assert_eq!(with_port.port, Some(2200));

        // 3-part & 4-part JumpServer logins
        let js3 = parse_quick_connect_input("root@10.2.0.8@jump.corp.example").unwrap();
        assert_eq!(js3.hostname, "jump.corp.example");
        assert_eq!(js3.username.as_deref(), Some("root@10.2.0.8"));
        assert!(js3.is_jump_server_login);
        assert!(is_quick_connect_input("root@10.2.0.8@jump.corp.example"));

        let js4 = parse_quick_connect_input("chenyi@root@10.2.0.8@devjumpserver.example.cn").unwrap();
        assert_eq!(js4.hostname, "devjumpserver.example.cn");
        assert_eq!(js4.username.as_deref(), Some("chenyi@root@10.2.0.8"));
        assert!(js4.is_jump_server_login);

        let js_port = parse_quick_connect_input("chenyi@root@10.2.0.8@jump:2222").unwrap();
        assert_eq!(js_port.hostname, "jump");
        assert_eq!(js_port.port, Some(2222));
        assert!(js_port.is_jump_server_login);

        // ssh command flags & HostName override & warnings
        let ssh_js = parse_quick_connect_input(
            "ssh -p 2222 chenyi@root@10.2.0.8@jump.corp.example",
        )
        .unwrap();
        assert_eq!(ssh_js.hostname, "jump.corp.example");
        assert_eq!(ssh_js.username.as_deref(), Some("chenyi@root@10.2.0.8"));
        assert_eq!(ssh_js.port, Some(2222));
        assert!(ssh_js.is_jump_server_login);

        let ssh_override = parse_quick_connect_input(
            "ssh -o HostName=actual-jump.example -p 2222 chenyi@root@10.2.0.8@jump",
        )
        .unwrap();
        assert_eq!(ssh_override.hostname, "actual-jump.example");
        assert_eq!(ssh_override.username.as_deref(), Some("chenyi@root@10.2.0.8"));
        assert_eq!(ssh_override.port, Some(2222));
        assert!(ssh_override.is_jump_server_login);

        let ssh_warn =
            parse_quick_connect_input_with_warnings("ssh -A -i ~/.ssh/id_rsa deploy@host.example");
        assert_eq!(ssh_warn.target.unwrap().hostname, "host.example");
        assert_eq!(ssh_warn.warnings, vec!["-A", "-i"]);

        // Reject malformed multi-@
        assert_eq!(parse_quick_connect_input("a@b@c@d@e"), None);
        assert_eq!(parse_quick_connect_input("bad user@10.2.0.8@jump"), None);
        assert_eq!(parse_quick_connect_input("root@10.2.0.8@"), None);

        // Switcher quick-connect strictness
        for label in ["lab", "web01", "prod", "lab-switch", "localhost"] {
            assert!(is_quick_connect_input(label), "{label}");
            assert!(!is_switcher_quick_connect_input(label), "{label}");
        }
        for addr in [
            "10.1.1.1",
            "root@10.2.0.8:2222",
            "example.com",
            "host:2222",
            "user@lab",
            "[::1]",
            "fe80::1",
            "[2001:db8::1]:2222",
            "rdp://win-box",
            "vnc://mac-mini",
        ] {
            assert!(is_switcher_quick_connect_input(addr), "{addr}");
        }
        assert!(!is_switcher_quick_connect_input("core switch"));
        assert!(!is_switcher_quick_connect_input("host:99999"));

        // RDP & VNC URIs
        let rdp = parse_quick_connect_input("rdp://CORP\\Administrator@10.0.0.5:3390").unwrap();
        assert_eq!(rdp.protocol, Some(QuickConnectProtocol::Rdp));
        assert_eq!(rdp.hostname, "10.0.0.5");
        assert_eq!(rdp.username.as_deref(), Some("Administrator"));
        assert_eq!(rdp.domain.as_deref(), Some("CORP"));
        assert_eq!(rdp.port, Some(3390));

        let vnc_disp = parse_quick_connect_input("vnc://10.0.0.9:1").unwrap();
        assert_eq!(vnc_disp.protocol, Some(QuickConnectProtocol::Vnc));
        assert_eq!(vnc_disp.port, Some(5901));

        let vnc_v6 = parse_quick_connect_input("vnc://alice@[2001:db8::1]:5902").unwrap();
        assert_eq!(vnc_v6.protocol, Some(QuickConnectProtocol::Vnc));
        assert_eq!(vnc_v6.hostname, "2001:db8::1");
        assert_eq!(vnc_v6.username.as_deref(), Some("alice"));
        assert_eq!(vnc_v6.port, Some(5902));
    }
}

#[cfg(test)]
mod uri_tests;
