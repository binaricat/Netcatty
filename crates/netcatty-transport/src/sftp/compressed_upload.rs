//! Compressed folder upload pipeline (`electron/bridges/compressUploadBridge.cjs`).
//!
//! Stages a local folder into a temporary `.tar.gz` archive (excluding macOS metadata
//! files and self-excluding the output archive if placed inside the source tree),
//! uploads the archive, and extracts it atomically on the remote SSH host using a
//! deterministic `.stage` / `.backup` shell transaction with `trap`-guarded rollback.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::sftp::TransferController;
use crate::ssh::SshClientConnection;
use crate::types::{ExecOneShotOptions, TransportError};

const REMOTE_BASENAME_MAX: usize = 255;
pub const REMOTE_TAR_PROBE_TIMEOUT_MS: u64 = 15_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressedArchiveStats {
    pub archive_bytes: u64,
    pub source_bytes: u64,
    pub file_count: u64,
}

fn escape_shell_arg(arg: &str) -> Result<String, TransportError> {
    if arg.contains('\0') {
        return Err(TransportError::Protocol(
            "Shell argument contains NUL byte".into(),
        ));
    }
    let escaped = arg.replace('\'', "'\\''");
    Ok(format!("'{escaped}'"))
}

fn clip_utf8_bytes(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let mut clipped = String::new();
    for ch in raw.chars() {
        if clipped.len() + ch.len_utf8() > max_bytes {
            break;
        }
        clipped.push(ch);
    }
    if clipped.is_empty() {
        "upload".to_string()
    } else {
        clipped
    }
}

