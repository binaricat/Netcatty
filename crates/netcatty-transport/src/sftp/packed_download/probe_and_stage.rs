use super::*;

pub const PACKED_OPEN_TIMEOUT: Duration = Duration::from_secs(15);
pub const PACKED_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_PACKED_ENTRIES: usize = 1_000_000;
pub(super) const MAX_ARCHIVE_PATH_LEN: usize = 16_384;

pub(super) const PACKED_PROBE_CMD: &str = "if tar -czf - -C /dev ./null >/dev/null 2>&1; then printf NC_PACK_GZIP; elif tar -cf - -C /dev ./null >/dev/null 2>&1; then printf NC_PACK_TAR; else printf NC_PACK_UNSUPPORTED; fi";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedArchiveFormat {
    Gzip,
    Tar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedDownloadProbe {
    Supported(PackedArchiveFormat),
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedStageOutcome {
    Staged,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedPublishOutcome {
    Completed,
    Conflict,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileIdentity {
    pub(super) dev: u64,
    pub(super) ino: u64,
    pub(super) size: u64,
    pub(super) mtime: Option<SystemTime>,
    pub(super) is_dir: bool,
    pub(super) is_file: bool,
}

impl FileIdentity {
    pub(super) fn from_meta(meta: &Metadata) -> Self {
        #[cfg(unix)]
        let (dev, ino) = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        #[cfg(not(unix))]
        let (dev, ino) = (0u64, 0u64);

        Self {
            dev,
            ino,
            size: meta.len(),
            mtime: meta.modified().ok(),
            is_dir: meta.is_dir(),
            is_file: meta.is_file(),
        }
    }

    pub(super) fn same_inode(&self, other: &Self) -> bool {
        #[cfg(unix)]
        {
            self.dev == other.dev && self.ino == other.ino
        }
        #[cfg(not(unix))]
        {
            let _ = other;
            true
        }
    }
}

pub struct PackedStagedManifest {
    pub(super) entries: Vec<(String, FileIdentity)>,
}

pub(super) fn validate_packed_name(name: &str) -> Result<bool, TransportError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
        || (cfg!(windows) && name.contains('\\'))
    {
        return Err(TransportError::Protocol(
            "Invalid archive path component".into(),
        ));
    }
    if cfg!(windows) {
        let lower = name.to_ascii_lowercase();
        let stem = lower.split('.').next().unwrap_or("");
        let reserved = matches!(
            stem,
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        );
        if reserved
            || name.ends_with([' ', '.'])
            || name
                .chars()
                .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        {
            return Err(TransportError::Protocol(
                "Cannot represent archive path on this filesystem".into(),
            ));
        }
    }
    let unsupported = name
        .chars()
        .any(|c| c == '\\' || ('\x01'..='\x1f').contains(&c) || c == '\u{fffd}');
    Ok(!unsupported)
}

pub(super) fn normalize_archive_path(
    raw_path: &str,
    selected: &HashSet<&str>,
) -> Result<(String, bool), TransportError> {
    if raw_path.len() > MAX_ARCHIVE_PATH_LEN {
        return Err(TransportError::Protocol("Invalid archive path".into()));
    }
    let mut trimmed = raw_path;
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    let relative = trimmed.trim_end_matches('/');
    if relative.is_empty() {
        return Err(TransportError::Protocol("Invalid archive path".into()));
    }
    let parts: Vec<&str> = relative.split('/').collect();
    let mut all_supported = true;
    for part in &parts {
        if !validate_packed_name(part)? {
            all_supported = false;
        }
    }
    if !selected.contains(parts[0]) {
        return Err(TransportError::Protocol(
            "Unexpected path outside the downloaded selection".into(),
        ));
    }
    Ok((relative.to_string(), !all_supported))
}

pub(super) fn posix_dirname(rel: &str) -> &str {
    match rel.rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => parent,
        _ => ".",
    }
}

pub(super) fn posix_join_normalized(parent: &str, link: &str) -> String {
    let mut stack: Vec<&str> = Vec::new();
    let joined = if parent == "." {
        link.to_string()
    } else {
        format!("{parent}/{link}")
    };
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if stack.is_empty() || stack.last() == Some(&"..") {
                    stack.push("..");
                } else {
                    stack.pop();
                }
            }
            seg => stack.push(seg),
        }
    }
    if stack.is_empty() {
        ".".to_string()
    } else {
        stack.join("/")
    }
}

