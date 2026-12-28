use super::*;
use crate::collation::js_whitespace;

pub(super) fn strip_utf8_bom(text: &str) -> String {
    text.strip_prefix('\u{feff}').unwrap_or(text).to_owned()
}

pub(super) fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

pub(super) fn decode_utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

/// Official `decodeRdpFileText` (`domain/rdpFileParser.ts:83-144`) for raw bytes:
/// handles UTF-16LE BOM, UTF-16BE BOM, UTF-8 BOM, BOM-less UTF-16LE heuristic, and UTF-8.
pub fn decode_rdp_file_bytes(bytes: &[u8]) -> String {
    if bytes.len() >= 2 {
        if bytes[0] == 0xff && bytes[1] == 0xfe {
            return decode_utf16le(&bytes[2..]);
        }
        if bytes[0] == 0xfe && bytes[1] == 0xff {
            return decode_utf16be(&bytes[2..]);
        }
    }
    if bytes.len() >= 3 && bytes[0] == 0xef && bytes[1] == 0xbb && bytes[2] == 0xbf {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.len() >= 4 && bytes.len() % 2 == 0 && bytes[0] != 0 && bytes[1] == 0 {
        let sample_pairs = (bytes.len() / 2).min(32);
        let nul_odd = (0..sample_pairs)
            .filter(|&i| bytes[i * 2 + 1] == 0)
            .count();
        if nul_odd * 4 >= sample_pairs * 3 {
            return decode_utf16le(bytes);
        }
    }
    strip_utf8_bom(&String::from_utf8_lossy(bytes))
}

/// Official `decodeRdpFileText` (`domain/rdpFileParser.ts:115-144`) for strings,
/// including recovery of UTF-16LE strings accidentally decoded as latin1/binary.
pub fn decode_rdp_file_text(content: &str) -> String {
    let mut chars = content.chars();
    let c0 = chars.next();
    let c1 = chars.next();
    if c0 == Some('\u{00ff}') && c1 == Some('\u{00fe}') {
        let bytes: Vec<u8> = content.chars().map(|c| (c as u32 & 0xff) as u8).collect();
        return decode_rdp_file_bytes(&bytes);
    }
    if content.contains('\0') {
        let bytes: Vec<u8> = content.chars().map(|c| (c as u32 & 0xff) as u8).collect();
        return decode_rdp_file_bytes(&bytes);
    }
    strip_utf8_bom(content)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedRdpFile {
    pub hostname: String,
    pub port: u16,
    pub alternate_hostname: Option<String>,
    pub alternate_port: Option<u16>,
    pub username: String,
    pub raw_username: Option<String>,
    pub domain: Option<String>,
    pub load_balance_info: Option<String>,
    pub pcb: Option<String>,
    pub alternate_shell: Option<String>,
    pub shell_working_dir: Option<String>,
    pub remote_application_mode: Option<bool>,
    pub remote_application_program: Option<String>,
    pub remote_application_cmdline: Option<String>,
    pub remote_application_name: Option<String>,
    pub remote_application_file: Option<String>,
    pub remote_application_icon: Option<String>,
    pub remote_application_expand_cmdline: Option<bool>,
    pub remote_application_expand_working_dir: Option<bool>,
    pub disable_remote_app_caps_check: Option<bool>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub color_depth: Option<u8>,
    pub smart_sizing: Option<bool>,
    pub dynamic_resolution: Option<bool>,
    pub resolution_mode: Option<RdpResolutionMode>,
    pub clipboard_sync: Option<bool>,
    pub audio_enabled: Option<bool>,
    pub gateway_hostname: Option<String>,
    pub use_redirection_server_name: Option<bool>,
    pub enable_cred_ssp_support: Option<bool>,
    pub authentication_level: Option<i64>,
    pub security_mode: Option<RdpSecurityMode>,
    pub ignore_cert_errors: Option<bool>,
    pub has_signature: bool,
    pub raw_properties: BTreeMap<String, String>,
}

pub(super) fn parse_rdp_int(raw: Option<&str>) -> Option<i64> {
    // Electron accepts only decimal integers with an optional minus, or
    // unsigned hexadecimal. In particular, "+0" must not disable cert checks.
    let trimmed = raw?.trim_matches(js_whitespace);
    let value = if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        i64::from_str_radix(hex, 16).ok()?
    } else {
        if trimmed.starts_with('+') {
            return None;
        }
        trimmed.parse::<i64>().ok()?
    };
    // Number.isSafeInteger in domain/rdpFileParser.ts.
    (value.unsigned_abs() < (1_u64 << 53)).then_some(value)
}

pub(super) fn parse_valid_port(raw: Option<&str>) -> Option<u16> {
    let n = parse_rdp_int(raw)?;
    (1..=65535).contains(&n).then_some(n as u16)
}

pub(super) fn parse_rdp_address(raw: Option<&str>) -> Option<(String, Option<u16>)> {
    let trimmed = raw?.trim_matches(js_whitespace);
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest.find(']')?;
        let hostname = rest[..end].trim_matches(js_whitespace);
        if hostname.is_empty() {
            return None;
        }
        let after = rest[end + 1..].trim_matches(js_whitespace);
        if after.is_empty() {
            return Some((hostname.to_owned(), None));
        }
        let port_str = after.strip_prefix(':')?;
        let port = parse_valid_port(Some(port_str))?;
        return Some((hostname.to_owned(), Some(port)));
    }
    let colon_count = trimmed.bytes().filter(|&b| b == b':').count();
    if colon_count > 1 {
        return Some((trimmed.to_owned(), None));
    }
    if colon_count == 1 {
        let (h, p) = trimmed.split_once(':')?;
        let hostname = h.trim_matches(js_whitespace);
        let port_str = p.trim_matches(js_whitespace);
        if hostname.is_empty() {
            return None;
        }
        if port_str.is_empty() {
            return Some((hostname.to_owned(), None));
        }
        let port = parse_valid_port(Some(port_str))?;
        return Some((hostname.to_owned(), Some(port)));
    }
    Some((trimmed.to_owned(), None))
}