fn join_posix(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

/// Build a hidden, unique, deterministic remote archive path bounded to 255 bytes
/// (`compressUploadBridge.cjs:buildRemoteArchivePath`, `11c2-026`).
pub fn build_remote_archive_path(
    target_dir: &str,
    folder_name: &str,
    compression_id: &str,
) -> String {
    let raw_sanitized: String = folder_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let sanitized = if raw_sanitized.is_empty() {
        "upload".to_string()
    } else {
        raw_sanitized
    };
    let mut hasher = Sha256::new();
    hasher.update(compression_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(target_dir.as_bytes());
    hasher.update(b"\0");
    hasher.update(folder_name.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let hash16 = &digest[..16];
    // "." (1) + base + ".netcatty-" (10) + 16 hex + ".tar.gz" (7) = 34 overhead
    let base = clip_utf8_bytes(&sanitized, REMOTE_BASENAME_MAX.saturating_sub(34));
    let filename = format!(".{base}.netcatty-{hash16}.tar.gz");
    join_posix(target_dir, &filename)
}

/// Dynamic remote extraction timeout matching `compressUploadBridge.cjs:612-619`:
/// `min(600s, max(60s, 60s + ceil(archive_size / 10 MiB) * 30s))`.
pub fn compressed_extract_timeout(archive_size: Option<u64>) -> Duration {
    let base_ms: u64 = 60_000;
    let max_ms: u64 = 600_000;
    let size_ms = archive_size
        .filter(|&s| s > 0)
        .map_or(0, |s| s.div_ceil(10 * 1024 * 1024) * 30_000);
    Duration::from_millis(base_ms.saturating_add(size_ms).clamp(base_ms, max_ms))
}

/// Build the POSIX sh atomic extraction transaction script
/// (`compressUploadBridge.cjs:25-100`, `11c2-015`, `11c2-034`, `11c2-039`).
fn extraction_commands(
    attempt: uuid::Uuid,
    archive_path: &str,
    target_dir: &str,
    folder_name: &str,
) -> Result<(String, String), TransportError> {
    let slash_normalized = folder_name.replace('\\', "/");
    let normalized_folder = slash_normalized
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if normalized_folder.is_empty()
        || normalized_folder == "."
        || normalized_folder == ".."
        || normalized_folder.chars().any(|c| c <= '\x1f' || c == '\x7f')
    {
        return Err(TransportError::Protocol(
            "Invalid compressed upload folder name".into(),
        ));
    }

    let suffix = attempt.simple();

    let stage_dir = join_posix(target_dir, &format!(".netcatty-compress-{suffix}.stage"));
    let backup_dir = join_posix(&stage_dir, &format!(".backup-{suffix}"));
    let final_dir = join_posix(target_dir, normalized_folder);
    let staged_final_dir = join_posix(&stage_dir, normalized_folder);

    let archive_q = escape_shell_arg(archive_path)?;
    let stage_q = escape_shell_arg(&stage_dir)?;
    let backup_q = escape_shell_arg(&backup_dir)?;
    let final_q = escape_shell_arg(&final_dir)?;
    let staged_final_q = escape_shell_arg(&staged_final_dir)?;

    let paths = [
        "set -e".to_string(),
        format!("archive={archive_q}"),
        format!("stage={stage_q}"),
        format!("backup={backup_q}"),
        format!("final={final_q}"),
        format!("staged_final={staged_final_q}"),
    ].join("\n");
    let prepare = [
        paths.clone(),
        "mkdir -m 700 -- \"$stage\"".to_string(),
        // A retry can reuse the transfer ID. Never unlink its archive after tar returns.
        format!("mv -- \"$archive\" \"$stage/.archive-{suffix}\""),
        format!("archive=\"$stage/.archive-{suffix}\""),
        "rollback_compressed_upload() {".to_string(),
        "  status=$1".to_string(),
        "  trap - EXIT".to_string(),
        "  trap '' HUP INT TERM".to_string(),
        // A pathname cannot prove ownership or exclude a writer after interruption.
        "  printf 'Upload interrupted. Temporary files may remain at %s; verify before removal.\\n' \"$stage\" >&2 || true".to_string(),
        "  exit \"$status\"".to_string(),
        "}".to_string(),
        "trap 'rollback_compressed_upload $?' EXIT".to_string(),
        "trap 'rollback_compressed_upload 129' HUP".to_string(),
        "trap 'rollback_compressed_upload 130' INT".to_string(),
        "trap 'rollback_compressed_upload 143' TERM".to_string(),
        "if [ -L \"$final\" ]; then echo 'Refusing to replace a symlink target' >&2; exit 1; fi".to_string(),
        "if [ -e \"$final\" ]; then".to_string(),
        "  cp -a -- \"$final\" \"$staged_final\"".to_string(),
        // Compare against the exact pre-overlay copy, never a second read of the live tree.
        format!("  cp -Rp -- \"$staged_final\" \"$stage/.base-{suffix}\""),
        "else".to_string(),
        format!("  mkdir -- \"$stage/.absent-{suffix}\""),
        "fi".to_string(),
        "tar -xzf \"$archive\" -C \"$stage\" --exclude='._*' --exclude='.DS_Store'".to_string(),
        "if [ ! -d \"$staged_final\" ]; then echo 'Compressed archive did not contain the expected folder' >&2; exit 1; fi".to_string(),
        format!("mkdir -- \"$stage/.ready-{suffix}\""),
        "trap - EXIT HUP INT TERM".to_string(),
    ]
    .join("\n");
    // This detects content races, not writes through open descriptors after the last check.
    let publish = format!(r#"{paths}
[ ! -L "$stage" ] && [ ! -L "$staged_final" ] && [ -d "$staged_final" ] || exit 1
[ -d "$stage/.ready-{suffix}" ] || exit 1
mkdir -- "$stage/.publishing-{suffix}"
trap '' HUP INT TERM
conflict() {{ echo 'Upload conflict: destination changed or could not be verified. Check the destination before retrying.' >&2; exit 1; }}
# BSD mv -n can nest the source inside a directory created after the check.
# Darwin's RENAME_EXCL (0x4) treats the destination as an exact path.
platform=$(uname -s) || conflict
move_exclusive() {{
  if [ "$platform" = Darwin ]; then
    python3 -IS -c 'import ctypes, os, sys
rename = ctypes.CDLL(None).renamex_np
rename.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint)
sys.exit(rename(os.fsencode(sys.argv[1]), os.fsencode(sys.argv[2]), 4) != 0)' "$1" "$2" || return 1
  else
    mv -Tn -- "$1" "$2" || return 1
  fi
  [ ! -e "$1" ] && [ ! -L "$1" ] && [ -d "$2" ] && [ ! -L "$2" ]
}}
base="$stage/.base-{suffix}"
unchanged() {{
  [ -d "$1" ] && [ ! -L "$1" ] && [ -d "$base" ] && [ ! -L "$base" ] &&
    diff -qr --no-dereference -- "$base" "$1" >/dev/null 2>&1 || conflict
}}
[ ! -L "$backup" ] && [ ! -e "$backup" ] || conflict
if [ -d "$stage/.absent-{suffix}" ]; then
  [ ! -e "$final" ] && [ ! -L "$final" ] || conflict
else
  unchanged "$final"
  move_exclusive "$final" "$backup" || conflict
  trap 'move_exclusive "$backup" "$final" || true; if [ -e "$backup" ] || [ -L "$backup" ]; then echo "Original retained at $backup" >&2; fi' EXIT
  unchanged "$backup"
fi
move_exclusive "$staged_final" "$final" || conflict
trap - EXIT"#);
    Ok((prepare, publish))
}

/// Probe whether `tar --version` is available on the remote SSH endpoint
/// (`compressUploadBridge.cjs:464-486`). Never opens a channel on single-channel SSH.
pub async fn probe_remote_tar_available(
    ssh_conn: &SshClientConnection,
    cancel: CancellationToken,
) -> Result<bool, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    if ssh_conn.is_single_channel() || ssh_conn.is_disconnected() {
        return Ok(false);
    }
    match ssh_conn
        .exec_one_shot_with_options(
            "tar --version",
            ExecOneShotOptions {
                opening_timeout_ms: Some(REMOTE_TAR_PROBE_TIMEOUT_MS),
                run_timeout_ms: Some(REMOTE_TAR_PROBE_TIMEOUT_MS),
                max_output_bytes: Some(16 * 1024),
                cancel: Some(cancel),
                invalidate_on_open_timeout: false,
                invalidate_transport_on_abort: false,
                guard_single_channel_ssh: true,
                stdin: None,
            },
        )
        .await
    {
        Ok(out) => Ok(out.exit_code == 0 && !out.stdout.trim().is_empty()),
        Err(TransportError::Cancelled) => Err(TransportError::Cancelled),
        Err(_) => Ok(false),
    }
}

fn is_excluded_tar_entry(name: &str) -> bool {
    name == ".DS_Store"
        || name == ".Spotlight-V100"
        || name == ".Trashes"
        || name.starts_with("._")
}

struct PartialArchiveGuard {
    path: Option<PathBuf>,
}

impl PartialArchiveGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }
    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for PartialArchiveGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn set_tar_header_meta(header: &mut tar::Header, meta: &std::fs::Metadata) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        header.set_mode(meta.permissions().mode() & 0o7777);
    }
    #[cfg(not(unix))]
    {
        header.set_mode(if meta.is_dir() { 0o755 } else { 0o644 });
    }
    if let Ok(mtime) = meta.modified() {
        if let Ok(secs) = mtime.duration_since(std::time::UNIX_EPOCH) {
            header.set_mtime(secs.as_secs());
        }
    }
}