pub(super) fn has_exec_unsupported_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("only one channel")
        || lower.contains("unable to exec")
        || lower.contains("administratively prohibited")
        || lower.contains("not permitted")
        || lower.contains("only sftp")
        || lower.contains("remote command failed")
        || (lower.contains("exec")
            && (lower.contains("fail")
                || lower.contains("deni")
                || lower.contains("unavailable")
                || lower.contains("prohibit")))
}

/// Probe remote SSH capability for packed tar downloads (`packedDownload.cjs:81-85, 547-561`).
pub async fn probe_remote_packed_download(
    ssh_conn: &SshClientConnection,
    single_channel_ssh: bool,
    sudo_mode: bool,
    encoding_utf8: bool,
    names: &[String],
    remote_dir: &str,
    cancel: CancellationToken,
) -> Result<PackedDownloadProbe, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    if names.is_empty()
        || names.len() > 1000
        || names.iter().any(|n| {
            n.is_empty()
                || n == "."
                || n == ".."
                || n.contains('/')
                || n.contains('\0')
                || (cfg!(windows) && n.contains('\\'))
                || n.chars()
                    .any(|c| c == '\\' || (c as u32) <= 0x1f || c == '\u{fffd}')
        })
        || !remote_dir.starts_with('/')
        || remote_dir.chars().any(|c| (c as u32) <= 0x1f)
    {
        return Ok(PackedDownloadProbe::Unsupported);
    }
    let unique_count: HashSet<&str> = names.iter().map(String::as_str).collect();
    if unique_count.len() != names.len() {
        return Err(TransportError::Protocol(
            "Invalid packed download selection".into(),
        ));
    }
    if cfg!(windows)
        || single_channel_ssh
        || ssh_conn.is_single_channel()
        || sudo_mode
        || !encoding_utf8
    {
        return Ok(PackedDownloadProbe::Unsupported);
    }
    match ssh_conn
        .exec_one_shot_with_options(
            PACKED_PROBE_CMD,
            ExecOneShotOptions {
                opening_timeout_ms: Some(PACKED_OPEN_TIMEOUT.as_millis() as u64),
                run_timeout_ms: Some(10_000),
                max_output_bytes: Some(2048),
                cancel: Some(cancel),
                invalidate_on_open_timeout: false,
                invalidate_transport_on_abort: false,
                guard_single_channel_ssh: true,
                stdin: None,
            },
        )
        .await
    {
        Ok(out) => match out.stdout.trim() {
            "NC_PACK_GZIP" => Ok(PackedDownloadProbe::Supported(PackedArchiveFormat::Gzip)),
            "NC_PACK_TAR" => Ok(PackedDownloadProbe::Supported(PackedArchiveFormat::Tar)),
            _ => Ok(PackedDownloadProbe::Unsupported),
        },
        Err(TransportError::Cancelled) => Err(TransportError::Cancelled),
        Err(TransportError::Unsupported(_)) => Ok(PackedDownloadProbe::Unsupported),
        Err(err) if has_exec_unsupported_error(&err.to_string()) => {
            Ok(PackedDownloadProbe::Unsupported)
        }
        Err(err) => Err(err),
    }
}

/// Build the remote `tar` command streaming stdout (`packedDownload.cjs:571-572`).
pub fn build_remote_packed_tar_command(
    remote_dir: &str,
    names: &[String],
    format: PackedArchiveFormat,
) -> Result<String, TransportError> {
    let dir_q = shell_quote_path(remote_dir, "utf-8")?;
    let flag = match format {
        PackedArchiveFormat::Gzip => "-czf -",
        PackedArchiveFormat::Tar => "-cf -",
    };
    let mut quoted_items = Vec::with_capacity(names.len());
    for name in names {
        quoted_items.push(shell_quote_path(&format!("./{name}"), "utf-8")?);
    }
    Ok(format!(
        "cd {dir_q} && export COPYFILE_DISABLE=1 && exec tar {flag} {}",
        quoted_items.join(" ")
    ))
}

