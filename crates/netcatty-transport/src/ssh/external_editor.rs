//! External editor OpenSSH bridge config manager & launch helpers
//! (`electron/bridges/externalEditorBridge.cjs`, `11c3-021`, `022`, `030`, `044`, `045`, `046`).
//!
//! Responsibilities:
//! 1. Safe insertion/update/removal of the static `Host *.netcatty` block in
//!    `~/.ssh/config`, relocating above earlier `Host *` / `Match` catch-alls and
//!    preserving dotfiles symlinks with atomic `0600` temp-file writes.
//! 2. Cross-platform editor executable detection (`zed`, `vscode`, `cursor`, `windsurf`).
//! 3. Remote path validation, RFC 3986 path encoding, and structured launch spec creation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ssh::channel_bridge::{
    build_canonical_bridge_hostname, ensure_host_key_and_known_hosts,
    get_ssh_bridge_discovery_file_path, get_ssh_bridge_known_hosts_path,
    get_ssh_proxy_launcher_path, is_valid_bridge_hostname, BridgePathOptions,
};
use crate::types::TransportError;

pub const SSH_CONFIG_MARKER_START: &str = "# >>> Netcatty SSH Bridge >>>";
pub const SSH_CONFIG_MARKER_END: &str = "# <<< Netcatty SSH Bridge <<<";
pub const MAX_REMOTE_PATH_LENGTH: usize = 2048;

const SAMPLE_BRIDGE_HOSTNAMES: [&str; 2] = ["a.netcatty", "host-01234567.netcatty"];

#[derive(Debug, Clone, Default)]
pub struct SshBridgeConfigOptions {
    pub ssh_config_path: Option<PathBuf>,
    pub homedir: Option<PathBuf>,
    pub proxy_launcher_path: Option<PathBuf>,
    pub known_hosts_path: Option<PathBuf>,
    pub discovery_path: Option<PathBuf>,
    pub user_data_dir: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshBridgeConfigPresence {
    pub installed: bool,
    pub start_index: Option<usize>,
    pub end_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshBridgeConfigStatus {
    pub installed: bool,
    pub up_to_date: bool,
    pub config_exists: bool,
    pub ssh_config_path: PathBuf,
    pub proxy_launcher_path: PathBuf,
    pub known_hosts_path: PathBuf,
    pub discovery_path: PathBuf,
}

pub fn default_ssh_config_path(homedir: Option<&Path>) -> PathBuf {
    let home = homedir
        .map(Path::to_path_buf)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ssh").join("config")
}

fn assert_safe_ssh_config_value(value: &str, label: &str) -> Result<(), TransportError> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(TransportError::Protocol(format!(
            "{label} contains invalid control characters"
        )));
    }
    Ok(())
}

fn quote_ssh_config_value(value: &str) -> Result<String, TransportError> {
    assert_safe_ssh_config_value(value, "SSH config value")?;
    let escaped = value.replace('"', "\\\"");
    Ok(format!("\"{escaped}\""))
}

fn quote_ssh_proxy_command_arg(value: &str, windows: bool) -> Result<String, TransportError> {
    assert_safe_ssh_config_value(value, "ProxyCommand path")?;
    if windows {
        let escaped = value.replace('"', "\\\"");
        return Ok(format!("\"{escaped}\""));
    }
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '"' | '$' | '`') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    Ok(format!("\"{escaped}\""))
}

fn format_ssh_config_path(path: &Path, windows: bool) -> String {
    let raw = path.to_string_lossy();
    if windows {
        raw.replace('\\', "/")
    } else {
        raw.into_owned()
    }
}