/// Compress `folder_path` into `output_path` (`.tar.gz`) in pure Rust while honoring
/// `TransferController` pause/cancel and emitting byte progress (`compressUploadBridge.cjs:491-583`).
pub async fn compress_folder_to_tar_gz<F>(
    folder_path: &Path,
    output_path: &Path,
    controller: TransferController,
    mut on_progress: F,
) -> Result<CompressedArchiveStats, TransportError>
where
    F: FnMut(u64, u64) + Send + 'static,
{
    let folder = folder_path.to_path_buf();
    let output = output_path.to_path_buf();
    let cancel = controller.cancel_token();
    let (tx, rx) = async_channel::bounded::<(u64, u64)>(32);

    let progress_task = tokio::spawn(async move {
        while let Ok((processed, total)) = rx.recv().await {
            on_progress(processed, total);
        }
    });

    let runtime = tokio::runtime::Handle::current();
    let res = tokio::task::spawn_blocking(move || -> Result<CompressedArchiveStats, TransportError> {
        let root_meta = std::fs::metadata(&folder)?;
        if !root_meta.is_dir() {
            return Err(TransportError::Protocol(format!(
                "Compressed upload source is not a directory: {}",
                folder.display()
            )));
        }
        let folder_name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| {
                TransportError::Protocol("Invalid local folder name for compressed upload".into())
            })?
            .to_string();

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let canonical_output = std::fs::canonicalize(output.parent().unwrap_or(Path::new(".")))
            .ok()
            .and_then(|p| output.file_name().map(|f| p.join(f)));

        #[derive(Clone)]
        enum TarItemKind {
            Dir,
            File(u64),
            Symlink(PathBuf),
        }
        struct TarItem {
            abs_path: PathBuf,
            rel_archive_path: String,
            meta: std::fs::Metadata,
            kind: TarItemKind,
        }

        let mut items = Vec::new();
        let mut total_source_bytes: u64 = 0;
        let mut file_count: u64 = 0;
        items.push(TarItem {
            abs_path: folder.clone(),
            rel_archive_path: folder_name.clone(),
            meta: root_meta,
            kind: TarItemKind::Dir,
        });

        let mut queue = VecDeque::new();
        queue.push_back((folder.clone(), folder_name.clone()));

        while let Some((dir_abs, dir_rel)) = queue.pop_front() {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if controller.is_paused() {
                runtime.block_on(controller.wait_if_paused())?;
            }
            let mut children: Vec<(String, PathBuf)> = std::fs::read_dir(&dir_abs)?
                .flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect();
            children.sort_by(|a, b| a.0.cmp(&b.0));

            for (child_name, child_path) in children {
                if is_excluded_tar_entry(&child_name) {
                    continue;
                }
                if let Some(ref out_canon) = canonical_output {
                    if std::fs::canonicalize(&child_path).ok().as_ref() == Some(out_canon)
                        || child_path == output
                    {
                        continue;
                    }
                }
                let meta = std::fs::symlink_metadata(&child_path)?;
                let rel_path = format!("{dir_rel}/{child_name}");
                if meta.file_type().is_symlink() {
                    let target = std::fs::read_link(&child_path)?;
                    items.push(TarItem {
                        abs_path: child_path,
                        rel_archive_path: rel_path,
                        meta,
                        kind: TarItemKind::Symlink(target),
                    });
                } else if meta.is_dir() {
                    items.push(TarItem {
                        abs_path: child_path.clone(),
                        rel_archive_path: rel_path.clone(),
                        meta,
                        kind: TarItemKind::Dir,
                    });
                    queue.push_back((child_path, rel_path));
                } else if meta.is_file() {
                    let sz = meta.len();
                    total_source_bytes = total_source_bytes.saturating_add(sz);
                    file_count += 1;
                    items.push(TarItem {
                        abs_path: child_path,
                        rel_archive_path: rel_path,
                        meta,
                        kind: TarItemKind::File(sz),
                    });
                }
            }
        }

        let mut cleanup_guard = PartialArchiveGuard::new(output.clone());
        let out_file = {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            opts.open(&output)?
        };
        let encoder = GzEncoder::new(out_file, Compression::default());
        let mut builder = tar::Builder::new(encoder);
        builder.follow_symlinks(false);

        let mut processed_bytes: u64 = 0;
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        let mut copy_buf = vec![0u8; 64 * 1024];

        for item in items {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if controller.is_paused() {
                runtime.block_on(controller.wait_if_paused())?;
            }
            let mut header = tar::Header::new_gnu();
            set_tar_header_meta(&mut header, &item.meta);

            match item.kind {
                TarItemKind::Dir => {
                    header.set_entry_type(tar::EntryType::Directory);
                    header.set_size(0);
                    builder
                        .append_data(&mut header, &item.rel_archive_path, std::io::empty())
                        .map_err(|e| TransportError::Io(e.to_string()))?;
                }
                TarItemKind::Symlink(target) => {
                    header.set_entry_type(tar::EntryType::Symlink);
                    header.set_size(0);
                    builder
                        .append_link(&mut header, &item.rel_archive_path, target)
                        .map_err(|e| TransportError::Io(e.to_string()))?;
                }
                TarItemKind::File(sz) => {
                    header.set_entry_type(tar::EntryType::Regular);
                    header.set_size(sz);
                    let mut src = File::open(&item.abs_path)?;
                    // Stream chunked reads through a pipe or `append_file` if small;
                    // for clean pause/cancel mid-large-file, stage or stream via tar::Header + Read adapter.
                    struct CancellableReader<'a> {
                        file: &'a mut File,
                        buf: &'a mut [u8],
                        pending: usize,
                        offset: usize,
                        cancel: &'a CancellationToken,
                        controller: &'a TransferController,
                        runtime: &'a tokio::runtime::Handle,
                        processed: &'a mut u64,
                        total: u64,
                        last_emit: &'a mut Instant,
                        tx: &'a async_channel::Sender<(u64, u64)>,
                    }
                    impl<'a> std::io::Read for CancellableReader<'a> {
                        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                            if self.cancel.is_cancelled() {
                                return Err(std::io::Error::new(
                                    std::io::ErrorKind::Interrupted,
                                    "cancelled",
                                ));
                            }
                            if self.controller.is_paused() {
                                self.runtime
                                    .block_on(self.controller.wait_if_paused())
                                    .map_err(|_| {
                                        std::io::Error::new(
                                            std::io::ErrorKind::Interrupted,
                                            "cancelled",
                                        )
                                    })?;
                            }
                            if self.offset >= self.pending {
                                self.pending = self.file.read(self.buf)?;
                                self.offset = 0;
                                if self.pending == 0 {
                                    return Ok(0);
                                }
                            }
                            let n = (self.pending - self.offset).min(out.len());
                            out[..n].copy_from_slice(&self.buf[self.offset..self.offset + n]);
                            self.offset += n;
                            *self.processed = self.processed.saturating_add(n as u64);
                            if self.last_emit.elapsed() >= Duration::from_millis(120) {
                                *self.last_emit = Instant::now();
                                let _ = self.tx.try_send((*self.processed, self.total));
                            }
                            Ok(n)
                        }
                    }

                    let mut reader = CancellableReader {
                        file: &mut src,
                        buf: &mut copy_buf,
                        pending: 0,
                        offset: 0,
                        cancel: &cancel,
                        controller: &controller,
                        runtime: &runtime,
                        processed: &mut processed_bytes,
                        total: total_source_bytes,
                        last_emit: &mut last_emit,
                        tx: &tx,
                    };
                    if let Err(err) = builder.append_data(&mut header, &item.rel_archive_path, &mut reader) {
                        if cancel.is_cancelled() {
                            return Err(TransportError::Cancelled);
                        }
                        return Err(TransportError::Io(err.to_string()));
                    }
                }
            }
        }

        let encoder = builder
            .into_inner()
            .map_err(|e| TransportError::Io(e.to_string()))?;
        let mut finished_file = encoder
            .finish()
            .map_err(|e| TransportError::Io(e.to_string()))?;
        finished_file.flush()?;
        drop(finished_file);

        let archive_bytes = std::fs::metadata(&output)?.len();
        cleanup_guard.disarm();
        let _ = tx.try_send((total_source_bytes, total_source_bytes));
        Ok(CompressedArchiveStats {
            archive_bytes,
            source_bytes: total_source_bytes,
            file_count,
        })
    })
    .await
    .map_err(|e| TransportError::Io(e.to_string()))?;

    let _ = progress_task.await;
    res
}

