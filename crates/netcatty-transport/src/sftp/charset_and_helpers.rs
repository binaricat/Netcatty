use super::*;

/// Regression guard #15 (#2030): cap SFTP read/write payload at 32 KiB to avoid
/// strict SSHD packet corruption while pipelining in-flight requests for throughput.
pub const MAX_SFTP_PACKET_BYTES: usize = 32_768;
/// Official `UPLOAD_TRANSFER_CONCURRENCY` (`transferLimits.cjs:12`, 64 x 32 KiB = 2 MiB window).
pub const UPLOAD_TRANSFER_CONCURRENCY: usize = 64;
pub(super) const PIPELINE_DEPTH: usize = UPLOAD_TRANSFER_CONCURRENCY;
/// Official `DOWNLOAD_TRANSFER_CONCURRENCY` (`transferLimits.cjs:17`, 64 x 32 KiB = 2 MiB window).
pub const DOWNLOAD_TRANSFER_CONCURRENCY: usize = 64;
/// Official `SFTP_OPEN_TIMEOUT_MS` (`transferLimits.cjs:31`).
pub const SFTP_OPEN_TIMEOUT_MS: u64 = 15_000;
/// Official `SFTP_REQUEST_TIMEOUT_MS` (`transferLimits.cjs:32`).
pub const SFTP_REQUEST_TIMEOUT_MS: u64 = 30_000;
/// Official `FAST_DOWNLOAD_CHANNELS_PER_SESSION` (`transferLimits.cjs:40`).
pub const FAST_DOWNLOAD_CHANNELS_PER_SESSION: usize = 1;
/// Official `SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES` (`transferLimits.cjs:47`).
pub const SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES: u64 = 2 * 1024 * 1024;
/// Official `SMALL_UPLOAD_SHARED_MAX_BYTES` (`transferLimits.cjs:54`).
pub const SMALL_UPLOAD_SHARED_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Official `getSftpTransferConcurrency` (`transferLimits.cjs:22-28`): clamps pipeline
/// concurrency to `1` when remote SSH banner matches `/TERM-SSHD/i`.
pub fn get_sftp_transfer_concurrency(server_banner: Option<&str>, requested: usize) -> usize {
    if server_banner.is_some_and(|b| b.to_ascii_uppercase().contains("TERM-SSHD")) {
        return 1;
    }
    requested.max(1)
}

// ---------------------------------------------------------------------------
// Filename Encoding Detector with Sticky GB18030 -> UTF-8 Demotion (#15 #4710)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedCharset {
    Utf8,
    Gb18030,
    Named(&'static encoding_rs::Encoding),
}

impl ResolvedCharset {
    pub fn from_encoding(encoding: &'static encoding_rs::Encoding) -> Self {
        if encoding == encoding_rs::UTF_8 {
            Self::Utf8
        } else if encoding == encoding_rs::GB18030 {
            Self::Gb18030
        } else {
            Self::Named(encoding)
        }
    }

    pub fn encoding(self) -> &'static encoding_rs::Encoding {
        match self {
            Self::Utf8 => encoding_rs::UTF_8,
            Self::Gb18030 => encoding_rs::GB18030,
            Self::Named(enc) => enc,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Gb18030 => "gb18030",
            Self::Named(enc) => SftpFilenameEncoding::Named(enc).as_str(),
        }
    }
}

/// Stateful per-session filename encoding resolver.
/// Auto keeps GB18030 across ambiguous two-byte names. An all-valid
/// listing containing three- or four-byte UTF-8 switches back to UTF-8.
#[derive(Debug)]
pub struct FilenameEncodingDetector {
    pub(super) mode: SftpFilenameEncoding,
    pub(super) sticky: Mutex<ResolvedCharset>,
    // A later tree listing can change Auto without changing the bytes of a parent.
    pub(super) directories: Mutex<HashMap<String, ResolvedCharset>>,
}

/// A parked pane only retains the codec choices needed to reopen its
/// current directory. It owns no connection, channel or listing cache.
pub struct ParkedFilenameEncoding {
    resolved: ResolvedCharset,
    ancestors: HashMap<String, ResolvedCharset>,
}

impl FilenameEncodingDetector {
    pub fn new(mode: SftpFilenameEncoding) -> Self {
        let initial = match mode {
            SftpFilenameEncoding::Gb18030 => ResolvedCharset::Gb18030,
            SftpFilenameEncoding::Named(enc) => ResolvedCharset::from_encoding(enc),
            SftpFilenameEncoding::Auto | SftpFilenameEncoding::Utf8 => ResolvedCharset::Utf8,
        };
        Self {
            mode,
            sticky: Mutex::new(initial),
            directories: Mutex::new(HashMap::new()),
        }
    }