pub fn build_ssh_bridge_config_block(
    proxy_launcher_path: &Path,
    known_hosts_path: &Path,
    discovery_path: Option<&Path>,
    windows: bool,
) -> Result<String, TransportError> {
    let proxy_cmd = format_ssh_config_path(proxy_launcher_path, windows);
    let kh_path = format_ssh_config_path(known_hosts_path, windows);
    let proxy_arg = quote_ssh_proxy_command_arg(&proxy_cmd, windows)?;
    let is_standalone_proxy = proxy_launcher_path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.starts_with("netcatty-ssh-proxy"));
    let proxy_flag = if is_standalone_proxy {
        ""
    } else {
        "--ssh-bridge-proxy "
    };
    let proxy_command = if let Some(disc) = discovery_path {
        let disc_str = format_ssh_config_path(disc, windows);
        let disc_arg = quote_ssh_proxy_command_arg(&disc_str, windows)?;
        format!("{proxy_arg} {proxy_flag}%h {disc_arg}")
    } else {
        format!("{proxy_arg} {proxy_flag}%h")
    };
    let kh_quoted = quote_ssh_config_value(&kh_path)?;
    Ok([
        SSH_CONFIG_MARKER_START.to_string(),
        "Host *.netcatty".to_string(),
        format!("    ProxyCommand {proxy_command}"),
        format!("    UserKnownHostsFile {kh_quoted}"),
        "    StrictHostKeyChecking yes".to_string(),
        "    IdentitiesOnly yes".to_string(),
        "    BatchMode yes".to_string(),
        SSH_CONFIG_MARKER_END.to_string(),
    ]
    .join("\n"))
}

