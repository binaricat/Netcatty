//! Transactions on Electron's two unindexed string-keyed object stores.
use super::*;
use std::io::Write;

// POSIX record locks belong to the process, not to the individual window.
static ACCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(in super::super) const CHATS: (&str, &str) = ("netcatty_ai_sessions", "sessions");
pub(in super::super) const REPLAYS: (&str, &str) =
    ("netcatty_connection_log_terminal_data", "entries");

pub(in super::super) struct Transaction {
    source: Source,
    rows: Rows,
    log: level::Journal,
    table: Option<(u8, u8)>,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Transaction {
    pub(in super::super) fn open(root: &Path, name: (&str, &str), write: bool) -> Result<Self> {
        let guard = ACCESS.lock().map_err(|_| ())?;
        let mut source = Source::database_with_lock(root, PATH, b"idb_cmp1", false)?;
        #[cfg(unix)]
        if write {
            let file = checked_open(&source.path.join("LOCK"), OFlags::RDWR)?;
            // Closing the original descriptor releases all locks on this inode.
            source._lock = file;
            fcntl_lock(&source._lock, FlockOperation::NonBlockingLockExclusive).map_err(|_| ())?;
        }
        let (rows, log) = level::snapshot(&mut source)?;
        let table = store(&rows, name.0, name.1)?;
        if let Some((db, table)) = table.filter(|_| write) {
            let get = |kind| {
                rows.get(&vec![0, db, 0, 0, 50, table, kind])
                    .map(Vec::as_slice)
            };
            ensure(
                get(1) == Some(&[0, 0, 1, 2, 0, 105, 0, 100])
                    && get(2) == Some(&[0])
                    && get(5) == Some(&[30]),
            )?;
            ensure(rows.get(&vec![0, db, 0, 0, 4]).is_some_and(|v| v == &[1]))?;
        }
        Ok(Self {
            source,
            rows,
            log,
            table,
            _guard: guard,
        })
    }

    pub(in super::super) fn read(&mut self, excluded: &BTreeSet<String>) -> Result<Vec<Value>> {
        let Some((db, table)) = self.table else {
            return Ok(Vec::new());
        };
        let mut decoder = Decoder {
            source: &mut self.source,
            rows: &self.rows,
            limit: MAX_TOTAL,
            nodes: 500_000,
        };
        let mut records = Vec::new();
        for (key, value) in &self.rows {
            let Some(mut tail) = key.strip_prefix(&[0, db, table, 1, 1]) else {
                continue;
            };
            let id = string(&mut tail)?;
            ensure(tail.is_empty() && !id.is_empty())?;
            if excluded.contains(&id) {
                continue;
            }
            let row = decoder.decode(key, value, MAX_CHAT)?;
            ensure(row["id"].as_str() == Some(&id))?;
            records.push(row);
        }
        Ok(records)
    }

    pub(in super::super) fn commit(self, changes: BTreeMap<String, Option<Value>>) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let (db, table) = self.table.ok_or(())?;
        let version_key = vec![0, db, 0, 0, 50, table, 4];
        let raw = self.rows.get(&version_key).ok_or(())?;
        ensure((1..=8).contains(&raw.len()))?;
        let mut version = raw.iter().rev().fold(0u64, |n, b| (n << 8) | u64::from(*b));
        let mut batch = Vec::new();
        for (id, value) in changes {
            let mut key = vec![0, db, table, 1, 1];
            let len = id.encode_utf16().count();
            ensure((1..=2048).contains(&len))?;
            put_int(&mut key, len);
            key.extend(id.encode_utf16().flat_map(u16::to_be_bytes));
            let mut exists = key.clone();
            exists[3] = 2;
            let mut blob = key.clone();
            blob[3] = 3;
            if self.rows.contains_key(&blob) {
                batch.push((blob, None));
            }
            if let Some(row) = value {
                ensure(row["id"].as_str() == Some(&id) && version < i64::MAX as u64)?;
                version += 1;
                let mut bytes = Vec::new();
                put_int(&mut bytes, version as usize);
                let wire = encode::encode(&row)?;
                let compressed = snap::raw::Encoder::new()
                    .compress_vec(&wire)
                    .map_err(|_| ())?;
                if compressed.len() + 3 < wire.len() {
                    bytes.extend([0xff, 0x11, 2]);
                    bytes.extend(compressed);
                } else {
                    bytes.extend(wire);
                }
                batch.push((key, Some(bytes)));
                batch.push((exists, Some(integer(version))));
            } else {
                batch.push((key, None));
                batch.push((exists, None));
            }
        }
        batch.push((version_key, Some(integer(version))));
        ensure(self.log.last < (1 << 56) - batch.len() as u64)?;
        let mut record = (self.log.last + 1).to_le_bytes().to_vec();
        record.extend(u32::try_from(batch.len()).map_err(|_| ())?.to_le_bytes());
        for (key, value) in batch {
            record.push(u8::from(value.is_some()));
            put_int(&mut record, key.len());
            record.extend(key);
            if let Some(data) = value {
                put_int(&mut record, data.len());
                record.extend(data);
            }
        }
        let bytes = frame(&record, self.log.length);
        ensure(bytes.len() <= self.source.remaining)?;
        let path = self.source.path.join(self.log.name);
        #[cfg(unix)]
        let mut out = checked_open(&path, OFlags::WRONLY | OFlags::APPEND)?;
        #[cfg(windows)]
        let mut out = super::super::windows_io::append_log(&path)?;
        ensure(out.metadata().map_err(|_| ())?.len() == self.log.length as u64)?;
        if out.write_all(&bytes).and_then(|_| out.sync_all()).is_err() {
            let _ = out
                .set_len(self.log.length as u64)
                .and_then(|_| out.sync_all());
            return Err(());
        }
        Ok(())
    }
}

fn integer(n: u64) -> Vec<u8> {
    n.to_le_bytes()[..(64 - n.leading_zeros()).div_ceil(8).max(1) as usize].to_vec()
}

fn put_int(out: &mut Vec<u8>, mut value: usize) {
    while value >= 128 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn frame(mut data: &[u8], offset: usize) -> Vec<u8> {
    let mut output = Vec::new();
    let mut first = true;
    while !data.is_empty() {
        let remaining = 32768 - (offset + output.len()) % 32768;
        if remaining < 7 {
            output.resize(output.len() + remaining, 0);
            continue;
        }
        let n = data.len().min(remaining - 7);
        let kind = match (first, n == data.len()) {
            (true, true) => 1,
            (true, false) => 2,
            (false, false) => 3,
            (false, true) => 4,
        };
        let crc = crc32c::crc32c_append(crc32c::crc32c(&[kind]), &data[..n])
            .rotate_left(17)
            .wrapping_add(0xa282ead8);
        output.extend(crc.to_le_bytes());
        output.extend((n as u16).to_le_bytes());
        output.push(kind);
        output.extend_from_slice(&data[..n]);
        data = &data[n..];
        first = false;
    }
    output
}