pub(super) fn parse_rdp_bool_int(raw: Option<i64>) -> Option<bool> {
    match raw {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    }
}

/// Official `parseRdpFile` (`domain/rdpFileParser.ts:223-332`) for decoded text.
pub fn parse_rdp_file(content: &str) -> ParsedRdpFile {
    let text = decode_rdp_file_text(content);
    parse_rdp_decoded_text(&text)
}

/// Official `parseRdpFile` (`domain/rdpFileParser.ts:223-332`) for raw `.rdp` file bytes.
pub fn parse_rdp_file_bytes(bytes: &[u8]) -> ParsedRdpFile {
    let text = decode_rdp_file_bytes(bytes);
    parse_rdp_decoded_text(&text)
}

pub(super) fn parse_rdp_decoded_text(text: &str) -> ParsedRdpFile {
    let mut raw_properties = BTreeMap::new();
    let mut has_signature = false;

    for line in text.split(['\n', '\r']) {
        let trimmed = line.trim_matches(js_whitespace);
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let Some((key_raw, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let Some((type_raw, value)) = rest.split_once(':') else {
            continue;
        };
        if !matches!(type_raw, "s" | "i" | "b" | "S" | "I" | "B") {
            continue;
        }
        // Electron's (.*) value capture cannot span either JS line
        // separator. Ignore the entire directive, including duplicates.
        if value.contains(['\u{2028}', '\u{2029}']) {
            continue;
        }
        let key = key_raw.trim_matches(js_whitespace).to_lowercase();
        if key.is_empty() {
            continue;
        }
        if key == "signscope" || key == "signature" {
            has_signature = true;
            continue;
        }
        raw_properties.insert(key, value.to_owned());
    }

    let get = |k: &str| raw_properties.get(k).map(String::as_str);
    let full_addr = parse_rdp_address(get("full address"));
    let alt_addr = parse_rdp_address(get("alternate full address"));
    let server_port = parse_valid_port(get("server port"));

    let hostname = full_addr
        .as_ref()
        .map(|(h, _)| h.clone())
        .or_else(|| alt_addr.as_ref().map(|(h, _)| h.clone()))
        .unwrap_or_default();
    let port = full_addr
        .as_ref()
        .and_then(|(_, p)| *p)
        .or_else(|| alt_addr.as_ref().and_then(|(_, p)| *p))
        .or(server_port)
        .unwrap_or(DEFAULT_RDP_PORT);

    let raw_username = trim_non_empty(get("username"));
    let raw_domain = trim_non_empty(get("domain"));
    let (username, domain_str) =
        split_windows_user_domain(raw_username.as_deref(), raw_domain.as_deref());
    let domain = (!domain_str.is_empty()).then_some(domain_str);

    let parsed_w = parse_rdp_int(get("desktopwidth"));
    let parsed_h = parse_rdp_int(get("desktopheight"));
    let width = parsed_w
        .filter(|&w| (200..=8192).contains(&w))
        .map(|w| w as u32);
    let height = parsed_h
        .filter(|&h| (200..=8192).contains(&h))
        .map(|h| h as u32);
    let color_depth = match parse_rdp_int(get("session bpp")) {
        Some(15 | 16) => Some(16),
        Some(24) => Some(24),
        Some(32) => Some(32),
        _ => None,
    };

    let smart_sizing = parse_rdp_bool_int(parse_rdp_int(get("smart sizing")));
    let dynamic_resolution = parse_rdp_bool_int(parse_rdp_int(get("dynamic resolution")));
    let resolution_mode = if dynamic_resolution == Some(true) {
        Some(RdpResolutionMode::Dynamic)
    } else if smart_sizing == Some(true) {
        Some(RdpResolutionMode::Fit)
    } else if width.is_some() && height.is_some() {
        Some(RdpResolutionMode::Fixed)
    } else {
        None
    };

    let clipboard_sync = parse_rdp_bool_int(parse_rdp_int(get("redirectclipboard")));
    let audio_enabled = parse_rdp_int(get("audiomode")).map(|m| m == 0);
    let enable_cred_ssp_support =
        parse_rdp_bool_int(parse_rdp_int(get("enablecredsspsupport")));
    let authentication_level = parse_rdp_int(get("authentication level"));
    let security_mode = match enable_cred_ssp_support {
        Some(false) => Some(RdpSecurityMode::Tls),
        Some(true) => Some(RdpSecurityMode::Auto),
        None => None,
    };
    let ignore_cert_errors = authentication_level.map(|lvl| lvl == 0);

    ParsedRdpFile {
        hostname,
        port,
        alternate_hostname: alt_addr.as_ref().map(|(h, _)| h.clone()),
        alternate_port: alt_addr.and_then(|(_, p)| p),
        username,
        raw_username,
        domain,
        load_balance_info: trim_non_empty(get("loadbalanceinfo")),
        pcb: trim_non_empty(get("pcb")),
        alternate_shell: trim_non_empty(get("alternate shell")),
        shell_working_dir: trim_non_empty(get("shell working directory")),
        remote_application_mode: parse_rdp_bool_int(parse_rdp_int(get("remoteapplicationmode"))),
        remote_application_program: trim_non_empty(get("remoteapplicationprogram")),
        remote_application_cmdline: trim_non_empty(get("remoteapplicationcmdline")),
        remote_application_name: trim_non_empty(get("remoteapplicationname")),
        remote_application_file: trim_non_empty(get("remoteapplicationfile")),
        remote_application_icon: trim_non_empty(get("remoteapplicationicon")),
        remote_application_expand_cmdline: parse_rdp_bool_int(parse_rdp_int(
            get("remoteapplicationexpandcmdline"),
        )),
        remote_application_expand_working_dir: parse_rdp_bool_int(parse_rdp_int(
            get("remoteapplicationexpandworkingdir"),
        )),
        disable_remote_app_caps_check: parse_rdp_bool_int(parse_rdp_int(
            get("disableremoteappcapscheck"),
        )),
        width,
        height,
        color_depth,
        smart_sizing,
        dynamic_resolution,
        resolution_mode,
        clipboard_sync,
        audio_enabled,
        gateway_hostname: trim_non_empty(get("gatewayhostname")),
        use_redirection_server_name: parse_rdp_bool_int(parse_rdp_int(
            get("use redirection server name"),
        )),
        enable_cred_ssp_support,
        authentication_level,
        security_mode,
        ignore_cert_errors,
        has_signature,
        raw_properties,
    }
}

/// Official `parsedRdpFileToRdpConfig` (`domain/rdpFileParser.ts:334-354`).
pub fn parsed_rdp_file_to_rdp_config(parsed: &ParsedRdpFile) -> RdpConfig {
    RdpConfig {
        port: Some(parsed.port),
        domain: parsed.domain.clone(),
        resolution_mode: parsed.resolution_mode,
        width: parsed.width,
        height: parsed.height,
        color_depth: parsed.color_depth,
        audio_enabled: parsed.audio_enabled,
        clipboard_sync: parsed.clipboard_sync,
        security_mode: parsed.security_mode,
        ignore_cert_errors: parsed.ignore_cert_errors,
        load_balance_info: parsed.load_balance_info.clone(),
        alternate_shell: parsed.alternate_shell.clone(),
        shell_working_dir: parsed.shell_working_dir.clone(),
        remote_application_mode: parsed.remote_application_mode,
        remote_application_program: parsed.remote_application_program.clone(),
        remote_application_cmdline: parsed.remote_application_cmdline.clone(),
        remote_application_name: parsed.remote_application_name.clone(),
        remote_application_file: parsed.remote_application_file.clone(),
        remote_application_icon: parsed.remote_application_icon.clone(),
        remote_application_expand_cmdline: parsed.remote_application_expand_cmdline,
        remote_application_expand_working_dir: parsed.remote_application_expand_working_dir,
        disable_remote_app_caps_check: parsed.disable_remote_app_caps_check,
        ..RdpConfig::default()
    }
}

/// Official `rdpFileToHostDraft` (`domain/rdpFileParser.ts:356-379`).
pub fn rdp_file_to_host_draft(parsed: &ParsedRdpFile, fallback_name: Option<&str>) -> Host {
    let label = fallback_name
        .map(|name| match name.rsplit_once('.') {
            Some((base, ext)) if ext.eq_ignore_ascii_case("rdp") => base,
            _ => name,
        })
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .or_else(|| (!parsed.hostname.is_empty()).then_some(parsed.hostname.as_str()))
        .unwrap_or("RDP Host")
        .to_owned();
    // Standalone imports use the primary RDP protocol, without companion
    // connection switches such as enabled and defaultConnect.
    Host {
        id: uuid::Uuid::new_v4().to_string(),
        label,
        hostname: parsed.hostname.clone(),
        port: Some(parsed.port),
        username: parsed.username.clone(),
        group: Some(String::new()),
        os: "windows".into(),
        os_override: Some("windows".into()),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
        rdp_config: Some(parsed_rdp_file_to_rdp_config(parsed)),
        ssh_input_compatibility: Some(false),
        mosh_enabled: Some(false),
        et_enabled: Some(false),
        ..Host::default()
    }
}

#[derive(Debug, Clone, Default)]
pub struct GenerateRdpFileSpec {
    pub hostname: String,
    pub port: Option<u16>,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub color_depth: Option<u8>,
    pub resolution_mode: Option<RdpResolutionMode>,
    pub clipboard_sync: Option<bool>,
    pub audio_enabled: Option<bool>,
    pub security_mode: Option<RdpSecurityMode>,
    pub ignore_cert_errors: Option<bool>,
    pub load_balance_info: Option<String>,
    pub alternate_shell: Option<String>,
    pub shell_working_dir: Option<String>,
    pub remote_application_mode: Option<bool>,
    pub remote_application_program: Option<String>,
    pub remote_application_cmdline: Option<String>,
    pub remote_application_name: Option<String>,
    pub remote_application_file: Option<String>,
    pub remote_application_icon: Option<String>,
    pub remote_application_expand_cmdline: Option<bool>,
    pub remote_application_expand_working_dir: Option<bool>,
    pub disable_remote_app_caps_check: Option<bool>,
}

pub(super) fn sanitize_rdp_line_value(value: &str) -> String {
    value
        .chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\0'))
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn format_rdp_full_address(hostname: &str, port: u16) -> String {
    let clean = sanitize_rdp_line_value(hostname);
    let host_part = if clean.contains(':') && !clean.starts_with('[') {
        format!("[{clean}]")
    } else {
        clean
    };
    if port == DEFAULT_RDP_PORT {
        host_part
    } else {
        format!("{host_part}:{port}")
    }
}

/// Official `generateRdpFileContent` (`domain/rdpFileParser.ts:397-467`):
/// emits CRLF-delimited Microsoft `.rdp` content; never embeds plaintext passwords.
pub fn generate_rdp_file_content(spec: &GenerateRdpFileSpec) -> String {
    let port = spec.port.filter(|&p| is_valid_port(p)).unwrap_or(DEFAULT_RDP_PORT);
    let mut lines = vec![
        format!("full address:s:{}", format_rdp_full_address(&spec.hostname, port)),
        format!("server port:i:{port}"),
        "prompt for credentials:i:1".to_owned(),
        "use redirection server name:i:1".to_owned(),
        "screen mode id:i:2".to_owned(),
    ];

    let (username, domain) =
        split_windows_user_domain(spec.username.as_deref(), spec.domain.as_deref());
    if !username.is_empty() {
        let formatted_user = if !domain.is_empty() {
            format!(
                "{}\\{}",
                sanitize_rdp_line_value(&domain),
                sanitize_rdp_line_value(&username)
            )
        } else {
            sanitize_rdp_line_value(&username)
        };
        lines.push(format!("username:s:{formatted_user}"));
    }
    if !domain.is_empty() {
        lines.push(format!("domain:s:{}", sanitize_rdp_line_value(&domain)));
    }
    if let Some(w) = spec.width.filter(|&w| w >= 200) {
        lines.push(format!("desktopwidth:i:{w}"));
    }
    if let Some(h) = spec.height.filter(|&h| h >= 200) {
        lines.push(format!("desktopheight:i:{h}"));
    }
    if let Some(bpp) = spec.color_depth.filter(|&d| matches!(d, 16 | 24 | 32)) {
        lines.push(format!("session bpp:i:{bpp}"));
    }
    match spec.resolution_mode {
        Some(RdpResolutionMode::Dynamic) => {
            lines.push("dynamic resolution:i:1".to_owned());
            lines.push("smart sizing:i:0".to_owned());
        }
        Some(RdpResolutionMode::Fit) => {
            lines.push("dynamic resolution:i:0".to_owned());
            lines.push("smart sizing:i:1".to_owned());
        }
        Some(RdpResolutionMode::Fixed) => {
            lines.push("dynamic resolution:i:0".to_owned());
            lines.push("smart sizing:i:0".to_owned());
        }
        None => {}
    }
    if let Some(c) = spec.clipboard_sync {
        lines.push(format!("redirectclipboard:i:{}", if c { 1 } else { 0 }));
    }
    if let Some(a) = spec.audio_enabled {
        lines.push(format!("audiomode:i:{}", if a { 0 } else { 2 }));
    }
    if let Some(sec) = spec.security_mode {
        let credssp = if matches!(sec, RdpSecurityMode::Tls | RdpSecurityMode::Rdp) {
            0
        } else {
            1
        };
        lines.push(format!("enablecredsspsupport:i:{credssp}"));
    }
    if let Some(ignore) = spec.ignore_cert_errors {
        lines.push(format!("authentication level:i:{}", if ignore { 0 } else { 2 }));
    }
    if let Some(lbi) = trim_non_empty(spec.load_balance_info.as_deref()) {
        lines.push(format!("loadbalanceinfo:s:{}", sanitize_rdp_line_value(&lbi)));
    }
    if let Some(shell) = trim_non_empty(spec.alternate_shell.as_deref()) {
        lines.push(format!("alternate shell:s:{}", sanitize_rdp_line_value(&shell)));
    }
    if let Some(wd) = trim_non_empty(spec.shell_working_dir.as_deref()) {
        lines.push(format!("shell working directory:s:{}", sanitize_rdp_line_value(&wd)));
    }
    if let Some(m) = spec.remote_application_mode {
        lines.push(format!("remoteapplicationmode:i:{}", if m { 1 } else { 0 }));
    }
    if let Some(prog) = trim_non_empty(spec.remote_application_program.as_deref()) {
        lines.push(format!("remoteapplicationprogram:s:{}", sanitize_rdp_line_value(&prog)));
    }
    if let Some(cmdline) = trim_non_empty(spec.remote_application_cmdline.as_deref()) {
        lines.push(format!("remoteapplicationcmdline:s:{}", sanitize_rdp_line_value(&cmdline)));
    }
    if let Some(name) = trim_non_empty(spec.remote_application_name.as_deref()) {
        lines.push(format!("remoteapplicationname:s:{}", sanitize_rdp_line_value(&name)));
    }
    if let Some(file) = trim_non_empty(spec.remote_application_file.as_deref()) {
        lines.push(format!("remoteapplicationfile:s:{}", sanitize_rdp_line_value(&file)));
    }
    if let Some(icon) = trim_non_empty(spec.remote_application_icon.as_deref()) {
        lines.push(format!("remoteapplicationicon:s:{}", sanitize_rdp_line_value(&icon)));
    }
    if let Some(expand) = spec.remote_application_expand_cmdline {
        lines.push(format!("remoteapplicationexpandcmdline:i:{}", if expand { 1 } else { 0 }));
    }
    if let Some(expand) = spec.remote_application_expand_working_dir {
        lines.push(format!("remoteapplicationexpandworkingdir:i:{}", if expand { 1 } else { 0 }));
    }
    if let Some(disable) = spec.disable_remote_app_caps_check {
        lines.push(format!("disableremoteappcapscheck:i:{}", if disable { 1 } else { 0 }));
    }

    format!("{}\r\n", lines.join("\r\n"))
}

// ============================================================================
// AI Computer Use Action Codec, High-Risk Chords & Secret Detection
// (`domain/remoteDesktopActionCodec.ts`)
// ============================================================================