fn ssh_glob_matches(pattern: &str, candidate: &str) -> bool {
    let p_chars: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let s_chars: Vec<char> = candidate.to_ascii_lowercase().chars().collect();
    let (m, n) = (p_chars.len(), s_chars.len());
    let mut dp = vec![vec![false; n + 1]; m + 1];
    dp[0][0] = true;
    for i in 1..=m {
        if p_chars[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=m {
        for j in 1..=n {
            dp[i][j] = match p_chars[i - 1] {
                '*' => dp[i - 1][j] || dp[i][j - 1],
                '?' => dp[i - 1][j - 1],
                c => dp[i - 1][j - 1] && c == s_chars[j - 1],
            };
        }
    }
    dp[m][n]
}

fn tokenize_ssh_config_args(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if !in_quotes && matches!(ch, ' ' | '\t') {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn ssh_pattern_list_matches_host(patterns: &[&str], hostname: &str) -> bool {
    let mut matched_positive = false;
    for raw_pattern in patterns {
        if raw_pattern.is_empty() {
            continue;
        }
        let (negated, pat) = match raw_pattern.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, *raw_pattern),
        };
        if pat.is_empty() {
            continue;
        }
        if ssh_glob_matches(pat, hostname) {
            if negated {
                return false;
            }
            matched_positive = true;
        }
    }
    matched_positive
}

fn ssh_config_line_matches_bridge_host(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (directive, rest) = if let Some(after) = lower.strip_prefix("host") {
        let consumed = 4;
        if !after.starts_with([' ', '\t', '=']) {
            return false;
        }
        let raw_rest = trimmed[consumed..].trim_start_matches([' ', '\t']);
        let raw_rest = raw_rest.strip_prefix('=').unwrap_or(raw_rest).trim();
        ("host", raw_rest)
    } else if let Some(after) = lower.strip_prefix("match") {
        let consumed = 5;
        if !after.starts_with([' ', '\t', '=']) {
            return false;
        }
        let raw_rest = trimmed[consumed..].trim_start_matches([' ', '\t']);
        let raw_rest = raw_rest.strip_prefix('=').unwrap_or(raw_rest).trim();
        ("match", raw_rest)
    } else {
        return false;
    };

    let args = tokenize_ssh_config_args(rest);
    if args.is_empty() {
        return false;
    }

    if directive == "host" {
        let patterns: Vec<&str> = args
            .iter()
            .flat_map(|t| t.split(','))
            .filter(|s| !s.is_empty())
            .collect();
        return SAMPLE_BRIDGE_HOSTNAMES
            .iter()
            .any(|h| ssh_pattern_list_matches_host(&patterns, h));
    }

    let mut i = 0usize;
    while i < args.len() {
        let token = &args[i];
        let (raw_key, eq_val) = match token.split_once('=') {
            Some((k, v)) => (k.to_ascii_lowercase(), Some(v)),
            None => (token.to_ascii_lowercase(), None),
        };
        let (negated_key, key) = match raw_key.strip_prefix('!') {
            Some(k) => (true, k),
            None => (false, raw_key.as_str()),
        };
        if key == "host" || key == "originalhost" {
            let value = match eq_val {
                Some(v) => v,
                None => {
                    i += 1;
                    args.get(i).map(String::as_str).unwrap_or("")
                }
            };
            let patterns: Vec<&str> = value.split(',').filter(|s| !s.is_empty()).collect();
            let matches_any = SAMPLE_BRIDGE_HOSTNAMES
                .iter()
                .any(|h| ssh_pattern_list_matches_host(&patterns, h));
            if (!negated_key && !matches_any) || (negated_key && matches_any) {
                return false;
            }
        }
        i += 1;
    }
    true
}

pub fn find_first_matching_ssh_config_block_index(content: &str, limit_index: usize) -> Option<usize> {
    if content.is_empty() {
        return None;
    }
    let mut end = limit_index.min(content.len());
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    let bounded = &content[..end];
    let mut offset = 0usize;
    while offset < bounded.len() {
        let rel_nl = bounded[offset..].find('\n');
        let line_end = rel_nl.map_or(bounded.len(), |n| offset + n);
        let raw_line = bounded[offset..line_end].strip_suffix('\r').unwrap_or(&bounded[offset..line_end]);
        if ssh_config_line_matches_bridge_host(raw_line) {
            return Some(offset);
        }
        offset = match rel_nl {
            Some(n) => offset + n + 1,
            None => bounded.len(),
        };
    }
    None
}

pub fn parse_ssh_bridge_config_presence(content: &str) -> SshBridgeConfigPresence {
    let Some(start) = content.find(SSH_CONFIG_MARKER_START) else {
        return SshBridgeConfigPresence {
            installed: false,
            start_index: None,
            end_index: None,
        };
    };
    let Some(rel_end) = content[start..].find(SSH_CONFIG_MARKER_END) else {
        return SshBridgeConfigPresence {
            installed: false,
            start_index: None,
            end_index: None,
        };
    };
    let end = start + rel_end + SSH_CONFIG_MARKER_END.len();
    SshBridgeConfigPresence {
        installed: true,
        start_index: Some(start),
        end_index: Some(end),
    }
}

pub fn remove_ssh_bridge_config_content(existing: &str) -> String {
    let presence = parse_ssh_bridge_config_presence(existing);
    let (Some(start), Some(end)) = (presence.start_index, presence.end_index) else {
        return existing.to_string();
    };
    let mut before = &existing[..start];
    let mut after = &existing[end..];
    if let Some(rest) = after.strip_prefix("\r\n") {
        after = rest;
    } else if let Some(rest) = after.strip_prefix('\n') {
        after = rest;
    }
    if before.is_empty() {
        if let Some(rest) = after.strip_prefix("\r\n") {
            after = rest;
        } else if let Some(rest) = after.strip_prefix('\n') {
            after = rest;
        }
    } else if before.ends_with("\r\n\r\n") && (after.is_empty() || after.starts_with("\r\n")) {
        before = &before[..before.len() - 2];
    } else if before.ends_with("\n\n") && (after.is_empty() || after.starts_with('\n')) {
        before = &before[..before.len() - 1];
    }
    let combined = format!("{before}{after}");
    if combined.trim().is_empty() {
        String::new()
    } else {
        combined
    }
}

pub fn upsert_ssh_bridge_config_content(existing: &str, block: &str) -> String {
    let presence = parse_ssh_bridge_config_presence(existing);
    if presence.installed {
        let start = presence.start_index.unwrap();
        let end = presence.end_index.unwrap();
        if find_first_matching_ssh_config_block_index(existing, start).is_none() {
            return format!("{}{}{}", &existing[..start], block, &existing[end..]);
        }
        let stripped = remove_ssh_bridge_config_content(existing);
        return upsert_ssh_bridge_config_content(&stripped, block);
    }
    if existing.trim().is_empty() {
        return format!("{block}\n");
    }

    let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let normalized_block = if eol == "\r\n" {
        block.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        block.to_string()
    };

    if let Some(insert_before) = find_first_matching_ssh_config_block_index(existing, existing.len()) {
        let before = &existing[..insert_before];
        let after = &existing[insert_before..];
        if before.is_empty() {
            return format!("{normalized_block}{eol}{eol}{after}");
        }
        let double_eol = format!("{eol}{eol}");
        let sep = if before.ends_with(&double_eol) {
            ""
        } else if before.ends_with(eol) {
            eol
        } else {
            double_eol.as_str()
        };
        return format!("{before}{sep}{normalized_block}{eol}{eol}{after}");
    }

    let double_eol = format!("{eol}{eol}");
    let trailing = if existing.ends_with(&double_eol) {
        ""
    } else if existing.ends_with(eol) {
        eol
    } else {
        double_eol.as_str()
    };
    format!("{existing}{trailing}{normalized_block}{eol}")
}

fn resolve_ssh_config_write_target(ssh_config_path: &Path) -> Result<(PathBuf, bool, u32), TransportError> {
    let lstat = match std::fs::symlink_metadata(ssh_config_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((ssh_config_path.to_path_buf(), false, 0o600));
        }
        Err(err) => return Err(err.into()),
    };

    if !lstat.file_type().is_symlink() {
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            let m = lstat.permissions().mode() & 0o777;
            if m == 0 { 0o600 } else { m }
        };
        #[cfg(not(unix))]
        let mode = 0o600;
        return Ok((ssh_config_path.to_path_buf(), false, mode));
    }

    let target_path = match std::fs::canonicalize(ssh_config_path) {
        Ok(p) => p,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let link_dest = std::fs::read_link(ssh_config_path)?;
            if link_dest.is_absolute() {
                link_dest
            } else {
                ssh_config_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(link_dest)
            }
        }
        Err(err) => return Err(err.into()),
    };

    let target_mode = match std::fs::metadata(&target_path) {
        Ok(m) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = m.permissions().mode() & 0o777;
                if mode == 0 { 0o600 } else { mode }
            }
            #[cfg(not(unix))]
            {
                let _ = m;
                0o600
            }
        }
        Err(_) => 0o600,
    };

    Ok((target_path, true, target_mode))
}

