//! Cross-platform synthetic Chromium Local Storage LevelDB fixture writer for tests.
//! Produces valid CRC32C-checksummed WAL files without requiring leveldb-sys.
use super::*;

pub(super) fn fragment(payload: &[u8]) -> Vec<u8> {
    wal_records(&[payload.to_vec()])
}

pub(super) fn wal_records(records: &[Vec<u8>]) -> Vec<u8> {
    const BLOCK: usize = 32768;
    let mut out = Vec::new();
    let mut offset = 0usize;
    for payload in records {
        let mut rest = payload.as_slice();
        let mut first = true;
        loop {
            let left = BLOCK - offset;
            if left < 7 {
                out.resize(out.len() + left, 0);
                offset = 0;
            }
            let avail = BLOCK - offset - 7;
            let take = rest.len().min(avail);
            let last = take == rest.len();
            let kind: u8 = match (first, last) {
                (true, true) => 1,
                (true, false) => 2,
                (false, false) => 3,
                (false, true) => 4,
            };
            let mut body = Vec::with_capacity(1 + take);
            body.push(kind);
            body.extend_from_slice(&rest[..take]);
            let crc = crc32c::crc32c(&body)
                .rotate_left(17)
                .wrapping_add(0xa282ead8);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&u16::try_from(take).unwrap().to_le_bytes());
            out.extend_from_slice(&body);
            offset = (offset + 7 + take) % BLOCK;
            rest = &rest[take..];
            first = false;
            if last {
                break;
            }
        }
    }
    out
}

fn put_varint(out: &mut Vec<u8>, mut n: usize) {
    while n >= 128 {
        out.push((n as u8) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn encode_value(text: &str) -> Vec<u8> {
    if text.chars().all(|c| c as u32 <= 255) {
        std::iter::once(1)
            .chain(text.chars().map(|c| c as u8))
            .collect()
    } else {
        std::iter::once(0)
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()
    }
}

pub(super) fn write_private_file(path: &Path, bytes: &[u8]) {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        f.write_all(bytes).unwrap();
    }
    #[cfg(not(unix))]
    fs::write(path, bytes).unwrap();
}

pub(super) fn ensure_private_dir(path: &Path) {
    fs::create_dir_all(path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

pub(super) fn install_fixture(root: &Path, values: &[(&str, &str)]) {
    ensure_private_dir(root);
    let ls = root.join("Local Storage");
    ensure_private_dir(&ls);
    let dir = ls.join("leveldb");
    ensure_private_dir(&dir);
    write_private_file(&dir.join("LOCK"), &[]);
    write_private_file(&dir.join("CURRENT"), b"MANIFEST-000001\n");
    write_private_file(
        &dir.join("MANIFEST-000001"),
        &fragment(b"\x01\x1aleveldb.BytewiseComparator\x02\x02"),
    );
    let mut batch = 1u64.to_le_bytes().to_vec();
    let count = u32::try_from(values.len() + 1).unwrap();
    batch.extend_from_slice(&count.to_le_bytes());
    batch.extend_from_slice(b"\x01\x07VERSION\x011");
    for (name, value) in values {
        batch.push(1);
        let key = format!("_app://netcatty\0\x01{name}");
        put_varint(&mut batch, key.len());
        batch.extend_from_slice(key.as_bytes());
        let encoded = encode_value(value);
        put_varint(&mut batch, encoded.len());
        batch.extend_from_slice(&encoded);
    }
    write_private_file(&dir.join("000002.log"), &wal_records(&[batch]));
}