    pub fn current(&self) -> ResolvedCharset {
        *self.sticky.lock()
    }

    /// Electron keeps the last resolved charset when the *same channel*
    /// switches to Auto. A new connection still starts with a fresh detector.
    /// A named host override is outside Auto's UTF-8 / GB18030 choice.
    pub fn inherit_auto_resolution(&self, previous: &Self) {
        if self.mode == SftpFilenameEncoding::Auto {
            let resolved = previous.current();
            if !matches!(resolved, ResolvedCharset::Named(_)) {
                *self.sticky.lock() = resolved;
            }
        }
    }

    pub fn park_directory(&self, path: &str) -> Option<ParkedFilenameEncoding> {
        if self.mode != SftpFilenameEncoding::Auto {
            return None;
        }
        let resolved = self.current();
        let directories = self.directories.lock();
        let mut ancestors = HashMap::new();
        let mut offset = 0;
        for part in path.split_inclusive('/') {
            if !part.is_ascii() {
                let prefix = &path[..offset];
                ancestors.insert(prefix.to_owned(), *directories.get(prefix).unwrap_or(&resolved));
            }
            offset += part.len();
        }
        Some(ParkedFilenameEncoding { resolved, ancestors })
    }

    pub fn restore_parked_directory(&self, parked: ParkedFilenameEncoding) {
        if self.mode == SftpFilenameEncoding::Auto {
            *self.sticky.lock() = parked.resolved;
            *self.directories.lock() = parked.ancestors;
        }
    }

    /// Observe all raw filenames in a directory listing and return the charset to use.
    pub fn resolve_for_listing(&self, raw_names: &[&[u8]]) -> ResolvedCharset {
        match self.mode {
            SftpFilenameEncoding::Utf8 => return ResolvedCharset::Utf8,
            SftpFilenameEncoding::Gb18030 => return ResolvedCharset::Gb18030,
            SftpFilenameEncoding::Named(enc) => return ResolvedCharset::from_encoding(enc),
            SftpFilenameEncoding::Auto => {}
        }

        let mut any_invalid_utf8 = false;
        let mut any_valid_multibyte_utf8 = false;

        for name in raw_names {
            match std::str::from_utf8(name) {
                Ok(valid) => {
                    // Official `hasThreeOrFourByteUtf8Lead` (`filenameEncoding.cjs:14-24`):
                    // require a 3- or 4-byte UTF-8 lead byte (`0xE0..=0xF4`) so 2-byte
                    // GB18030/UTF-8 collisions (e.g. `0xC3 0xAB` = "毛" vs "ë") preserve
                    // sticky GB18030 instead of falsely demoting to UTF-8 (`11c1-020`, `11c1-022`).
                    if valid.bytes().any(|b| (0xE0..=0xF4).contains(&b)) {
                        any_valid_multibyte_utf8 = true;
                    }
                }
                Err(_) => {
                    any_invalid_utf8 = true;
                }
            }
        }

        let mut sticky = self.sticky.lock();
        if any_invalid_utf8 {
            *sticky = ResolvedCharset::Gb18030;
        } else if any_valid_multibyte_utf8 {
            // Demote sticky GB18030 immediately when valid multi-byte UTF-8 appears (#15 #4710)
            *sticky = ResolvedCharset::Utf8;
        }
        *sticky
    }

    pub fn decode_name(&self, raw: &[u8], charset: ResolvedCharset) -> String {
        match charset {
            ResolvedCharset::Utf8 => String::from_utf8_lossy(raw).into_owned(),
            ResolvedCharset::Gb18030 | ResolvedCharset::Named(_) => {
                if raw.is_ascii() {
                    return String::from_utf8_lossy(raw).into_owned();
                }
                let (cow, _) = charset.encoding().decode_without_bom_handling(raw);
                cow.into_owned()
            }
        }
    }

    pub(super) fn encode(path: &str, charset: ResolvedCharset) -> SftpString {
        match charset {
            ResolvedCharset::Utf8 => SftpString::from(path.as_bytes()),
            ResolvedCharset::Gb18030 | ResolvedCharset::Named(_) => {
                if path.is_ascii() {
                    return SftpString::from(path.as_bytes());
                }
                let (cow, _, _) = charset.encoding().encode(path);
                SftpString::from(cow.into_owned())
            }
        }
    }