fn write_ssh_config_atomically(ssh_config_path: &Path, content: &str) -> Result<(), TransportError> {
    use std::io::Write as _;
    let (target_path, _is_symlink, _mode) = resolve_ssh_config_write_target(ssh_config_path)?;
    let parent = target_path.parent().ok_or_else(|| {
        TransportError::Protocol("SSH config path has no parent directory".into())
    })?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    let file_mode = if _is_symlink { _mode } else { 0o600 };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(file_mode))?;
    }
    tmp.write_all(content.as_bytes())?;
    tmp.flush()?;
    tmp.persist(&target_path).map_err(|e| e.error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(file_mode));
    }
    Ok(())
}

fn path_opts_from_cfg(opts: &SshBridgeConfigOptions) -> BridgePathOptions {
    BridgePathOptions {
        user_data_dir: opts.user_data_dir.clone(),
        state_dir: opts.state_dir.clone(),
    }
}

pub fn get_ssh_bridge_config_status(options: &SshBridgeConfigOptions) -> SshBridgeConfigStatus {
    let ssh_config_path = options
        .ssh_config_path
        .clone()
        .unwrap_or_else(|| default_ssh_config_path(options.homedir.as_deref()));
    let proxy_launcher_path = options
        .proxy_launcher_path
        .clone()
        .unwrap_or_else(get_ssh_proxy_launcher_path);
    let path_opts = path_opts_from_cfg(options);
    let known_hosts_path = options
        .known_hosts_path
        .clone()
        .unwrap_or_else(|| get_ssh_bridge_known_hosts_path(&path_opts));
    let discovery_path = options
        .discovery_path
        .clone()
        .unwrap_or_else(|| get_ssh_bridge_discovery_file_path(&path_opts));

    let (config_exists, content) = match std::fs::read_to_string(&ssh_config_path) {
        Ok(raw) => (true, raw),
        Err(_) => (false, String::new()),
    };

    let presence = parse_ssh_bridge_config_presence(&content);
    let expected = build_ssh_bridge_config_block(
        &proxy_launcher_path,
        &known_hosts_path,
        Some(&discovery_path),
        cfg!(windows),
    )
    .unwrap_or_default();
    let normalized = content.replace("\r\n", "\n");
    let has_earlier_wildcard = presence.installed
        && presence
            .start_index
            .and_then(|idx| find_first_matching_ssh_config_block_index(&content, idx))
            .is_some();
    let up_to_date =
        presence.installed && normalized.contains(&expected) && !has_earlier_wildcard;

    SshBridgeConfigStatus {
        installed: presence.installed,
        up_to_date,
        config_exists,
        ssh_config_path,
        proxy_launcher_path,
        known_hosts_path,
        discovery_path,
    }
}

