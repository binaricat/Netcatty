use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScpListRecord {
    pub name: String,
    pub kind: crate::types::SftpEntryKind,
    pub size: u64,
    pub modified_ms: i64,
    pub permissions: Option<String>,
    pub owner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScpStatRecord {
    pub kind: crate::types::SftpEntryKind,
    pub size: Option<u64>,
    pub modified_ms: i64,
    pub mode: u32,
    pub permissions: Option<String>,
    pub path: String,
    pub ino: Option<String>,
}

pub(super) fn parse_ls_mode_to_permissions(mode_str: &str) -> Option<String> {
    if mode_str.is_empty() || mode_str == "?" {
        return None;
    }
    if mode_str.len() >= 10 {
        Some(mode_str[1..10].to_string())
    } else if mode_str.len() == 9 {
        Some(mode_str.to_string())
    } else {
        None
    }
}

pub fn ls_mode_to_number(mode_str: &str) -> u32 {
    let Some(perm) = parse_ls_mode_to_permissions(mode_str) else {
        return 0;
    };
    let b = perm.as_bytes();
    if b.len() < 9 {
        return 0;
    }
    let mut mode = 0u32;
    if b[0] == b'r' {
        mode |= 0o400;
    }
    if b[1] == b'w' {
        mode |= 0o200;
    }
    if matches!(b[2], b'x' | b's' | b't') {
        mode |= 0o100;
    }
    if b[3] == b'r' {
        mode |= 0o040;
    }
    if b[4] == b'w' {
        mode |= 0o020;
    }
    if matches!(b[5], b'x' | b's' | b't') {
        mode |= 0o010;
    }
    if b[6] == b'r' {
        mode |= 0o004;
    }
    if b[7] == b'w' {
        mode |= 0o002;
    }
    if matches!(b[8], b'x' | b's' | b't') {
        mode |= 0o001;
    }
    if matches!(b[2], b's' | b'S') {
        mode |= 0o4000;
    }
    if matches!(b[5], b's' | b'S') {
        mode |= 0o2000;
    }
    if matches!(b[8], b't' | b'T') {
        mode |= 0o1000;
    }
    mode
}

pub(super) fn normalize_listing_owner(value: Option<&str>) -> Option<String> {
    let owner = value?.trim();
    if owner.is_empty() || owner == "?" || owner == "UNKNOWN" {
        return None;
    }
    Some(owner.to_string())
}

/// Parse pipe-delimited records emitted by `build_list_command` (`scpShell.cjs:266-288`).
pub fn parse_list_records(stdout: &str, encoding: &str) -> Vec<ScpListRecord> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 5 {
            continue;
        }
        let Ok(raw_name) = base64::engine::general_purpose::STANDARD.decode(parts[4].trim()) else {
            continue;
        };
        let name = decode_filename_bytes(&raw_name, encoding);
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let kind = match parts[0] {
            "d" => crate::types::SftpEntryKind::Directory,
            "l" => crate::types::SftpEntryKind::Symlink,
            _ => crate::types::SftpEntryKind::File,
        };
        let size = parts[2].trim().parse::<u64>().unwrap_or(0);
        let modified_ms = parts[3].trim().parse::<i64>().unwrap_or(0).saturating_mul(1000);
        let permissions = parse_ls_mode_to_permissions(parts[1].trim());
        let owner = normalize_listing_owner(parts.get(5).copied());
        out.push(ScpListRecord {
            name,
            kind,
            size,
            modified_ms,
            permissions,
            owner,
        });
    }
    out
}