#[must_use]
pub enum ExtractionOutcome {
    Completed,
    CancelledWithoutResult,
    CancelledBeforePublish,
}

/// Run the atomic remote tar.gz extraction transaction over `ssh_conn` (`compressUploadBridge.cjs:592-644`),
/// enforcing the single-channel SSH guard, dynamic size-based timeout, cancellation, and
/// retention of unverified staging data on interruption.
pub async fn extract_compressed_upload_atomic(
    attempt: uuid::Uuid,
    ssh_conn: &SshClientConnection,
    archive_path: &str,
    target_dir: &str,
    folder_name: &str,
    archive_size: Option<u64>,
    cancel: CancellationToken,
    begin_publish: impl FnOnce() -> bool,
) -> Result<ExtractionOutcome, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    if ssh_conn.is_single_channel() {
        return Err(TransportError::Unsupported(
            "This host is configured for single-channel SSH. Compressed extraction cannot open a shell on the file-transfer login."
                .into(),
        ));
    }

    let (command, publish) = extraction_commands(attempt, archive_path, target_dir, folder_name)?;
    let timeout = compressed_extract_timeout(archive_size);
    let out = match ssh_conn
        .exec_bounded_detailed(
            &command,
            crate::ssh::bounded_exec::BoundedExecOptions {
                opening_timeout: Duration::from_secs(15),
                run_timeout: timeout,
                max_output_bytes: 64 * 1024,
                cancel: Some(cancel.clone()),
                invalidate_on_open_timeout: false,
                invalidate_transport_on_abort: false,
                stdin: None,
                discard_stdout: true,
                require_exit_status: true,
            },
        )
        .await
    {
        Ok(out) => out,
        Err(err) if err.aborted_in_flight => return Ok(ExtractionOutcome::CancelledWithoutResult),
        Err(err) => return Err(err.into()),
    };

    if out.exit_code.unwrap_or(0) != 0 {
        let stderr = out.stderr.trim();
        return Err(TransportError::Io(if stderr.is_empty() {
            format!("Remote extraction failed (exit code {:?})", out.exit_code)
        } else {
            format!("Remote extraction failed: {stderr}")
        }));
    }

    // Only the client can authorize publication. A detached tar never receives this command.
    if cancel.is_cancelled() || !begin_publish() {
        return Ok(ExtractionOutcome::CancelledBeforePublish);
    }
    let result = ssh_conn.exec_bounded(&publish, crate::ssh::bounded_exec::BoundedExecOptions {
        opening_timeout: Duration::from_secs(15),
        run_timeout: timeout,
        max_output_bytes: 64 * 1024,
        cancel: None,
        invalidate_on_open_timeout: false,
        invalidate_transport_on_abort: false,
        stdin: None,
        discard_stdout: true,
        require_exit_status: true,
    }).await.map_err(|e| TransportError::Io(format!("Remote publication unconfirmed: {e}")))?;
    if result.exit_code != Some(0) {
        return Err(TransportError::Io(format!("Remote publication failed: {}", result.stderr.trim())));
    }

    Ok(ExtractionOutcome::Completed)
}