pub fn install_ssh_bridge_config(
    options: &SshBridgeConfigOptions,
) -> Result<SshBridgeConfigStatus, TransportError> {
    let ssh_config_path = options
        .ssh_config_path
        .clone()
        .unwrap_or_else(|| default_ssh_config_path(options.homedir.as_deref()));
    let proxy_launcher_path = options
        .proxy_launcher_path
        .clone()
        .unwrap_or_else(get_ssh_proxy_launcher_path);
    let path_opts = path_opts_from_cfg(options);
    let host_key_info = ensure_host_key_and_known_hosts(&path_opts)?;
    let known_hosts_path = options
        .known_hosts_path
        .clone()
        .unwrap_or(host_key_info.known_hosts_path);
    let discovery_path = options
        .discovery_path
        .clone()
        .unwrap_or_else(|| get_ssh_bridge_discovery_file_path(&path_opts));

    if let Some(ssh_dir) = ssh_config_path.parent() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(ssh_dir)?;
            let _ = std::fs::set_permissions(ssh_dir, std::fs::Permissions::from_mode(0o700));
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(ssh_dir)?;
    }

    let existing = match std::fs::read_to_string(&ssh_config_path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.into()),
    };

    let block = build_ssh_bridge_config_block(
        &proxy_launcher_path,
        &known_hosts_path,
        Some(&discovery_path),
        cfg!(windows),
    )?;
    let next = upsert_ssh_bridge_config_content(&existing, &block);
    write_ssh_config_atomically(&ssh_config_path, &next)?;

    let mut status_opts = options.clone();
    status_opts.ssh_config_path = Some(ssh_config_path);
    status_opts.proxy_launcher_path = Some(proxy_launcher_path);
    status_opts.known_hosts_path = Some(known_hosts_path);
    status_opts.discovery_path = Some(discovery_path);
    Ok(get_ssh_bridge_config_status(&status_opts))
}

pub fn remove_ssh_bridge_config(
    options: &SshBridgeConfigOptions,
) -> Result<SshBridgeConfigStatus, TransportError> {
    let ssh_config_path = options
        .ssh_config_path
        .clone()
        .unwrap_or_else(|| default_ssh_config_path(options.homedir.as_deref()));
    let existing = match std::fs::read_to_string(&ssh_config_path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(get_ssh_bridge_config_status(options));
        }
        Err(err) => return Err(err.into()),
    };
    let next = remove_ssh_bridge_config_content(&existing);
    if next != existing {
        write_ssh_config_atomically(&ssh_config_path, &next)?;
    }
    Ok(get_ssh_bridge_config_status(options))
}

/// Build an initial bridge hostname slug matching `domain/externalEditor.ts:buildSshBridgeHostname`.
pub fn build_bridge_hostname_from_parts(
    label: Option<&str>,
    hostname: &str,
    username: Option<&str>,
    port: u16,
    host_id: Option<&str>,
) -> String {
    let raw_label = label
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(hostname);
    let mut slug: String = raw_label
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty() {
        "host".to_string()
    } else {
        slug.chars().take(32).collect()
    };
    let candidate = format!("{base}.netcatty");
    let canonical = build_canonical_bridge_hostname(
        &candidate,
        host_id,
        hostname,
        username.unwrap_or(""),
        if port == 0 { 22 } else { port },
    );
    if is_valid_bridge_hostname(&canonical) {
        canonical
    } else {
        "host.netcatty".to_string()
    }
}