pub(super) struct TrailerTrackingReader<R> {
    pub(super) inner: R,
    pub(super) total_bytes: u64,
    pub(super) tail: Vec<u8>,
}

impl<R: Read> TrailerTrackingReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            total_bytes: 0,
            tail: Vec::with_capacity(1024),
        }
    }
}

impl<R: Read> Read for TrailerTrackingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.total_bytes = self.total_bytes.saturating_add(n as u64);
            let slice = &buf[..n];
            if slice.len() >= 1024 {
                self.tail.clear();
                self.tail.extend_from_slice(&slice[slice.len() - 1024..]);
            } else {
                let overflow = (self.tail.len() + slice.len()).saturating_sub(1024);
                if overflow > 0 {
                    self.tail.drain(..overflow);
                }
                self.tail.extend_from_slice(slice);
            }
        }
        Ok(n)
    }
}

pub(super) fn is_valid_intra_selection_symlink(
    parent: &str,
    link: &str,
    selected: &HashSet<&str>,
) -> Result<bool, TransportError> {
    if link.is_empty() || link.contains('\0') {
        return Err(TransportError::Protocol(
            "Unsafe symbolic link in packed download".into(),
        ));
    }
    if parent == "." {
        return Ok(false);
    }
    let starts_drive = link.as_bytes().get(1) == Some(&b':')
        && link.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    if link.starts_with('/')
        || starts_drive
        || (cfg!(windows) && link.chars().any(|c| c == '\\' || ('\x01'..='\x1f').contains(&c)))
    {
        return Err(TransportError::Protocol(
            "Unsafe symbolic link in packed download".into(),
        ));
    }
    let resolved = posix_join_normalized(parent, link);
    let top = resolved.split('/').next().unwrap_or("");
    if !selected.contains(top) {
        return Err(TransportError::Protocol(
            "Unsafe symbolic link in packed download".into(),
        ));
    }
    if link.split('/').any(|s| s == "..")
        || link
            .chars()
            .any(|c| c == '\\' || ('\x01'..='\x1f').contains(&c) || c == '\u{fffd}')
    {
        return Ok(false);
    }
    Ok(true)
}

/// Validate and extract a received packed archive into `stage_dir`, enforcing the two
/// terminal 512-byte zero blocks, gzip CRC (when gzipped), entry path boundaries, and
/// symlink safety (`packedDownload.cjs:219-331`).
pub async fn extract_packed_archive_staged(
    archive_path: &Path,
    stage_dir: &Path,
    format: PackedArchiveFormat,
    selected_names: &[String],
    cancel: CancellationToken,
) -> Result<(PackedStageOutcome, Option<PackedStagedManifest>), TransportError> {
    let archive = archive_path.to_path_buf();
    let stage = stage_dir.to_path_buf();
    let names = selected_names.to_vec();

    tokio::task::spawn_blocking(move || {
        extract_packed_archive_sync(&archive, &stage, format, &names, &cancel)
    })
    .await
    .map_err(|e| TransportError::Io(e.to_string()))?
}