/// Parse classic `ls -la` output as a fallback (`scpShell.cjs:293-332`).
pub fn parse_ls_la_output(stdout: &str, base_path: &str) -> Vec<ScpListRecord> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        let bytes = line.as_bytes();
        if bytes.len() < 12 {
            continue;
        }
        let type_char = bytes[0];
        if !matches!(type_char, b'd' | b'l' | b'b' | b'c' | b'p' | b's' | b'-') {
            continue;
        }
        if !bytes[1..10]
            .iter()
            .all(|b| matches!(b, b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T' | b'-'))
        {
            continue;
        }
        let perm = &line[1..10];
        let mut rest = &line[10..];
        if let Some(ch) = rest.chars().next() {
            if matches!(ch, '+' | '.' | '@') {
                rest = &rest[ch.len_utf8()..];
            }
        }
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        // Parse 7 whitespace-delimited columns: links, owner, group, size, month, day, time/year,
        // preserving exact whitespace inside the final filename column.
        let mut cursor = rest;
        let mut cols = [""; 7];
        let mut ok = true;
        for slot in &mut cols {
            cursor = cursor.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let Some(end) = cursor.find(|c: char| c.is_ascii_whitespace()) else {
                ok = false;
                break;
            };
            *slot = &cursor[..end];
            cursor = &cursor[end..];
        }
        if !ok {
            continue;
        }
        if !cols[0].bytes().all(|b| b.is_ascii_digit())
            || !cols[3].bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let owner = resolve_listing_owner(Some(cols[1]), None, None);
        let size = cols[3].parse::<u64>().unwrap_or(0);
        let raw_name = cursor.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let mut name = if type_char == b'l' {
            raw_name
                .find(" -> ")
                .map_or(raw_name, |idx| &raw_name[..idx])
                .trim()
                .to_string()
        } else {
            raw_name.trim().to_string()
        };
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        if name.contains('/') && !base_path.is_empty() {
            let trimmed = name.trim_end_matches('/');
            if let Some(idx) = trimmed.rfind('/') {
                name = trimmed[idx + 1..].to_string();
            }
        }
        let kind = match type_char {
            b'd' => crate::types::SftpEntryKind::Directory,
            b'l' => crate::types::SftpEntryKind::Symlink,
            _ => crate::types::SftpEntryKind::File,
        };
        results.push(ScpListRecord {
            name,
            kind,
            size,
            modified_ms: 0,
            permissions: Some(perm.to_string()),
            owner,
        });
    }
    results
}

/// Parse a stat record emitted by `build_stat_command` (`scpShell.cjs:334-406`).
pub fn parse_stat_record(
    stdout: &str,
    stderr: &str,
    exit_code: Option<i32>,
) -> Result<ScpStatRecord, TransportError> {
    let line = stdout
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim_end_matches('\r');
    let stderr_trim = stderr.trim();
    // The SCP stat command emits an isolated marker. An error message
    // can contain arbitrary filenames, including a full line of "ENOENT".
    let marker = match (stdout.trim(), stderr_trim) {
        ("", marker) | (marker, "") => marker,
        _ => "",
    };
    match (marker, exit_code) {
        ("ENOENT", None | Some(2)) => return Err(TransportError::NotFound("No such file".into())),
        ("EACCES", Some(3)) => return Err(TransportError::PermissionDenied("stat".into())),
        _ => {}
    }
    if let Some(code) = exit_code.filter(|&c| c != 0) {
        return Err(TransportError::Protocol(format!(
            "stat command exited {code}: {stderr_trim}"
        )));
    }
    if line.is_empty() || line == "ENOENT" {
        return Err(TransportError::Protocol(format!(
            "exec channel returned empty response (exit {exit_code:?})"
        )));
    }
    let parts: Vec<&str> = line.split('|').collect();
    if parts.len() < 5 {
        return Err(TransportError::Protocol(format!(
            "Malformed stat record: {}",
            &line[..line.len().min(80)]
        )));
    }
    let kind = match parts[0] {
        "d" => crate::types::SftpEntryKind::Directory,
        "l" => crate::types::SftpEntryKind::Symlink,
        _ => crate::types::SftpEntryKind::File,
    };
    let size_trim = parts[2].trim();
    let size = if !size_trim.is_empty() && size_trim.bytes().all(|b| b.is_ascii_digit()) {
        size_trim.parse::<u64>().ok()
    } else {
        None
    };
    let modified_ms = parts[3].trim().parse::<i64>().unwrap_or(0).saturating_mul(1000);
    let mode = ls_mode_to_number(parts[1].trim());
    let permissions = parse_ls_mode_to_permissions(parts[1].trim());
    let ino = parts
        .get(5)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .map(|s| s.to_string());
    Ok(ScpStatRecord {
        kind,
        size,
        modified_ms,
        mode,
        permissions,
        path: parts[4].to_string(),
        ino,
    })
}