/// Fast server-side directory copy (`cp -ra`) for same-host remote-to-remote directory copies
/// (`transferBridge.cjs:8203-8326`). Returns `Ok(true)` if copied server-side, `Ok(false)` if
/// unsupported on this server (single-channel, Windows OpenSSH, missing `cp -a`) so caller falls
/// back cleanly to recursive SFTP walk.
pub async fn same_host_copy_directory(
    ssh_conn: &SshClientConnection,
    src_dir: &str,
    dst_dir: &str,
    cancel: CancellationToken,
) -> Result<bool, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    if ssh_conn.is_single_channel()
        || ssh_conn.is_disconnected()
        || crate::ssh::is_windows_ssh_banner(&ssh_conn.remote_ssh_version_banner())
    {
        return Ok(false);
    }
    let src_dot = format!("{}/.", src_dir.trim_end_matches('/'));
    let src_q = escape_shell_arg(&src_dot)?;
    let dst_q = escape_shell_arg(dst_dir)?;
    let cmd = format!("mkdir -p -- {dst_q} && cp -ra -- {src_q} {dst_q}/");
    match ssh_conn
        .exec_bounded(
            &cmd,
            crate::ssh::bounded_exec::BoundedExecOptions {
                opening_timeout: Duration::from_secs(15),
                run_timeout: Duration::from_secs(10 * 60),
                max_output_bytes: 16 * 1024,
                cancel: Some(cancel),
                invalidate_on_open_timeout: false,
                invalidate_transport_on_abort: false,
                stdin: None,
                discard_stdout: true,
                require_exit_status: true,
            },
        )
        .await
    {
        Ok(out) if out.exit_code == Some(0) => Ok(true),
        Ok(out) => {
            let err_lower = out.stderr.to_ascii_lowercase();
            if out.exit_code == Some(127)
                || err_lower.contains("illegal option")
                || err_lower.contains("invalid option")
                || err_lower.contains("unrecognized option")
            {
                Ok(false)
            } else {
                Err(TransportError::Io(if out.stderr.trim().is_empty() {
                    format!("Server-side cp failed (exit {:?})", out.exit_code)
                } else {
                    out.stderr.trim().to_string()
                }))
            }
        }
        Err(TransportError::Cancelled) => Err(TransportError::Cancelled),
        Err(TransportError::Unsupported(_)) => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_archive_path_is_hidden_deterministic_and_bounded() {
        let long_name = "非常长的中文文件夹名称".repeat(30);
        let path = build_remote_archive_path("/srv/uploads", &long_name, "cid-1");
        let name = path.rsplit('/').next().unwrap();
        assert!(name.starts_with('.'));
        assert!(name.ends_with(".tar.gz"));
        assert!(name.len() <= REMOTE_BASENAME_MAX);
        assert_ne!(
            build_remote_archive_path("/srv/uploads", "app", "cid-1"),
            build_remote_archive_path("/srv/uploads", "app", "cid-2")
        );
    }

    #[test]
    fn atomic_remote_extraction_command_matches_official_contract() {
        assert!(extraction_commands(uuid::Uuid::new_v4(), "/a.tar.gz", "/srv", "..").is_err());
        assert!(extraction_commands(uuid::Uuid::new_v4(), "/a.tar.gz", "/srv", ".").is_err());
        assert!(extraction_commands(uuid::Uuid::new_v4(), "/a.tar.gz", "/srv", "").is_err());

        let attempt = uuid::Uuid::new_v4();
        let (cmd, publish) = extraction_commands(
            attempt,
            "/srv/target/.app.netcatty-1234.tar.gz",
            "/srv/target",
            "my'folder",
        )
        .unwrap();
        assert!(cmd.contains(&format!(".netcatty-compress-{}.stage", attempt.simple())));
        assert!(cmd.contains("rollback_compressed_upload()"));
        assert!(cmd.contains("trap '' HUP INT TERM"));
        assert!(cmd.contains("if [ -L \"$final\" ]; then"));
        assert!(cmd.contains("cp -a -- \"$final\" \"$staged_final\""));
        assert!(cmd.contains("tar -xzf \"$archive\" -C \"$stage\" --exclude='._*' --exclude='.DS_Store'"));
        assert!(cmd.contains("'\\''"));

        assert!(!cmd.contains("mv -- \"$staged_final\""));
        let (retry, _) = extraction_commands(uuid::Uuid::new_v4(), "/srv/target/.app.netcatty-1234.tar.gz", "/srv/target", "my'folder").unwrap();
        let extract_stage = |s: &str| s.lines().find(|l| l.starts_with("stage=")).unwrap().to_string();
        assert_eq!(extract_stage(&cmd), extract_stage(&publish));
        assert_ne!(extract_stage(&cmd), extract_stage(&retry));
    }

    #[cfg(unix)]
    #[test]
    fn compressed_cancel_preserves_unverified_stage_and_retry() {
        use std::os::unix::process::ExitStatusExt;
        for case in ["normal", "replace", "occupied", "retry", "kill"] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let attempt = uuid::Uuid::new_v4();
            let stage = dir.join(format!(".netcatty-compress-{}.stage", attempt.simple()));
            std::fs::create_dir(dir.join("app")).unwrap();
            std::fs::write(dir.join("app/keep"), b"old").unwrap();
            std::fs::write(dir.join("upload"), b"original").unwrap();
            let (prepare, _) = extraction_commands(attempt, "upload", dir.to_str().unwrap(), "app").unwrap();
            let setup = match case {
                "replace" => "mv \"$stage\" saved; mkdir \"$stage\"; printf foreign > \"$stage/file\"",
                "occupied" => "exec 3>\"$stage/file\"; printf active >&3",
                "retry" => "printf retry > upload",
                _ => ":",
            };
            let signal = if case == "kill" { "KILL" } else { "TERM" };
            let script = prepare.replace("tar -xzf", &format!(
                "{setup}\nprintf backup > \"$backup\"\nkill -{signal} $$\ntar -xzf"
            ));
            let out = std::process::Command::new("sh").current_dir(dir).args(["-c", &script]).output().unwrap();
            if case == "kill" {
                assert_eq!(out.status.signal(), Some(9));
            } else {
                assert_eq!(out.status.code(), Some(143));
                assert!(String::from_utf8_lossy(&out.stderr).contains(stage.to_str().unwrap()));
            }
            assert_eq!(std::fs::read(dir.join("app/keep")).unwrap(), b"old");
            assert_eq!(std::fs::read(stage.join(format!(".backup-{}", attempt.simple()))).unwrap(), b"backup");
            match case {
                "replace" => assert_eq!(std::fs::read(stage.join("file")).unwrap(), b"foreign"),
                "occupied" => assert_eq!(std::fs::read(stage.join("file")).unwrap(), b"active"),
                "retry" => assert_eq!(std::fs::read(dir.join("upload")).unwrap(), b"retry"),
                _ => assert_eq!(std::fs::read(stage.join("app/keep")).unwrap(), b"old"),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn compressed_merge_checks_live_tree_before_replacing_it() {
        use std::process::Command;
        for change in ["none", "add", "modify", "delete", "link", "late", "occupied"] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let live = dir.join("app");
            let file = live.join("nested/keep");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"old").unwrap();
            std::fs::write(live.join("replace"), b"original").unwrap();
            std::fs::create_dir_all(dir.join("src/app")).unwrap();
            std::fs::write(dir.join("src/app/replace"), b"upload").unwrap();
            assert!(Command::new("tar").current_dir(dir)
                .args(["-czf", "upload.tar.gz", "-C", "src", "app"]).status().unwrap().success());
            let attempt = uuid::Uuid::new_v4();
            let (prepare, publish) = extraction_commands(attempt,
                dir.join("upload.tar.gz").to_str().unwrap(), dir.to_str().unwrap(), "app",
            ).unwrap();
            let run = |script: &str| Command::new("sh").current_dir(dir).args(["-c", script]).output().unwrap();
            assert!(run(&prepare).status.success());
            let suffix = attempt.simple();
            let stage = dir.join(format!(".netcatty-compress-{suffix}.stage"));
            let archive = stage.join(format!(".archive-{suffix}"));
            std::fs::rename(&archive, dir.join("saved.tar.gz")).unwrap();
            std::fs::write(&archive, b"other transfer").unwrap();
            let writer_fd = std::fs::OpenOptions::new().append(true).open(&archive).unwrap();
            let writer = match change {
                "add" => "printf added > app/nested/.extra",
                "modify" => "touch -r app/nested/keep stamp; printf new > app/nested/keep; touch -r stamp app/nested/keep",
                "delete" => "rm app/nested/keep",
                "link" => "mv app/nested/keep original; ln -s ../../original app/nested/keep",
                _ => ":",
            };
            assert!(run(writer).status.success());
            let publish = match change {
                "late" => publish.replace("  move_exclusive \"$final\"", "  printf new > app/nested/keep\n  move_exclusive \"$final\""),
                "occupied" => publish.replace("move_exclusive \"$staged_final\"", "mkdir app; printf other > app/owner\nmove_exclusive \"$staged_final\""),
                _ => publish,
            };
            let out = run(&publish);
            assert_eq!(std::fs::read(&archive).unwrap(), b"other transfer");
            assert_eq!(std::os::unix::fs::MetadataExt::nlink(&writer_fd.metadata().unwrap()), 1);
            eprintln!("{change}: {:?} {}", out.status.code(), String::from_utf8_lossy(&out.stderr));
            if change == "none" {
                assert_eq!(std::fs::read(stage.join(format!(".backup-{suffix}/replace"))).unwrap(), b"original");
                assert!(out.status.success());
                assert_eq!(std::fs::read(live.join("replace")).unwrap(), b"upload");
                assert_eq!(std::fs::read(file).unwrap(), b"old");
                continue;
            }
            assert!(!out.status.success(), "{change}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("conflict"));
            if change == "occupied" {
                assert_eq!(std::fs::read(live.join("owner")).unwrap(), b"other");
                assert_eq!(std::fs::read_dir(&live).unwrap().count(), 1);
                let stderr = String::from_utf8_lossy(&out.stderr);
                let backup = stderr.lines().find_map(|l| l.strip_prefix("Original retained at ")).unwrap();
                assert_eq!(std::fs::read(std::path::Path::new(backup).join("replace")).unwrap(), b"original");
                continue;
            }
            assert_eq!(std::fs::read(live.join("replace")).unwrap(), b"original");
            match change {
                "add" => assert_eq!(std::fs::read(live.join("nested/.extra")).unwrap(), b"added"),
                "delete" => assert!(!file.exists()),
                "link" => assert!(file.is_symlink()),
                _ => assert_eq!(std::fs::read(file).unwrap(), b"new"),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn compressed_upload_retry_leaves_detached_stage_and_new_target_alone() {
        use std::process::Command;
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().to_str().unwrap();
        let archive = root.path().join("upload.tar.gz");
        let target = root.path().join("app/file");
        let run = |cmd: &str| Command::new("sh").args(["-c", cmd]).status().unwrap().success();
        std::fs::create_dir_all(root.path().join("src/app")).unwrap();
        let prepare = |bytes: &[u8]| {
            std::fs::write(root.path().join("src/app/file"), bytes).unwrap();
            assert!(Command::new("tar").current_dir(root.path())
                .args(["-czf", "upload.tar.gz", "-C", "src", "app"]).status().unwrap().success());
            let (prepare, publish) = extraction_commands(uuid::Uuid::new_v4(), archive.to_str().unwrap(), parent, "app").unwrap();
            assert!(run(&prepare));
            assert!(!target.exists());
            publish
        };
        let detached = prepare(b"old");
        let stage = std::fs::read_dir(root.path()).unwrap().flatten()
            .find(|e| e.path().extension().is_some_and(|ext| ext == "stage")).unwrap();
        assert!(run(&prepare(b"new")));
        assert_eq!(std::fs::read(stage.path().join("app/file")).unwrap(), b"old");
        assert!(!run(&detached));
        assert_eq!(std::fs::read(target).unwrap(), b"new");
    }

    #[tokio::test]
    async fn compress_folder_to_tar_gz_excludes_metadata_and_self_and_obeys_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("project");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("main.rs"), b"fn main() {}\n").unwrap();
        std::fs::write(src.join("._main.rs"), b"appledouble").unwrap();
        std::fs::write(src.join(".DS_Store"), b"finder").unwrap();
        std::fs::write(src.join("sub/data.txt"), b"hello world").unwrap();

        let out = src.join("inside-self.tar.gz");
        let ctrl = TransferController::new();
        let stats = compress_folder_to_tar_gz(&src, &out, ctrl, |_, _| {})
            .await
            .unwrap();
        assert!(stats.archive_bytes > 0);
        assert_eq!(stats.file_count, 2);

        let f = File::open(&out).unwrap();
        let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
        let names: Vec<String> = ar
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n == "project/main.rs"));
        assert!(names.iter().any(|n| n == "project/sub/data.txt"));
        assert!(!names.iter().any(|n| n.contains(".DS_Store") || n.contains("._main.rs") || n.contains("inside-self")));

        let cancelled_out = tmp.path().join("cancelled.tar.gz");
        let cancel_ctrl = TransferController::new();
        cancel_ctrl.cancel();
        let err = compress_folder_to_tar_gz(&src, &cancelled_out, cancel_ctrl, |_, _| {})
            .await
            .unwrap_err();
        assert!(matches!(err, TransportError::Cancelled));
        assert!(!cancelled_out.exists());
    }
}