pub(super) fn extract_packed_archive_sync(
    archive_path: &Path,
    stage_dir: &Path,
    format: PackedArchiveFormat,
    selected_names: &[String],
    cancel: &CancellationToken,
) -> Result<(PackedStageOutcome, Option<PackedStagedManifest>), TransportError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SeenKind {
        File,
        Directory,
        Symlink,
    }

    let selected: HashSet<&str> = selected_names.iter().map(String::as_str).collect();
    let mut seen: HashMap<String, SeenKind> = HashMap::new();
    let mut manifest: Option<Vec<(String, FileIdentity)>> =
        (selected_names.len() > 1).then(Vec::new);
    let mut requires_regular_download = false;

    let file = BufReader::new(File::open(archive_path)?);
    let reader: Box<dyn Read> = match format {
        PackedArchiveFormat::Gzip => Box::new(GzDecoder::new(file)),
        PackedArchiveFormat::Tar => Box::new(file),
    };
    let tracker = TrailerTrackingReader::new(reader);
    let mut archive = tar::Archive::new(tracker);

    let mut buf = [0u8; 64 * 1024];
    {
        let mut entries = archive
            .entries()
            .map_err(|e| TransportError::Io(format!("Incomplete packed download: {e}")))?;

        while let Some(next_res) = entries.next() {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            let mut entry = next_res
                .map_err(|e| TransportError::Io(format!("Incomplete packed download: {e}")))?;
            let raw_path = entry
                .header()
                .path()
                .map_err(|e| TransportError::Protocol(format!("Invalid archive path: {e}")))?
                .to_string_lossy()
                .into_owned();
            let (relative, unsupported_name) = normalize_archive_path(&raw_path, &selected)?;
            let parent = posix_dirname(&relative);
            if seen.contains_key(&relative)
                || (parent != "." && seen.get(parent) != Some(&SeenKind::Directory))
            {
                return Err(TransportError::Protocol(format!(
                    "Duplicate archive entry or unsafe parent: {relative}"
                )));
            }
            if seen.len() >= MAX_PACKED_ENTRIES {
                return Err(TransportError::Protocol(
                    "Packed download exceeds supported archive limits".into(),
                ));
            }
            if unsupported_name {
                requires_regular_download = true;
            }

            let entry_type = entry.header().entry_type();
            let expected_size = entry
                .header()
                .size()
                .map_err(|_| TransportError::Protocol("Invalid archive entry size".into()))?;
            #[cfg(unix)]
            let mode = entry.header().mode().unwrap_or(0o600);
            let mtime = entry
                .header()
                .mtime()
                .ok()
                // Epoch is a real timestamp in reproducible archives. Skip
                // invalid dates just like tar-stream + Number.isFinite(+date).
                .filter(|&s| s <= 8_640_000_000_000)
                .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s)));
            let dest = stage_dir.join(&relative);

            match entry_type {
                tar::EntryType::Regular | tar::EntryType::Continuous => {
                    if requires_regular_download {
                        let mut read_bytes = 0u64;
                        loop {
                            if cancel.is_cancelled() {
                                return Err(TransportError::Cancelled);
                            }
                            let n = entry.read(&mut buf)?;
                            if n == 0 {
                                break;
                            }
                            read_bytes = read_bytes.saturating_add(n as u64);
                        }
                        if read_bytes != expected_size {
                            return Err(TransportError::Io(format!(
                                "Incomplete archived file: {relative}"
                            )));
                        }
                    } else {
                        let mut opts = OpenOptions::new();
                        opts.write(true).create_new(true);
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::OpenOptionsExt;
                            opts.mode(0o600 | (mode & 0o177));
                        }
                        let mut out = opts.open(&dest)?;
                        let mut written = 0u64;
                        loop {
                            if cancel.is_cancelled() {
                                return Err(TransportError::Cancelled);
                            }
                            let n = entry.read(&mut buf)?;
                            if n == 0 {
                                break;
                            }
                            out.write_all(&buf[..n])?;
                            written = written.saturating_add(n as u64);
                        }
                        out.flush()?;
                        if let Some(ts) = mtime {
                            let times = std::fs::FileTimes::new().set_accessed(ts).set_modified(ts);
                            let _ = out.set_times(times);
                        }
                        drop(out);
                        let meta = std::fs::symlink_metadata(&dest)?;
                        if meta.len() != expected_size || written != expected_size {
                            return Err(TransportError::Io(format!(
                                "Incomplete archived file: {relative}"
                            )));
                        }
                        if let Some(ref mut m) = manifest {
                            m.push((relative.clone(), FileIdentity::from_meta(&meta)));
                        }
                    }
                    seen.insert(relative, SeenKind::File);
                }
                tar::EntryType::Directory => {
                    if expected_size != 0 {
                        return Err(TransportError::Protocol(
                            "Invalid non-file archive entry".into(),
                        ));
                    }
                    if !requires_regular_download {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::DirBuilderExt;
                            std::fs::DirBuilder::new().mode(0o700).create(&dest)?;
                        }
                        #[cfg(not(unix))]
                        std::fs::create_dir(&dest)?;
                        if let Some(ref mut m) = manifest {
                            let meta = std::fs::symlink_metadata(&dest)?;
                            m.push((relative.clone(), FileIdentity::from_meta(&meta)));
                        }
                    }
                    seen.insert(relative, SeenKind::Directory);
                }
                tar::EntryType::Link => {
                    if expected_size != 0 {
                        return Err(TransportError::Protocol(
                            "Invalid non-file archive entry".into(),
                        ));
                    }
                    let raw_link = entry
                        .header()
                        .link_name()
                        .map_err(|_| {
                            TransportError::Protocol(format!(
                                "Unsafe hard link in packed download: {relative}"
                            ))
                        })?
                        .ok_or_else(|| {
                            TransportError::Protocol(format!(
                                "Unsafe hard link in packed download: {relative}"
                            ))
                        })?
                        .to_string_lossy()
                        .into_owned();
                    let (target, unsupported_target) =
                        normalize_archive_path(&raw_link, &selected)?;
                    if seen.get(&target) != Some(&SeenKind::File) {
                        return Err(TransportError::Protocol(format!(
                            "Unsafe hard link in packed download: {relative}"
                        )));
                    }
                    if unsupported_target {
                        requires_regular_download = true;
                    }
                    if !requires_regular_download {
                        std::fs::hard_link(stage_dir.join(&target), &dest)?;
                        if let Some(ref mut m) = manifest {
                            let meta = std::fs::symlink_metadata(&dest)?;
                            m.push((relative.clone(), FileIdentity::from_meta(&meta)));
                        }
                    }
                    seen.insert(relative, SeenKind::File);
                }
                tar::EntryType::Symlink => {
                    if expected_size != 0 {
                        return Err(TransportError::Protocol(
                            "Invalid non-file archive entry".into(),
                        ));
                    }
                    let link = entry
                        .header()
                        .link_name()
                        .map_err(|_| {
                            TransportError::Protocol(format!(
                                "Unsafe symbolic link in packed download: {relative}"
                            ))
                        })?
                        .ok_or_else(|| {
                            TransportError::Protocol(format!(
                                "Unsafe symbolic link in packed download: {relative}"
                            ))
                        })?
                        .to_string_lossy()
                        .into_owned();

                    if !is_valid_intra_selection_symlink(parent, &link, &selected)? {
                        requires_regular_download = true;
                        seen.insert(relative, SeenKind::Symlink);
                        continue;
                    }
                    if !requires_regular_download {
                        #[cfg(unix)]
                        std::os::unix::fs::symlink(&link, &dest)?;
                        #[cfg(not(unix))]
                        {
                            let _ = (&link, &dest);
                            requires_regular_download = true;
                        }
                        if !requires_regular_download {
                            if let Some(ref mut m) = manifest {
                                let meta = std::fs::symlink_metadata(&dest)?;
                                m.push((relative.clone(), FileIdentity::from_meta(&meta)));
                            }
                        }
                    }
                    seen.insert(relative, SeenKind::Symlink);
                }
                _ => {
                    return Err(TransportError::Protocol(format!(
                        "Unsupported special file in packed download: {relative}"
                    )));
                }
            }
        }
    }

    // Drain any remaining EOF zero blocks & verify gzip CRC trailer
    let mut tracker = archive.into_inner();
    loop {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let n = tracker
            .read(&mut buf)
            .map_err(|e| TransportError::Io(format!("Incomplete packed download: {e}")))?;
        if n == 0 {
            break;
        }
    }

    if tracker.total_bytes % 512 != 0
        || tracker.tail.len() != 1024
        || tracker.tail.iter().any(|&b| b != 0)
        || selected_names.iter().any(|n| !seen.contains_key(n))
    {
        return Err(TransportError::Io("Incomplete packed download".into()));
    }

    if requires_regular_download {
        return Ok((PackedStageOutcome::Unsupported, None));
    }

    Ok((
        PackedStageOutcome::Staged,
        manifest.map(|entries| PackedStagedManifest { entries }),
    ))
}