// ---------------------------------------------------------------------------
// Archive Create & Extract (`archiveCreate.cjs` + `archiveExtract.cjs`)
// ---------------------------------------------------------------------------

pub const ARCHIVE_RESULT_OK: &str = "NETCATTY_ARCHIVE_RESULT:OK";
pub const ARCHIVE_RESULT_EXISTS: &str = "NETCATTY_ARCHIVE_RESULT:EEXIST";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveCreateFormat {
    TarGz,
    Zip,
}

impl ArchiveCreateFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCreateOptions {
    pub directory: String,
    pub archive_name: String,
    pub format: ArchiveCreateFormat,
    pub overwrite: bool,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveCreateResult {
    Created,
    AlreadyExists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Tar,
    Zip,
    Gz,
    Bz2,
    Xz,
}

/// Detect any of the 9 official archive formats in compound-first order (`archiveExtract.cjs:15-51`).
pub fn get_archive_kind(file_path: &str) -> Option<ArchiveKind> {
    let normalized = file_path.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    if base.is_empty() {
        return None;
    }
    const RULES: &[(ArchiveKind, &[&str])] = &[
        (ArchiveKind::TarGz, &[".tar.gz", ".tgz"]),
        (ArchiveKind::TarBz2, &[".tar.bz2", ".tbz2", ".tar.bzip2"]),
        (ArchiveKind::TarXz, &[".tar.xz", ".txz"]),
        (ArchiveKind::TarZst, &[".tar.zst", ".tzst"]),
        (ArchiveKind::Tar, &[".tar"]),
        (ArchiveKind::Zip, &[".zip"]),
        (ArchiveKind::Gz, &[".gz"]),
        (ArchiveKind::Bz2, &[".bz2"]),
        (ArchiveKind::Xz, &[".xz"]),
    ];
    for (kind, suffixes) in RULES {
        if suffixes
            .iter()
            .any(|s| base.ends_with(s) && base.len() > s.len())
        {
            return Some(*kind);
        }
    }
    None
}

pub fn is_extractable_archive(file_path: &str) -> bool {
    get_archive_kind(file_path).is_some()
}

pub fn posix_parent_dir(remote_path: &str) -> Result<String, TransportError> {
    let normalized = remote_path.replace('\\', "/");
    if normalized.is_empty() || normalized == "/" || normalized == "." {
        return Err(TransportError::Protocol(
            "Archive path has no parent directory".to_string(),
        ));
    }
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(TransportError::Protocol(
            "Archive path has no parent directory".to_string(),
        ));
    }
    match trimmed.rfind('/') {
        None => Ok(".".to_string()),
        Some(0) => Ok("/".to_string()),
        Some(idx) => Ok(trimmed[..idx].to_string()),
    }
}

pub fn strip_compression_suffix(
    file_path: &str,
    kind: ArchiveKind,
) -> Result<String, TransportError> {
    let suffix = match kind {
        ArchiveKind::Gz => ".gz",
        ArchiveKind::Bz2 => ".bz2",
        ArchiveKind::Xz => ".xz",
        _ => {
            return Err(TransportError::Protocol(format!(
                "Cannot strip suffix for archive kind: {kind:?}"
            )));
        }
    };
    let normalized = file_path.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    if base.len() <= suffix.len() || !base.to_ascii_lowercase().ends_with(suffix) {
        return Err(TransportError::Protocol(format!(
            "Archive name does not match kind {kind:?}"
        )));
    }
    let parent = posix_parent_dir(&normalized)?;
    let stem = &base[..base.len() - suffix.len()];
    if parent == "/" {
        Ok(format!("/{stem}"))
    } else if parent == "." {
        Ok(stem.to_string())
    } else {
        Ok(format!("{parent}/{stem}"))
    }
}

