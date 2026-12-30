//! Durable SFTP source fingerprinting (`11c2-111`, `11c2-207`, `11c2-208`),
//! staged resume checkpoint clamping (`11c2-120`), and v2 SHA-256 directory
//! resume manifest verification (`10d2-011`, `10d2-016`).

use std::io::Read as _;
use std::path::Path;

use bytes::Bytes;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::traits::SftpSession;
use crate::types::TransportError;

/// Bounded remote prefix size hashed for durable source fingerprints
/// (`transferBridge.cjs:991-1052`, 1 MiB).
pub const SOURCE_FINGERPRINT_PREFIX_BYTES: u64 = 1024 * 1024;

/// Parsed representation of an Electron-compatible source fingerprint string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSourceFingerprint {
    /// Bounded prefix length (`Some(n)` for `sha256:p{n}:{hex}`), or `None` for full-file `sha256:{hex}`.
    pub prefix_bytes: Option<u64>,
    /// Lowercase 64-char hex SHA-256 digest.
    pub digest_hex: String,
}

/// Format a SHA-256 digest using Electron's exact wire convention:
/// - `sha256:p{N}:{hex}` for bounded prefix fingerprints
/// - `sha256:{hex}` for full-file fingerprints
pub fn format_source_fingerprint(digest_hex: &str, prefix_bytes: Option<u64>) -> String {
    let hex = digest_hex.trim().to_ascii_lowercase();
    match prefix_bytes {
        Some(n) => format!("sha256:p{n}:{hex}"),
        None => format!("sha256:{hex}"),
    }
}

/// Returns `true` for legacy metadata-only fingerprints (`meta:...`) which
/// must restart from byte 0 rather than splicing unverified content.
pub fn is_legacy_meta_fingerprint(raw: &str) -> bool {
    raw.trim().starts_with("meta:")
}

/// Parse `sha256:{64hex}` or `sha256:p{N}:{64hex}` into a structured fingerprint.
pub fn parse_source_fingerprint(raw: &str) -> Option<ParsedSourceFingerprint> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("sha256:")?;
    let (prefix_bytes, hex) = if let Some(after_p) = rest.strip_prefix('p') {
        let (len_str, hex) = after_p.split_once(':')?;
        let n = len_str.parse::<u64>().ok()?;
        (Some(n), hex)
    } else {
        (None, rest)
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(ParsedSourceFingerprint {
        prefix_bytes,
        digest_hex: hex.to_ascii_lowercase(),
    })
}