    pub fn checked_name(&self, raw: &[u8], charset: ResolvedCharset) -> Result<String, TransportError> {
        if raw.is_ascii() {
            return Ok(String::from_utf8_lossy(raw).into_owned());
        }
        let decoded = self.decode_name(raw, charset);
        if Self::encode(&decoded, charset).as_bytes() != raw {
            return Err(TransportError::Protocol("Filename cannot round-trip in this encoding".into()));
        }
        Ok(decoded)
    }

    /// Reject a codec change that would silently redirect a path.
    pub fn decode_directory(&self, raw: &[u8]) -> Result<String, TransportError> {
        let charset = self.resolve_for_listing(&[raw]);
        let path = self.checked_name(raw, charset)?;
        if self.encode_path(&path).as_bytes() != raw {
            return Err(TransportError::Protocol("Directory cannot be represented in this encoding".into()));
        }
        Ok(path)
    }

    pub fn encode_path(&self, path: &str) -> SftpString {
        let current = self.current();
        if self.mode != SftpFilenameEncoding::Auto || path.is_ascii() {
            return Self::encode(path, current);
        }
        let mut dirs = self.directories.lock();
        let mut bytes = Vec::new();
        let mut offset = 0;
        for part in path.split_inclusive('/') {
            let parent = &path[..offset];
            let charset = *dirs.entry(parent.to_owned()).or_insert(current);
            bytes.extend_from_slice(Self::encode(part, charset).as_bytes());
            offset += part.len();
        }
        SftpString::from(bytes)
    }
}

/// Format unix permission bits (lower 9 bits) as `rwxr-xr-x`.
pub fn format_unix_permissions(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

pub(super) fn map_sftp_err(err: SftpError) -> TransportError {
    match err {
        SftpError::Status(st) => match st.status_code {
            StatusCode::NoSuchFile => TransportError::NotFound(st.error_message),
            StatusCode::PermissionDenied => TransportError::PermissionDenied(st.error_message),
            code => {
                let label = match code {
                    StatusCode::NoConnection | StatusCode::ConnectionLost => "SFTP connection lost".to_owned(),
                    _ => code.to_string(),
                };
                TransportError::Io(if st.error_message.trim().is_empty() {
                    label
                } else {
                    format!("{label}: {}", st.error_message)
                })
            }
        },
        SftpError::Timeout => TransportError::Timeout("SFTP request timed out".into()),
        other => TransportError::Io(other.to_string()),
    }
}

pub(super) fn kind_from_attrs(attrs: &FileAttributes) -> SftpEntryKind {
    if attrs.is_symlink() {
        SftpEntryKind::Symlink
    } else if attrs.is_dir() {
        SftpEntryKind::Directory
    } else {
        SftpEntryKind::File
    }
}

pub(super) fn join_posix_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

pub(super) fn extract_timeout(size: u64) -> Duration {
    let seconds = if size == 0 {
        600
    } else {
        60 + size.div_ceil(10 * 1024 * 1024).min(18) * 30
    };
    Duration::from_secs(seconds)
}

pub(super) async fn run_extract_tool(
    command: &str,
    args: &[String],
    output: std::process::Stdio,
    timeout: Duration,
) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::process::Stdio;
    let mut child = tokio::process::Command::new(command)
        .args(args)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stderr = child.stderr.take().expect("piped child stderr");
    let drain = async {
        let mut captured = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let count = stderr.read(&mut buf).await?;
            if count == 0 {
                break;
            }
            let take = count.min(65536 - captured.len());
            captured.extend_from_slice(&buf[..take]);
        }
        Ok::<_, Error>(captured)
    };
    let (status, diagnostics) = match tokio::time::timeout(timeout, async {
        tokio::try_join!(child.wait(), drain)
    })
    .await
    {
        Ok(result) => result?,
        Err(_) => {
            let _ = child.kill().await;
            return Err(Error::new(
                ErrorKind::TimedOut,
                format!(
                    "Local extraction timed out after {} seconds",
                    timeout.as_secs()
                ),
            ));
        }
    };
    if !status.success() {
        return Err(Error::other(format!(
            "{command} failed ({status}): {}",
            String::from_utf8_lossy(&diagnostics).trim()
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// RusshSftpSession (`russh-sftp 4.0` over SshClientConnection)
// ---------------------------------------------------------------------------