pub(super) fn normalize_relative_posix(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

/// Validate and deduplicate archive creation options (`archiveCreate.cjs:12-47`).
pub fn validate_archive_create_options(
    options: &ArchiveCreateOptions,
) -> Result<ArchiveCreateOptions, TransportError> {
    let directory = assert_safe_remote_path(&options.directory)?;
    if !directory.starts_with('/') || directory.contains('\\') {
        return Err(TransportError::Protocol(
            "Archive directory must be an absolute POSIX path".to_string(),
        ));
    }
    validate_archive_entries(options)
}

pub(crate) fn validate_archive_entries(
    options: &ArchiveCreateOptions,
) -> Result<ArchiveCreateOptions, TransportError> {
    let archive_name = assert_safe_remote_path(&options.archive_name)?;
    if archive_name == "."
        || archive_name == ".."
        || archive_name.contains('/')
        || archive_name.contains('\\')
    {
        return Err(TransportError::Protocol(
            "Archive name must be a file name without a directory".to_string(),
        ));
    }
    let ext = format!(".{}", options.format.extension());
    if !archive_name.to_ascii_lowercase().ends_with(&ext) || archive_name.len() <= ext.len() {
        return Err(TransportError::Protocol(format!(
            "Archive name must end with {ext}"
        )));
    }
    if options.paths.is_empty() || options.paths.len() > 1000 {
        return Err(TransportError::Protocol(
            "Choose between 1 and 1000 items to archive".to_string(),
        ));
    }

    let mut seen = HashSet::new();
    let mut normalized_paths = Vec::new();
    for entry in &options.paths {
        let val = assert_safe_remote_path(entry)?;
        if val.starts_with('/')
            || val.contains('\\')
            || val.split('/').any(|part| part == "..")
        {
            return Err(TransportError::Protocol(
                "Archive source must stay inside the current directory".to_string(),
            ));
        }
        let norm = normalize_relative_posix(val);
        if norm.is_empty() || norm == "." {
            return Err(TransportError::Protocol(
                "Cannot archive the current directory itself".to_string(),
            ));
        }
        if norm == archive_name || norm.starts_with(&format!("{archive_name}/")) {
            return Err(TransportError::Protocol(
                "Archive output cannot be one of the selected sources".to_string(),
            ));
        }
        if seen.insert(norm.clone()) {
            normalized_paths.push(norm);
        }
    }

    let roots: Vec<String> = normalized_paths
        .iter()
        .filter(|entry| {
            !normalized_paths
                .iter()
                .any(|parent| entry.starts_with(&format!("{parent}/")))
        })
        .cloned()
        .collect();

    Ok(ArchiveCreateOptions {
        directory: options.directory.clone(),
        archive_name: archive_name.to_string(),
        format: options.format,
        overwrite: options.overwrite,
        paths: roots,
    })
}

/// Build POSIX remote archive-creation command supporting both `tar.gz` and `zip` with private
/// sibling staging dir, `umask 077`, `EXIT`/`HUP`/`INT`/`TERM` traps, and atomic `ln --`
/// no-replace publishing (`archiveCreate.cjs:55-116`).
pub fn build_create_archive_command(
    options: &ArchiveCreateOptions,
    encoding: &str,
) -> Result<String, TransportError> {
    let valid = validate_archive_create_options(options)?;
    let mut source_args = Vec::with_capacity(valid.paths.len());
    for entry in &valid.paths {
        source_args.push(shell_quote_path(&format!("./{entry}"), encoding)?);
    }

    let mut parent_seen = HashSet::new();
    let mut parent_paths = Vec::new();
    for entry in &valid.paths {
        let parts: Vec<&str> = entry.split('/').collect();
        for idx in 0..parts.len().saturating_sub(1) {
            let p = format!("./{}", parts[..=idx].join("/"));
            if parent_seen.insert(p.clone()) {
                parent_paths.push(p);
            }
        }
    }

    let mut lines = vec![
        "set -e".to_string(),
        "umask 077".to_string(),
        format!("cd {}", shell_quote_path(&valid.directory, encoding)?),
        format!("name={}", shell_quote_path(&valid.archive_name, encoding)?),
        "out=\"./$name\"".to_string(),
        "check_target() {".to_string(),
        "  if [ -L \"$out\" ] || { [ -e \"$out\" ] && [ ! -f \"$out\" ]; }; then".to_string(),
        "    echo 'Archive target must be a regular file, not a directory or symbolic link' >&2"
            .to_string(),
        "    exit 1".to_string(),
        "  fi".to_string(),
    ];
    for entry in &valid.paths {
        let q = shell_quote_path(&format!("./{entry}"), encoding)?;
        lines.push(format!(
            "  if [ -e \"$out\" ] && [ \"$out\" -ef {q} ]; then echo 'Archive output refers to a selected source' >&2; exit 1; fi"
        ));
    }
    if !valid.overwrite {
        lines.push("  if [ -e \"$out\" ]; then".to_string());
        lines.push(format!("    printf '%s\\n' '{ARCHIVE_RESULT_EXISTS}'"));
        lines.push("    exit 0".to_string());
        lines.push("  fi".to_string());
    }
    lines.push("}".to_string());
    lines.push("check_target".to_string());
    for parent in &parent_paths {
        let q = shell_quote_path(parent, encoding)?;
        lines.push(format!(
            "if [ -L {q} ]; then echo 'Archive source traverses a symbolic link' >&2; exit 1; fi"
        ));
    }
    for entry in &valid.paths {
        let q = shell_quote_path(&format!("./{entry}"), encoding)?;
        lines.push(format!(
            "if [ ! -e {q} ] && [ ! -L {q} ]; then echo 'Archive source no longer exists' >&2; exit 1; fi"
        ));
    }
    let tool = match valid.format {
        ArchiveCreateFormat::Zip => "zip",
        ArchiveCreateFormat::TarGz => "tar",
    };
    lines.push(format!(
        "command -v {tool} >/dev/null 2>&1 || {{ echo '{tool} is not installed on the remote host' >&2; exit 127; }}"
    ));
    lines.push("stage=$(mktemp -d \"./.netcatty-archive.XXXXXXXXXX\")".to_string());
    lines.push("trap 'rm -rf -- \"$stage\"' EXIT".to_string());
    lines.push("trap 'exit 1' HUP INT TERM".to_string());
    let joined_sources = source_args.join(" ");
    match valid.format {
        ArchiveCreateFormat::Zip => {
            lines.push(format!(
                "zip -q -r -y -nw -MM \"$stage/$name\" -- {joined_sources} >/dev/null"
            ));
        }
        ArchiveCreateFormat::TarGz => {
            lines.push(format!(
                "tar -czf \"$stage/$name\" -- {joined_sources} >/dev/null"
            ));
        }
    }
    lines.push("check_target".to_string());
    if valid.overwrite {
        lines.push("mv -f -- \"$stage/$name\" .".to_string());
    } else {
        lines.push("if ! ln -- \"$stage/$name\" .; then".to_string());
        lines.push("  if [ -f \"$out\" ] && [ ! -L \"$out\" ]; then".to_string());
        lines.push(format!("    printf '%s\\n' '{ARCHIVE_RESULT_EXISTS}'"));
        lines.push("    exit 0".to_string());
        lines.push("  fi".to_string());
        lines.push(
            "  echo 'Could not publish archive without replacing an existing target' >&2"
                .to_string(),
        );
        lines.push("  exit 1".to_string());
        lines.push("fi".to_string());
    }
    lines.push(format!("printf '%s\\n' '{ARCHIVE_RESULT_OK}'"));

    let command = lines.join("\n");
    if command.len() > 256 * 1024 {
        return Err(TransportError::Protocol(
            "Archive selection is too large".to_string(),
        ));
    }
    Ok(command)
}

pub fn parse_create_archive_result(stdout: &str) -> Result<ArchiveCreateResult, TransportError> {
    let marker = stdout.trim().lines().last().unwrap_or("").trim();
    if marker == ARCHIVE_RESULT_OK {
        Ok(ArchiveCreateResult::Created)
    } else if marker == ARCHIVE_RESULT_EXISTS {
        Ok(ArchiveCreateResult::AlreadyExists)
    } else {
        Err(TransportError::Protocol(
            "Remote host did not confirm that the archive was created".to_string(),
        ))
    }
}

/// Build format-specific remote extraction command for all 9 archive kinds
/// (`archiveExtract.cjs:91-156`).
pub fn build_extract_command(
    archive_path: &str,
    dest_dir: Option<&str>,
    encoding: &str,
) -> Result<String, TransportError> {
    let kind = get_archive_kind(archive_path).ok_or_else(|| {
        TransportError::Protocol(format!("Unsupported archive type: {archive_path}"))
    })?;
    let remote_path = assert_safe_remote_path(archive_path)?;
    let parent = match dest_dir {
        Some(d) if !d.is_empty() => assert_safe_remote_path(d)?.to_string(),
        _ => posix_parent_dir(remote_path)?,
    };
    let q_archive = shell_quote_path(remote_path, encoding)?;
    let q_parent = shell_quote_path(&parent, encoding)?;

    match kind {
        ArchiveKind::Tar => Ok(format!("tar -xf {q_archive} -C {q_parent}")),
        ArchiveKind::TarGz => Ok(format!("tar -xzf {q_archive} -C {q_parent}")),
        ArchiveKind::TarBz2 => Ok(format!("tar -xjf {q_archive} -C {q_parent}")),
        ArchiveKind::TarXz => Ok(format!("tar -xJf {q_archive} -C {q_parent}")),
        ArchiveKind::TarZst => Ok(format!("tar --zstd -xf {q_archive} -C {q_parent}")),
        ArchiveKind::Zip => Ok([
            "if command -v unzip >/dev/null 2>&1; then".to_string(),
            format!("  unzip -qo {q_archive} -d {q_parent} >/dev/null"),
            format!("elif tar -tf {q_archive} >/dev/null 2>&1; then"),
            format!("  tar -xf {q_archive} -C {q_parent}"),
            "else".to_string(),
            "  echo 'unzip is not installed on the remote host' >&2".to_string(),
            "  exit 127".to_string(),
            "fi".to_string(),
        ]
        .join("\n")),
        ArchiveKind::Gz | ArchiveKind::Bz2 | ArchiveKind::Xz => {
            let stripped = strip_compression_suffix(remote_path, kind)?;
            let filename = stripped.rsplit('/').next().unwrap_or(&stripped);
            let output_path = if parent == "." { filename.to_owned() }
                else { format!("{}/{}",parent.trim_end_matches('/'), filename) };
            let decoder = match kind {
                ArchiveKind::Gz => "gzip",
                ArchiveKind::Bz2 => "bzip2",
                ArchiveKind::Xz => "xz",
                _ => unreachable!(),
            };
            let q_out = shell_quote_path(&output_path, encoding)?;
            Ok([
                "set -e".to_string(),
                format!("out={q_out}"),
                format!("archive={q_archive}"),
                "n=0".to_string(),
                "stage=".to_string(),
                "while [ \"$n\" -lt 32 ]; do".to_string(),
                "  candidate=\"$out.netcatty-extract.$$.$n\"".to_string(),
                "  if (umask 077; set -C; : > \"$candidate\") 2>/dev/null; then".to_string(),
                "    stage=\"$candidate\"".to_string(),
                "    break".to_string(),
                "  fi".to_string(),
                "  n=$((n + 1))".to_string(),
                "done".to_string(),
                "if [ -z \"$stage\" ]; then".to_string(),
                "  echo 'could not allocate extraction staging file' >&2".to_string(),
                "  exit 1".to_string(),
                "fi".to_string(),
                "trap 'rm -f -- \"$stage\"' EXIT".to_string(),
                format!("{decoder} -dc -- \"$archive\" > \"$stage\""),
                "if [ -d \"$out\" ]; then".to_string(),
                "  echo 'extraction target is a directory' >&2".to_string(),
                "  exit 1".to_string(),
                "fi".to_string(),
                "mv -f -- \"$stage\" \"$out\"".to_string(),
                "trap - EXIT".to_string(),
            ]
            .join("\n"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalExtractPlan {
    Command {
        command: String,
        args: Vec<String>,
        fallback: Option<(String, Vec<String>)>,
        stdout_file: Option<String>,
    },
    BuiltinGunzip {
        archive_path: String,
        stdout_file: String,
    },
}

/// Platform-appropriate local archive extraction plan (`archiveExtract.cjs:162-189`).
pub fn build_local_extract_plan(
    archive_path: &str,
    dest_dir: Option<&str>,
    is_windows: bool,
) -> Result<LocalExtractPlan, TransportError> {
    let kind = get_archive_kind(archive_path).ok_or_else(|| {
        TransportError::Protocol(format!("Unsupported archive type: {archive_path}"))
    })?;
    let parent_dir = match dest_dir {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => Path::new(archive_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| ".".to_string()),
    };

    let plan = match kind {
        ArchiveKind::Tar => LocalExtractPlan::Command {
            command: "tar".into(),
            args: vec!["-xf".into(), archive_path.into(), "-C".into(), parent_dir],
            fallback: None,
            stdout_file: None,
        },
        ArchiveKind::TarGz => LocalExtractPlan::Command {
            command: "tar".into(),
            args: vec!["-xzf".into(), archive_path.into(), "-C".into(), parent_dir],
            fallback: None,
            stdout_file: None,
        },
        ArchiveKind::TarBz2 => LocalExtractPlan::Command {
            command: "tar".into(),
            args: vec!["-xjf".into(), archive_path.into(), "-C".into(), parent_dir],
            fallback: None,
            stdout_file: None,
        },
        ArchiveKind::TarXz => LocalExtractPlan::Command {
            command: "tar".into(),
            args: vec!["-xJf".into(), archive_path.into(), "-C".into(), parent_dir],
            fallback: None,
            stdout_file: None,
        },
        ArchiveKind::TarZst => LocalExtractPlan::Command {
            command: "tar".into(),
            args: vec![
                "--zstd".into(),
                "-xf".into(),
                archive_path.into(),
                "-C".into(),
                parent_dir,
            ],
            fallback: None,
            stdout_file: None,
        },
        ArchiveKind::Zip => {
            if is_windows {
                LocalExtractPlan::Command {
                    command: "tar".into(),
                    args: vec!["-xf".into(), archive_path.into(), "-C".into(), parent_dir],
                    fallback: None,
                    stdout_file: None,
                }
            } else {
                LocalExtractPlan::Command {
                    command: "unzip".into(),
                    args: vec!["-qo".into(), archive_path.into(), "-d".into(), parent_dir.clone()],
                    fallback: Some((
                        "tar".into(),
                        vec!["-xf".into(), archive_path.into(), "-C".into(), parent_dir],
                    )),
                    stdout_file: None,
                }
            }
        }
        ArchiveKind::Gz => {
            let stripped = strip_compression_suffix(archive_path, ArchiveKind::Gz)?;
            let fname = Path::new(&stripped)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(stripped);
            let out_path = Path::new(&parent_dir)
                .join(fname)
                .to_string_lossy()
                .into_owned();
            LocalExtractPlan::BuiltinGunzip {
                archive_path: archive_path.into(),
                stdout_file: out_path,
            }
        }
        ArchiveKind::Bz2 | ArchiveKind::Xz => {
            let stripped = strip_compression_suffix(archive_path, kind)?;
            let fname = Path::new(&stripped)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(stripped);
            let out_path = Path::new(&parent_dir)
                .join(fname)
                .to_string_lossy()
                .into_owned();
            let cmd = if kind == ArchiveKind::Bz2 { "bzip2" } else { "xz" };
            LocalExtractPlan::Command {
                command: cmd.into(),
                args: vec!["-dc".into(), archive_path.into()],
                fallback: None,
                stdout_file: Some(out_path),
            }
        }
    };
    Ok(plan)
}