/// Compare two source fingerprints safely. Legacy `meta:` or malformed values
/// never match; prefix-bounded fingerprints must match both prefix length and digest.
pub fn source_fingerprints_match(expected: &str, actual: &str) -> bool {
    if is_legacy_meta_fingerprint(expected) || is_legacy_meta_fingerprint(actual) {
        return false;
    }
    match (
        parse_source_fingerprint(expected),
        parse_source_fingerprint(actual),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Compute a local file's SHA-256 source fingerprint (bounded to `max_bytes`
/// if provided, or full file when `None`).
pub fn compute_local_source_fingerprint(
    path: &Path,
    max_bytes: Option<u64>,
    cancel: &CancellationToken,
) -> Result<String, TransportError> {
    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut remaining = max_bytes.unwrap_or(u64::MAX);
    let mut hashed = 0u64;

    while remaining > 0 {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let to_read = (buf.len() as u64).min(remaining) as usize;
        let n = file.read(&mut buf[..to_read])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        hashed = hashed.saturating_add(n as u64);
        remaining = remaining.saturating_sub(n as u64);
    }

    let hex = format!("{:x}", hasher.finalize());
    let prefix = max_bytes.filter(|&limit| limit < file_len).map(|_| hashed);
    Ok(format_source_fingerprint(&hex, prefix))
}

/// Compute a bounded SHA-256 prefix fingerprint over any `SftpSession`
/// (abortable via `cancel`).
pub async fn compute_session_prefix_fingerprint(
    session: &dyn SftpSession,
    path: &str,
    max_bytes: u64,
    cancel: &CancellationToken,
) -> Result<String, TransportError> {
    let limit_cancel = cancel.child_token();
    let (tx, rx) = async_channel::bounded::<Bytes>(16);
    let read_cancel = limit_cancel.clone();

    let consume = async {
        let mut hasher = Sha256::new();
        let mut hashed = 0u64;
        while let Ok(chunk) = rx.recv().await {
            if cancel.is_cancelled() {
                limit_cancel.cancel();
                return Err(TransportError::Cancelled);
            }
            let remaining = max_bytes.saturating_sub(hashed);
            if remaining == 0 {
                limit_cancel.cancel();
                break;
            }
            let take = (chunk.len() as u64).min(remaining) as usize;
            hasher.update(&chunk[..take]);
            hashed = hashed.saturating_add(take as u64);
            if hashed >= max_bytes {
                limit_cancel.cancel();
                break;
            }
        }
        Ok((format!("{:x}", hasher.finalize()), hashed))
    };

    let (read_res, consume_res) =
        tokio::join!(session.read_stream(path, 0, tx, read_cancel), consume);

    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    let (hex, hashed) = consume_res?;
    // If we intentionally cancelled `read_stream` after reaching `max_bytes`,
    // `TransportError::Cancelled` from the reader is expected.
    match read_res {
        Ok(_) => {}
        Err(TransportError::Cancelled) if hashed >= max_bytes => {}
        Err(err) => return Err(err),
    }

    let prefix = if hashed >= max_bytes {
        Some(hashed)
    } else {
        None
    };
    Ok(format_source_fingerprint(&hex, prefix))
}

/// Returns `true` if `path` is a private Netcatty `.part` staging file whose
/// durable length can be safely clamped down on resume (`11c2-120`).
pub fn is_reusable_stage_path(path: &str) -> bool {
    let leaf = path.rsplit(['/', '\\']).next().unwrap_or(path);
    leaf.starts_with(".netcatty-") && leaf.ends_with(".part")
}

/// Clamp a claimed resume checkpoint offset down to the actual durable staged
/// file size (`11c2-120`, `transferBridge.cjs:645-695`). Returns `0` when the
/// stage file is missing.
pub fn clamp_resume_stage_offset(claimed_offset: u64, actual_stage_size: Option<u64>) -> u64 {
    match actual_stage_size {
        Some(actual) => claimed_offset.min(actual),
        None => 0,
    }
}

/// Compute a deterministic SHA-256 v2 directory resume manifest hash over
/// sorted `(relative_path, size, modified_ms)` entries (`10d2-011`, `10d2-016`,
/// `dedicatedTransferResume.ts:297-362`).
pub fn compute_directory_resume_manifest_v2(entries: &[(String, u64, i64)]) -> String {
    let mut sorted: Vec<(&str, u64, i64)> = entries
        .iter()
        .map(|(p, sz, mt)| (p.as_str(), *sz, *mt))
        .collect();
    sorted.sort_unstable_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let mut hasher = Sha256::new();
    hasher.update(b"nc-dir-manifest-v2\n");
    for (rel, size, mtime) in sorted {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        hasher.update(size.to_string().as_bytes());
        hasher.update(b"\0");
        hasher.update(mtime.to_string().as_bytes());
        hasher.update(b"\n");
    }
    format!("v2:{:x}", hasher.finalize())
}

/// Validate a freshly scanned directory tree against a stored v2 manifest hash.
pub fn validate_directory_resume_manifest_v2(
    expected_manifest: &str,
    scanned_entries: &[(String, u64, i64)],
) -> bool {
    let expected = expected_manifest.trim();
    if !expected.starts_with("v2:") || expected.len() != 67 {
        return false;
    }
    compute_directory_resume_manifest_v2(scanned_entries) == expected
}