#[allow(dead_code)]
pub fn escape_placeholder_template(
    template: &[String],
    values: &HashMap<&str, &str>,
) -> Vec<String> {
    template
        .iter()
        .filter(|s| !s.is_empty() && !s.contains(['\r', '\n', '\0']))
        .take(32)
        .map(|token| {
            let mut out = token.clone();
            for (k, v) in values {
                out = out.replace(k, v);
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_bridge_config_installs_above_wildcards_preserves_symlinks_and_removes_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let ssh_dir = home.join(".ssh");
        std::fs::create_dir_all(&ssh_dir).unwrap();
        let dotfiles_target = tmp.path().join("dotfiles-ssh-config");
        std::fs::write(
            &dotfiles_target,
            "Host devbox\n    HostName 10.0.0.5\n\nHost *\n    User fallback\n",
        )
        .unwrap();

        let cfg_path = ssh_dir.join("config");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dotfiles_target, &cfg_path).unwrap();
        #[cfg(not(unix))]
        std::fs::write(&cfg_path, std::fs::read(&dotfiles_target).unwrap()).unwrap();

        let proxy = tmp.path().join("bin").join("netcatty");
        let opts = SshBridgeConfigOptions {
            ssh_config_path: Some(cfg_path.clone()),
            homedir: Some(home),
            proxy_launcher_path: Some(proxy),
            state_dir: Some(tmp.path().join("bridge-state")),
            ..Default::default()
        };

        let status = install_ssh_bridge_config(&opts).unwrap();
        assert!(status.installed);
        assert!(status.up_to_date);
        assert!(status.known_hosts_path.exists());

        #[cfg(unix)]
        assert!(
            std::fs::symlink_metadata(&cfg_path)
                .unwrap()
                .file_type()
                .is_symlink(),
            "ssh config symlink must be preserved"
        );

        let content = std::fs::read_to_string(&cfg_path).unwrap();
        let bridge_idx = content.find("Host *.netcatty").unwrap();
        let wildcard_idx = content.find("Host *\n").unwrap();
        assert!(bridge_idx < wildcard_idx, "bridge block must precede Host * wildcard");
        assert!(content.contains("--ssh-bridge-proxy") || content.contains("%h"));

        // Re-running update if moved below wildcard relocates it above again
        let scrambled = format!(
            "Host *\n    User fallback\n\n{}",
            build_ssh_bridge_config_block(
                opts.proxy_launcher_path.as_ref().unwrap(),
                &status.known_hosts_path,
                Some(&status.discovery_path),
                false,
            )
            .unwrap()
        );
        let repaired = upsert_ssh_bridge_config_content(
            &scrambled,
            &build_ssh_bridge_config_block(
                opts.proxy_launcher_path.as_ref().unwrap(),
                &status.known_hosts_path,
                Some(&status.discovery_path),
                false,
            )
            .unwrap(),
        );
        assert!(repaired.find("Host *.netcatty").unwrap() < repaired.find("Host *\n").unwrap());

        let removed = remove_ssh_bridge_config(&opts).unwrap();
        assert!(!removed.installed);
        let after_rm = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(after_rm.contains("Host devbox"));
        assert!(after_rm.contains("Host *"));
        assert!(!after_rm.contains("Host *.netcatty"));
    }

    #[test]
    fn bridge_hostname_canonicalization_produces_valid_domain_labels() {
        let a = build_bridge_hostname_from_parts(Some("Prod Web #1"), "10.1.2.3", Some("deploy"), 22, Some("h1"));
        let b = build_bridge_hostname_from_parts(Some("Prod Web #1"), "10.1.2.4", Some("deploy"), 22, Some("h1"));
        assert!(is_valid_bridge_hostname(&a));
        assert!(is_valid_bridge_hostname(&b));
        assert_ne!(a, b);
    }
}
