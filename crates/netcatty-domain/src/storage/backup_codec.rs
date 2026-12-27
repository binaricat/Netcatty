//! Electron limits the JSON separately from the gzip member. Apply both
//! limits before publishing a backup and again on the restore path.
use super::{DomainError, MAX_BACKUP_FILE_BYTES, VaultSnapshot};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

const MAX_JSON: usize = 128 * 1024 * 1024;
const MAX_GZIP: usize = 25 * 1024 * 1024;

pub(super) fn digest(raw: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(raw).into()
}

pub(super) fn verify(expected: Option<[u8; 32]>, actual: [u8; 32]) -> Result<(), DomainError> {
    if expected.is_some_and(|d| d != actual) {
        return Err(DomainError::Storage("Backup changed. Refresh and select it again.".into()));
    }
    Ok(())
}

struct Limited<W> {
    inner: W,
    remaining: usize,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.remaining {
            return Err(io::Error::other("backup exceeds size limit"));
        }
        let n = self.inner.write(buf)?;
        self.remaining -= n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn failure(e: impl std::fmt::Display) -> DomainError {
    DomainError::Storage(format!("local vault backup: {e}"))
}

pub(super) fn compress(snapshot: &VaultSnapshot) -> Result<Vec<u8>, DomainError> {
    let out = Limited {
        inner: Vec::new(),
        remaining: MAX_GZIP,
    };
    let mut writer = Limited {
        inner: io::BufWriter::new(GzEncoder::new(out, Compression::default())),
        remaining: MAX_JSON,
    };
    // Terminal command history, import markers and credential deletion queues
    // are not part of a restore payload. Do not archive them incidentally.
    #[derive(serde::Serialize)]
    struct Backup<'a> {
        payload: &'a super::SyncPayload,
    }
    serde_json::to_writer(
        &mut writer,
        &Backup {
            payload: &snapshot.payload,
        },
    )
    .map_err(failure)?;
    let gzip = writer.inner.into_inner().map_err(failure)?;
    Ok(gzip.finish().map_err(failure)?.inner)
}

pub(super) fn bounded(input: impl Read, limit: u64) -> Result<Vec<u8>, DomainError> {
    let mut buf = Vec::new();
    input
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(failure)?;
    if buf.len() as u64 > limit {
        return Err(failure("backup exceeds size limit"));
    }
    Ok(buf)
}

pub(super) fn read(path: &Path) -> Result<Vec<u8>, DomainError> {
    let meta = path.symlink_metadata().map_err(failure)?;
    if !meta.is_file() || meta.len() > MAX_BACKUP_FILE_BYTES {
        return Err(failure("invalid or oversized backup file"));
    }
    bounded(File::open(path).map_err(failure)?, MAX_BACKUP_FILE_BYTES)
}

pub(super) fn expand(bytes: &[u8]) -> Result<Vec<u8>, DomainError> {
    expand_with_limit(bytes, MAX_JSON)
}

fn expand_with_limit(bytes: &[u8], limit: usize) -> Result<Vec<u8>, DomainError> {
    if bytes.len() > MAX_GZIP {
        return Err(failure("compressed backup exceeds size limit"));
    }
    let mut decoder = GzDecoder::new(bytes);
    let json = bounded(&mut decoder, limit as u64)?;
    if !decoder.into_inner().is_empty() {
        return Err(failure("unexpected data after gzip member"));
    }
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_include_exact_boundary_and_reject_trailing_or_truncated_gzip() {
        let mut writer = Limited {
            inner: Vec::new(),
            remaining: 4,
        };
        writer.write_all(b"1234").unwrap();
        assert!(writer.write_all(b"5").is_err());
        assert_eq!(bounded(writer.inner.as_slice(), 4).unwrap(), b"1234");
        assert!(bounded(writer.inner.as_slice(), 3).is_err());
        let mut gzip = compress(&VaultSnapshot::default()).unwrap();
        assert!(expand(&gzip[..gzip.len() - 1]).is_err());
        let len = expand(&gzip).unwrap().len();
        assert!(expand_with_limit(&gzip, len).is_ok());
        assert!(expand_with_limit(&gzip, len - 1).is_err());
        gzip.push(0);
        assert!(expand(&gzip).is_err());
        assert!(expand(&vec![0; MAX_GZIP + 1]).is_err());
    }
}
