use super::*;

pub const SCP_OK: u8 = 0x00;
pub const SCP_ERROR: u8 = 0x01;
pub const SCP_FATAL: u8 = 0x02;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScpControlLine {
    File { mode: u32, size: u64, name: String },
    Directory { mode: u32, name: String },
    End,
    Time(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScpAckStatus {
    Ok { consumed: usize },
    Error { message: String, consumed: usize },
    Fatal { message: String, consumed: usize },
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScpStreamEvent {
    Time(String),
    EndDirectory,
    Directory { mode: u32, name: String },
    FileStart { mode: u32, size: u64, name: String },
    FileData(Vec<u8>),
    FileEnd { mode: u32, size: u64, name: String },
}

pub fn normalize_mode_octal(mode: u32) -> String {
    format!("{:04o}", mode & 0o7777)
}

pub fn sanitize_scp_basename(name: &str) -> Result<&str, TransportError> {
    if name.is_empty() {
        return Err(TransportError::Protocol(
            "SCP entry name is required".to_string(),
        ));
    }
    if name.contains('\0') {
        return Err(TransportError::Protocol(
            "SCP entry name must not contain NUL".to_string(),
        ));
    }
    if name.contains('/') || name == "." || name == ".." {
        return Err(TransportError::Protocol(format!(
            "SCP entry name must be a simple basename: {name}"
        )));
    }
    if name.contains('\r') || name.contains('\n') {
        return Err(TransportError::Protocol(
            "SCP entry name must not contain newlines".to_string(),
        ));
    }
    Ok(name)
}

fn explicit_non_utf8_encoding(encoding: &str) -> Option<crate::types::SftpFilenameEncoding> {
    match crate::types::SftpFilenameEncoding::from_label(encoding) {
        Some(
            enc @ (crate::types::SftpFilenameEncoding::Gb18030
            | crate::types::SftpFilenameEncoding::Named(_)),
        ) => Some(enc),
        _ => None,
    }
}

pub(super) fn encode_filename_bytes(name: &str, encoding: &str) -> Vec<u8> {
    if let Some(enc) = explicit_non_utf8_encoding(encoding).and_then(|e| e.encoding()) {
        let (bytes, _, _) = enc.encode(name);
        bytes.into_owned()
    } else {
        name.as_bytes().to_vec()
    }
}

pub(super) fn decode_filename_bytes(raw: &[u8], encoding: &str) -> String {
    if let Some(enc) = explicit_non_utf8_encoding(encoding).and_then(|e| e.encoding()) {
        let (decoded, _) = enc.decode_without_bom_handling(raw);
        decoded.into_owned()
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

/// Build an SCP file control line: `Cmmmm <size> <basename>\n` (`scpProtocol.cjs:29-50`).
pub fn build_file_control_line(
    mode: u32,
    size: u64,
    name: &str,
    encoding: &str,
) -> Result<Vec<u8>, TransportError> {
    let base = sanitize_scp_basename(name)?;
    let mode_str = normalize_mode_octal(mode);
    let prefix = format!("C{mode_str} {size} ");
    let name_bytes = encode_filename_bytes(base, encoding);
    let mut out = Vec::with_capacity(prefix.len() + name_bytes.len() + 1);
    out.extend_from_slice(prefix.as_bytes());
    out.extend_from_slice(&name_bytes);
    out.push(b'\n');
    Ok(out)
}

/// Build an SCP directory control line: `Dmmmm 0 <basename>\n` (`scpProtocol.cjs:55-59`).
pub fn build_directory_control_line(mode: u32, name: &str) -> Result<Vec<u8>, TransportError> {
    let base = sanitize_scp_basename(name)?;
    let mode_str = normalize_mode_octal(mode);
    Ok(format!("D{mode_str} 0 {base}\n").into_bytes())
}

pub fn build_end_directory_line() -> Vec<u8> {
    b"E\n".to_vec()
}

pub fn build_ack() -> Vec<u8> {
    vec![SCP_OK]
}

/// Parse a single SCP control line (`scpProtocol.cjs:75-110`).
/// Preserves spaces and POSIX backslashes in filenames; rejects `/`, `.`, `..`, empty names.
pub fn parse_control_line(line: &str) -> Result<ScpControlLine, TransportError> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Err(TransportError::Protocol(
            "Empty SCP control line".to_string(),
        ));
    }
    if trimmed == "E" {
        return Ok(ScpControlLine::End);
    }
    let kind_byte = trimmed.as_bytes()[0];
    match kind_byte {
        b'T' => Ok(ScpControlLine::Time(trimmed.to_string())),
        b'C' | b'D' => {
            let rest = &trimmed[1..];
            let first_ws = rest.find(|c: char| c.is_ascii_whitespace()).ok_or_else(|| {
                TransportError::Protocol(format!("Malformed SCP control line: {trimmed}"))
            })?;
            let mode_str = &rest[..first_ws];
            if !(3..=5).contains(&mode_str.len())
                || !mode_str.bytes().all(|b| (b'0'..=b'7').contains(&b))
            {
                return Err(TransportError::Protocol(format!(
                    "Malformed SCP mode in control line: {trimmed}"
                )));
            }
            let mode = u32::from_str_radix(mode_str, 8).map_err(|_| {
                TransportError::Protocol(format!("Invalid SCP mode: {mode_str}"))
            })?;
            let after_mode = rest[first_ws..].trim_start_matches(|c: char| c.is_ascii_whitespace());
            let second_ws = after_mode
                .find(|c: char| c.is_ascii_whitespace())
                .ok_or_else(|| {
                    TransportError::Protocol(format!("Malformed SCP control line: {trimmed}"))
                })?;
            let size_str = &after_mode[..second_ws];
            if size_str.is_empty() || !size_str.bytes().all(|b| b.is_ascii_digit()) {
                return Err(TransportError::Protocol(format!(
                    "Invalid SCP file size in control line: {size_str}"
                )));
            }
            let size = size_str.parse::<u64>().map_err(|_| {
                TransportError::Protocol(format!(
                    "Invalid SCP file size in control line: {size_str}"
                ))
            })?;
            let after_size = &after_mode[second_ws..];
            let name = after_size.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if name.is_empty()
                || name.contains('/')
                || name == "."
                || name == ".."
                || name.contains('\0')
            {
                return Err(TransportError::Protocol(format!(
                    "Invalid SCP entry name: {name}"
                )));
            }
            if kind_byte == b'C' {
                Ok(ScpControlLine::File {
                    mode,
                    size,
                    name: name.to_string(),
                })
            } else {
                Ok(ScpControlLine::Directory {
                    mode,
                    name: name.to_string(),
                })
            }
        }
        _ => Err(TransportError::Protocol(format!(
            "Unknown SCP control line: {}",
            &trimmed[..trimmed.len().min(80)]
        ))),
    }
}

/// Incrementally decode leading SCP ACK/error bytes (`scpProtocol.cjs:116-143`).
pub fn consume_ack(buffer: &[u8]) -> ScpAckStatus {
    if buffer.is_empty() {
        return ScpAckStatus::Incomplete;
    }
    match buffer[0] {
        SCP_OK => ScpAckStatus::Ok { consumed: 1 },
        SCP_ERROR | SCP_FATAL => {
            let Some(nl_pos) = buffer[1..].iter().position(|&b| b == b'\n') else {
                return ScpAckStatus::Incomplete;
            };
            let end = 1 + nl_pos;
            let msg = String::from_utf8_lossy(&buffer[1..end]).trim().to_string();
            let message = if msg.is_empty() {
                "SCP remote error".to_string()
            } else {
                msg
            };
            if buffer[0] == SCP_FATAL {
                ScpAckStatus::Fatal {
                    message,
                    consumed: end + 1,
                }
            } else {
                ScpAckStatus::Error {
                    message,
                    consumed: end + 1,
                }
            }
        }
        other => ScpAckStatus::Fatal {
            message: format!("Unexpected SCP status byte 0x{other:x}"),
            consumed: 1,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScpParserPhase {
    AwaitControl,
    AwaitData,
    AwaitNul,
}

/// Incremental parser for chunked `scp -f` source streams (`scpProtocol.cjs:201-331`).
pub struct ScpSourceStreamParser {
    pub(super) encoding: String,
    pub(super) buf: Vec<u8>,
    pub(super) phase: ScpParserPhase,
    pub(super) pending_file: Option<(u32, u64, String)>,
    pub(super) remaining: u64,
    pub(super) need_trailing_nul: bool,
}

impl ScpSourceStreamParser {
    pub fn new(encoding: impl Into<String>) -> Self {
        Self {
            encoding: encoding.into(),
            buf: Vec::new(),
            phase: ScpParserPhase::AwaitControl,
            pending_file: None,
            remaining: 0,
            need_trailing_nul: false,
        }
    }

    pub fn phase(&self) -> ScpParserPhase {
        self.phase
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<ScpStreamEvent>, TransportError> {
        let mut events = Vec::new();
        if chunk.is_empty() {
            return Ok(events);
        }
        self.buf.extend_from_slice(chunk);

        while !self.buf.is_empty() {
            if self.phase == ScpParserPhase::AwaitControl {
                let Some(nl) = self.buf.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let line_bytes: Vec<u8> = self.buf.drain(..=nl).collect();
                let line_slice = &line_bytes[..line_bytes.len() - 1];
                let decoded_line = if !line_slice.is_empty()
                    && (line_slice[0] == b'C' || line_slice[0] == b'D')
                {
                    let mut spaces = 0usize;
                    let mut name_start = None;
                    for (i, &b) in line_slice.iter().enumerate() {
                        if b == b' ' {
                            spaces += 1;
                            if spaces == 2 {
                                name_start = Some(i + 1);
                                break;
                            }
                        }
                    }
                    if let Some(ns) = name_start.filter(|&ns| ns < line_slice.len()) {
                        let head = String::from_utf8_lossy(&line_slice[..ns]);
                        let name = decode_filename_bytes(&line_slice[ns..], &self.encoding);
                        format!("{head}{name}")
                    } else {
                        String::from_utf8_lossy(line_slice).into_owned()
                    }
                } else {
                    String::from_utf8_lossy(line_slice).into_owned()
                };

                match parse_control_line(&decoded_line)? {
                    ScpControlLine::Time(raw) => {
                        events.push(ScpStreamEvent::Time(raw));
                        continue;
                    }
                    ScpControlLine::End => {
                        events.push(ScpStreamEvent::EndDirectory);
                        continue;
                    }
                    ScpControlLine::Directory { mode, name } => {
                        events.push(ScpStreamEvent::Directory { mode, name });
                        continue;
                    }
                    ScpControlLine::File { mode, size, name } => {
                        self.pending_file = Some((mode, size, name.clone()));
                        self.remaining = size;
                        self.need_trailing_nul = true;
                        self.phase = if size == 0 {
                            ScpParserPhase::AwaitNul
                        } else {
                            ScpParserPhase::AwaitData
                        };
                        events.push(ScpStreamEvent::FileStart { mode, size, name });
                        if self.phase != ScpParserPhase::AwaitNul {
                            continue;
                        }
                    }
                }
            }

            if self.phase == ScpParserPhase::AwaitData {
                if self.buf.is_empty() {
                    break;
                }
                let take = (self.remaining as usize).min(self.buf.len());
                let data: Vec<u8> = self.buf.drain(..take).collect();
                self.remaining -= take as u64;
                events.push(ScpStreamEvent::FileData(data));
                if self.remaining == 0 {
                    self.phase = ScpParserPhase::AwaitNul;
                } else {
                    break;
                }
            }

            if self.phase == ScpParserPhase::AwaitNul {
                if self.buf.is_empty() {
                    break;
                }
                if self.buf[0] != SCP_OK {
                    return Err(TransportError::Protocol(
                        "Expected trailing NUL after SCP file data".to_string(),
                    ));
                }
                self.buf.remove(0);
                if let Some((mode, size, name)) = self.pending_file.take() {
                    events.push(ScpStreamEvent::FileEnd { mode, size, name });
                }
                self.need_trailing_nul = false;
                self.phase = ScpParserPhase::AwaitControl;
            }
        }

        Ok(events)
    }

    pub fn finish(&self) -> Result<(), TransportError> {
        if self.phase != ScpParserPhase::AwaitControl || self.need_trailing_nul {
            return Err(TransportError::Protocol(
                "Incomplete SCP source stream".to_string(),
            ));
        }
        if !self.buf.is_empty() {
            let leftover = String::from_utf8_lossy(&self.buf);
            let trimmed = leftover.trim();
            if !trimmed.is_empty() {
                return Err(TransportError::Protocol(format!(
                    "Trailing garbage in SCP stream: {}",
                    &trimmed[..trimmed.len().min(80)]
                )));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// SCP Shell Quoting & Remote Command Builders (`electron/bridges/sftpBridge/scpShell.cjs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileProtocolPreference {
    #[default]
    Auto,
    Sftp,
    Scp,
}

/// Normalize `"auto"` / `"sftp"` / `"scp"` (`scpShell.cjs:454-458`).
pub fn normalize_file_protocol(value: Option<&str>) -> FileProtocolPreference {
    match value
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "sftp" => FileProtocolPreference::Sftp,
        "scp" => FileProtocolPreference::Scp,
        _ => FileProtocolPreference::Auto,
    }
}

pub fn assert_safe_remote_path(remote_path: &str) -> Result<&str, TransportError> {
    if remote_path.is_empty() {
        return Err(TransportError::Protocol(
            "Remote path is required".to_string(),
        ));
    }
    if remote_path.contains('\0') || remote_path.contains('\r') || remote_path.contains('\n') {
        return Err(TransportError::Protocol(
            "Remote path must not contain NUL or newlines".to_string(),
        ));
    }
    Ok(remote_path)
}

pub fn shell_quote_posix(value: &str) -> Result<String, TransportError> {
    if value.is_empty() {
        return Err(TransportError::Protocol(
            "Shell argument must not be empty".to_string(),
        ));
    }
    if value.contains('\0') {
        return Err(TransportError::Protocol(
            "Shell argument must not contain NUL".to_string(),
        ));
    }
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}

/// Quote a remote path for POSIX `sh`, expanding GB18030 raw bytes via base64 when needed
/// (`scpShell.cjs:219-231`).
pub fn shell_quote_path(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let safe = assert_safe_remote_path(remote_path)?;
    if explicit_non_utf8_encoding(encoding).is_some() {
        let raw = encode_filename_bytes(safe, encoding);
        let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
        return Ok(format!(
            "\"$(printf '%s' '{b64}' | base64 -d 2>/dev/null || printf '%s' '{b64}' | base64 -D 2>/dev/null || printf '%s' '{b64}' | openssl base64 -d 2>/dev/null || printf '%s' '{b64}' | openssl enc -base64 -d 2>/dev/null)\""
        ));
    }
    shell_quote_posix(safe)
}

pub fn build_scp_sink_command(remote_dir: &str, encoding: &str) -> Result<String, TransportError> {
    let dir = if remote_dir.is_empty() { "." } else { remote_dir };
    Ok(format!("scp -t -- {}", shell_quote_path(dir, encoding)?))
}

pub fn build_scp_source_command(
    remote_path: &str,
    encoding: &str,
) -> Result<String, TransportError> {
    Ok(format!(
        "scp -f -- {}",
        shell_quote_path(remote_path, encoding)?
    ))
}

// Called in a command substitution so disabling glob expansion stays local.
// Numeric IDs keep the size in field five even when account names contain spaces.
const FILE_SIZE: &str = r#"file_size() {
    stat -c %s -- "$1" 2>/dev/null && return
    stat -f %z -- "$1" 2>/dev/null && return
    line=$(LC_ALL=C ls -ldn -- "$1" 2>/dev/null) && [ -n "$line" ] || line=$2
    set -f
    set -- $line
    case "${5:-}" in
        ""|*[!0123456789]*) return 1 ;;
        *) printf '%s\n' "$5" ;;
    esac
}"#;

/// Portable POSIX/BusyBox directory listing (`scpShell.cjs:74-105`).
pub fn build_list_command(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    let loop_body = [
        FILE_SIZE,
        "for f in * .[!.]* ..?*; do",
        "  { [ -e \"$f\" ] || [ -L \"$f\" ]; } || continue",
        "  [ \"$f\" = \".\" ] && continue",
        "  [ \"$f\" = \"..\" ] && continue",
        "  if [ -L \"$f\" ]; then t=l",
        "  elif [ -d \"$f\" ]; then t=d",
        "  else t=f; fi",
        "  lsline=$(ls -ld -- \"$f\" 2>/dev/null)",
        "  mode=$(printf \"%s\\n\" \"$lsline\" | awk '{print $1}')",
        "  owner=$(printf \"%s\\n\" \"$lsline\" | awk '{print $3}')",
        r#"  size=$(file_size "$f" "$lsline")"#,
        "  [ -z \"$size\" ] && size=0",
        "  mtime=$(date -r \"$f\" +%s 2>/dev/null || stat -c %Y -- \"$f\" 2>/dev/null || stat -f %m -- \"$f\" 2>/dev/null || echo 0)",
        "  if command -v base64 >/dev/null 2>&1; then b64=$(printf \"%s\" \"$f\" | base64 2>/dev/null | tr -d \"\\r\\n\")",
        "  elif command -v openssl >/dev/null 2>&1; then b64=$(printf \"%s\" \"$f\" | openssl base64 2>/dev/null | tr -d \"\\r\\n\")",
        "  else b64=; fi",
        "  printf \"%s|%s|%s|%s|%s|%s\\n\" \"$t\" \"${mode:-?}\" \"$size\" \"$mtime\" \"$b64\" \"${owner:-}\"",
        "done",
    ]
    .join("\n");
    Ok(format!("cd {q} || exit 1; {loop_body}"))
}

/// Fallback listing command for minimal hosts (`scpShell.cjs:111-115`).
pub fn build_list_command_ls(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    Ok(format!("LC_ALL=C ls -la -- {q} 2>/dev/null || LC_ALL=C ls -la {q}"))
}

/// Base64-safe `$HOME` command (`scpBackend.cjs:295-299`).
pub fn build_home_b64_command() -> &'static str {
    "if command -v base64 >/dev/null 2>&1; then printf \"B64:\"; printf \"%s\" \"$HOME\" | base64 | tr -d \"\\r\\n\"; elif command -v openssl >/dev/null 2>&1; then printf \"B64:\"; printf \"%s\" \"$HOME\" | openssl base64 | tr -d \"\\r\\n\"; else printf \"RAW:%s\" \"$HOME\"; fi"
}

/// Decode remote path bytes with fatal UTF-8 falling back to GB18030 (`scpBackend.cjs:265-289`).
pub fn decode_remote_path_bytes(raw: &[u8], encoding: &str) -> (String, &'static str) {
    if let Some(resolved) = explicit_non_utf8_encoding(encoding) {
        let enc = resolved.encoding().unwrap_or(encoding_rs::GB18030);
        let (decoded, _) = enc.decode_without_bom_handling(raw);
        return (decoded.into_owned(), resolved.as_str());
    }
    match std::str::from_utf8(raw) {
        Ok(valid) => (valid.to_string(), "utf-8"),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GB18030.decode(raw);
            (decoded.into_owned(), "gb18030")
        }
    }
}

/// Extract owner token from an SFTP/ls longname (`scpShell.cjs:237-242`), supporting ACL `+`/`@`/`.` suffixes.
pub fn owner_from_sftp_longname(longname: &str) -> Option<String> {
    let bytes = longname.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let first = bytes[0];
    if !matches!(first, b'd' | b'l' | b'b' | b'c' | b'p' | b's' | b'-') {
        return None;
    }
    if !bytes[1..10]
        .iter()
        .all(|b| matches!(b, b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T' | b'-'))
    {
        return None;
    }
    let mut rest = &longname[10..];
    if let Some(ch) = rest.chars().next() {
        if matches!(ch, '+' | '.' | '@') {
            rest = &rest[ch.len_utf8()..];
        }
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut parts = rest.split_whitespace();
    let links = parts.next()?;
    if !links.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let owner = parts.next()?;
    let _group = parts.next()?;
    normalize_listing_owner(Some(owner))
}

/// Resolve display owner from explicit owner string, SFTP longname, or numeric UID (`scpShell.cjs:256-260`).
pub fn resolve_listing_owner(
    owner: Option<&str>,
    longname: Option<&str>,
    uid: Option<u32>,
) -> Option<String> {
    normalize_listing_owner(owner)
        .or_else(|| longname.and_then(owner_from_sftp_longname))
        .or_else(|| uid.map(|u| u.to_string()))
}

/// Extract raw decoded base64 filename bytes from `build_list_command` output so callers
/// can run `FilenameEncodingDetector::resolve_for_listing` without listing twice (`11c1-024`).
pub fn extract_list_raw_names(stdout: &str) -> Vec<Vec<u8>> {
    let mut raw_names = Vec::new();
    for line in stdout.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 5 {
            continue;
        }
        if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(parts[4].trim()) {
            if !raw.is_empty() && raw != b"." && raw != b".." {
                raw_names.push(raw);
            }
        }
    }
    raw_names
}

/// Portable POSIX/BusyBox stat command (`scpShell.cjs:117-139`).
pub fn build_stat_command(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    Ok([
        format!("p={q}"),
        // Both shell tests (-e and -L) return false for inaccessible parents
        // and symlink loops. Only the final C-locale diagnostic identifies
        // absence. Keep the path out of the status marker sent to the parser.
        r#"if ! listing=$(LC_ALL=C ls -ld -- "$p" 2>&1); then
            case "$listing" in
                *": No such file or directory"|*": No such file") echo ENOENT >&2; exit 2 ;;
                *": Permission denied"|*": Operation not permitted") echo EACCES >&2; exit 3 ;;
                *) printf '%s\n' "$listing" >&2; exit 1 ;;
            esac
        fi"#.to_string(),
        "if [ -L \"$p\" ]; then t=l".to_string(),
        "elif [ -d \"$p\" ]; then t=d".to_string(),
        "else t=f; fi".to_string(),
        r#"mode=${listing%% *}"#.to_string(),
        FILE_SIZE.to_string(),
        r#"size=$(file_size "$p" "$listing")"#.to_string(),
        "mtime=$(date -r \"$p\" +%s 2>/dev/null || stat -c %Y -- \"$p\" 2>/dev/null || stat -f %m -- \"$p\" 2>/dev/null || echo 0)"
            .to_string(),
        "abs=$(cd \"$(dirname -- \"$p\")\" 2>/dev/null && printf \"%s/%s\\n\" \"$(pwd -P 2>/dev/null || pwd)\" \"$(basename -- \"$p\")\" || printf \"%s\\n\" \"$p\")"
            .to_string(),
        "ino=$(stat -c %i -- \"$p\" 2>/dev/null || stat -f %i -- \"$p\" 2>/dev/null || echo)"
            .to_string(),
        "printf \"%s|%s|%s|%s|%s|%s\\n\" \"$t\" \"${mode:-?}\" \"${size:-?}\" \"${mtime:-0}\" \"$abs\" \"${ino}\""
            .to_string(),
    ]
    .join("; "))
}

pub fn build_mkdir_command(
    remote_path: &str,
    recursive: bool,
    encoding: &str,
) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    if recursive {
        Ok(format!("mkdir -p -- {q}"))
    } else {
        Ok(format!("mkdir -- {q}"))
    }
}

pub fn build_delete_command(
    remote_path: &str,
    recursive: bool,
    encoding: &str,
) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    if recursive {
        Ok(format!("rm -rf -- {q}"))
    } else {
        Ok(format!("rm -f -- {q} 2>/dev/null || rmdir -- {q}"))
    }
}

pub fn build_unlink_command(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    Ok(format!("rm -f -- {q}"))
}

pub fn build_rename_command(
    old_path: &str,
    new_path: &str,
    encoding: &str,
) -> Result<String, TransportError> {
    let a = shell_quote_path(old_path, encoding)?;
    let b = shell_quote_path(new_path, encoding)?;
    Ok(format!("mv -- {a} {b}"))
}

pub fn build_chmod_command(
    remote_path: &str,
    mode_octal: &str,
    encoding: &str,
) -> Result<String, TransportError> {
    if !(3..=4).contains(&mode_octal.len())
        || !mode_octal.bytes().all(|b| (b'0'..=b'7').contains(&b))
    {
        return Err(TransportError::Protocol(format!(
            "Invalid chmod mode: {mode_octal}"
        )));
    }
    let q = shell_quote_path(remote_path, encoding)?;
    // BSD chmod stops parsing options at the mode. A later "--" is a
    // second file operand and can change an unrelated file in the SSH home.
    Ok(format!("chmod -- {mode_octal} {q}"))
}

pub fn build_home_command() -> &'static str {
    "printf \"%s\\n\" \"$HOME\""
}

pub fn build_realpath_command(remote_path: &str, encoding: &str) -> Result<String, TransportError> {
    let q = shell_quote_path(remote_path, encoding)?;
    Ok(format!(
        "realpath -- {q} 2>/dev/null || readlink -f -- {q} 2>/dev/null || (cd {q} 2>/dev/null && pwd -P) || (cd \"$(dirname -- {q})\" 2>/dev/null && printf \"%s/%s\\n\" \"$(pwd -P 2>/dev/null || pwd)\" \"$(basename -- {q})\")"
    ))
}

