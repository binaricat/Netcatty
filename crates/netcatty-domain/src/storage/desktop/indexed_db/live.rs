//! Transactions on Electron's unindexed string-keyed object stores.
use super::*;
use std::io::Write;

// POSIX record locks belong to the process, not to the individual window.
static ACCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(in super::super) const CHATS: (&str, &str) = ("netcatty_ai_sessions", "sessions");
pub(in super::super) const REPLAYS: (&str, &str) =
    ("netcatty_connection_log_terminal_data", "entries");
pub(super) const BLOBS: (&str, &str) = ("netcatty_sync_blobs", "blobs");

// A full snapshot can hold two maximal session trees. Keep a separate
// node bound even for tiny wire values (e.g. dense arrays of booleans).
const MAX_RECORD_NODES: usize = 500_000;
const MAX_HISTORY_NODES: usize = 2 * MAX_RECORD_NODES;

pub(in super::super) struct Transaction {
    source: Source,
    rows: Rows,
    chat_cost: BTreeMap<String, (usize, usize)>,
    log: level::Journal,
    table: Option<(u8, u8)>,
    name: (&'static str, &'static str),
    writable: bool,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Transaction {
    pub(in super::super) fn open(
        root: &Path,
        name: (&'static str, &'static str),
        write: bool,
    ) -> Result<Self> {
        let guard = ACCESS.lock().map_err(|_| ())?;
        if write && !root.join(PATH).try_exists().map_err(|_| ())? {
            create_origin(root)?;
        }
        let mut source = Source::database_with_lock(root, PATH, b"idb_cmp1", false)?;
        #[cfg(unix)]
        if write {
            let file = checked_open(&source.path.join("LOCK"), OFlags::RDWR)?;
            // Closing the original descriptor releases all locks on this inode.
            source._lock = file;
            fcntl_lock(&source._lock, FlockOperation::NonBlockingLockExclusive).map_err(|_| ())?;
        }
        let (rows, log) = level::snapshot(&mut source)?;
        if name == CHATS {
            source.external = MAX_CHATS;
        }
        let table = store(&rows, name.0, name.1)?;
        if let Some((db, table)) = table.filter(|_| write) {
            let get = |kind| {
                rows.get(&vec![0, db, 0, 0, 50, table, kind])
                    .map(Vec::as_slice)
            };
            ensure(
                get(1) == Some(key_path(name == BLOBS).as_slice())
                    && get(2) == Some(&[0])
                    && get(5) == Some(&[30]),
            )?;
            ensure(rows.get(&vec![0, db, 0, 0, 4]).is_some_and(|v| v == &[1]))?;
        }
        Ok(Self {
            source,
            rows,
            chat_cost: BTreeMap::new(),
            log,
            table,
            name,
            writable: write,
            _guard: guard,
        })
    }

    pub(in super::super) fn read(&mut self, excluded: &BTreeSet<String>) -> Result<Vec<Value>> {
        self.select(excluded, None, None)
    }

    pub(in super::super) fn get(&mut self, id: &str) -> Result<Option<Value>> {
        Ok(self.select(&BTreeSet::new(), Some(id), None)?.pop())
    }

    pub(in super::super) fn count(&self) -> usize {
        self.table.map_or(0, |(db, table)| {
            self.rows
                .keys()
                .filter(|key| key.starts_with(&[0, db, table, 1]))
                .count()
        })
    }

    pub(in super::super) fn select(
        &mut self,
        excluded: &BTreeSet<String>,
        only: Option<&str>,
        mut listing: Option<&mut super::super::history::ChatHistory>,
    ) -> Result<Vec<Value>> {
        let Some((db, table)) = self.table else {
            return Ok(Vec::new());
        };
        let mut decoder = Decoder {
            source: &mut self.source,
            rows: &self.rows,
            limit: if self.name == CHATS {
                MAX_CHATS
            } else {
                MAX_TOTAL
            },
            nodes: MAX_RECORD_NODES,
        };
        let mut records = Vec::new();
        let full_history = self.name == CHATS && only.is_none() && listing.is_none();
        let mut history_nodes = MAX_HISTORY_NODES;
        let (mut list_bytes, mut list_nodes) = (MAX_TOTAL, MAX_HISTORY_NODES);
        for (key, value) in &self.rows {
            let Some(mut tail) = key.strip_prefix(&[0, db, table, 1, 1]) else {
                continue;
            };
            let id = string(&mut tail)?;
            ensure(tail.is_empty() && !id.is_empty())?;
            if excluded.contains(&id) {
                continue;
            }
            let selected = listing.is_some() || only.is_none_or(|wanted| wanted == id);
            let account = self.writable && self.name == CHATS;
            if !selected && !account {
                continue;
            }
            // Listings and scoped edits discard bodies between records. They
            // do not require the complete export to fit in memory.
            if listing.is_some() || (account && only.is_some()) {
                decoder.source.external = MAX_CHAT;
                decoder.limit = MAX_CHAT;
                decoder.nodes = MAX_RECORD_NODES;
            } else if full_history {
                decoder.nodes = history_nodes.min(MAX_RECORD_NODES);
            }
            let max = if self.name == CHATS {
                MAX_CHAT
            } else {
                MAX_VALUE
            };
            let field = if self.name == BLOBS { "key" } else { "id" };
            // The wrapper length cannot tell us the Snappy expansion, reference
            // cost or node count. Measure untouched records one at a time and
            // never include them in the editable set or infer their deletion.
            let (bytes, nodes, external) = (decoder.limit, decoder.nodes, decoder.source.external);
            let decoded = decoder.decode(key, value, max);
            if full_history {
                history_nodes -= nodes - decoder.nodes;
            }
            if account {
                let size = (bytes - decoder.limit).max(external - decoder.source.external);
                self.chat_cost
                    .insert(id.clone(), (size, nodes - decoder.nodes));
            }
            if !selected {
                continue;
            }
            match decoded {
                Ok(mut row) if row[field].as_str() == Some(&id) => {
                    if let Some(index) =
                        listing.as_deref_mut().filter(|_| only != Some(id.as_str()))
                    {
                        // Bound retained rows separately from the one body being decoded.
                        let size = bytes - decoder.limit;
                        let count = nodes - decoder.nodes;
                        if size < 64 * 1024 && size <= list_bytes / 2 && count <= list_nodes / 2 {
                            list_bytes -= size;
                            list_nodes -= count;
                            records.push(row);
                            continue;
                        }
                        row.as_object_mut().ok_or(())?.retain(|k, _| {
                            matches!(
                                k.as_str(),
                                "id" | "title"
                                    | "agentId"
                                    | "scope"
                                    | "scopeLabel"
                                    | "scopeDangling"
                                    | "workspaceNameSnapshot"
                                    | "createdAt"
                                    | "updatedAt"
                                    | "messages"
                            )
                        });
                        for message in row["messages"].as_array_mut().into_iter().flatten() {
                            if let Some(fields) = message.as_object_mut() {
                                fields.retain(|k, _| matches!(k.as_str(), "timestamp" | "role"));
                            } else {
                                *message = Value::Null;
                            }
                        }
                        let size = encode::encode(&row, &mut list_nodes)?.len();
                        list_bytes = list_bytes.checked_sub(size).ok_or(())?;
                        index.deferred.insert(id);
                    }
                    records.push(row);
                }
                _ => listing.as_deref_mut().ok_or(())?.unavailable.push(id),
            }
        }
        Ok(records)
    }

    pub(in super::super) fn commit(self, changes: BTreeMap<String, Option<Value>>) -> Result<()> {
        self.commit_with(changes, || Ok(()))
    }

    // Keep both the process guard and origin lock until Local Storage accepts
    // the companion batch. Roll back the journal before releasing either lock.
    pub(in super::super) fn commit_with(
        mut self,
        changes: BTreeMap<String, Option<Value>>,
        finish: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if changes.is_empty() {
            return finish();
        }
        ensure(self.writable)?;
        let mut batch = Vec::new();
        let (db, table) = match self.table {
            Some(pair) => pair,
            None if changes.values().all(Option::is_none) => return finish(),
            None => create_database(&self.rows, self.name, &mut batch)?,
        };
        let version_key = vec![0, db, 0, 0, 50, table, 4];
        let mut version = last_version(&self.rows, &version_key, self.table.is_none())?;
        let generator = vec![0, db, 0, 0, 5];
        let mut files = chat_blobs::Files::default();
        // An existing Chromium store may already exceed the full-export limit.
        // Allow new chats as well as replacements in an already oversized
        // store, but never let a scoped edit break a readable export.
        let mut bytes = 0usize;
        let mut count = 0usize;
        let mut replaced_bytes = 0usize;
        let mut replaced_count = 0usize;
        for (id, (size, n)) in self.chat_cost {
            bytes = bytes.saturating_add(size);
            count = count.saturating_add(n);
            if changes.contains_key(&id) {
                replaced_bytes += size;
                replaced_count += n;
            }
        }
        let available = |limit: usize, used, replaced| {
            if used > limit {
                limit
            } else {
                limit.saturating_sub(used - replaced)
            }
        };
        let mut remaining = available(MAX_CHATS, bytes, replaced_bytes);
        let mut nodes = if self.name == CHATS {
            available(MAX_HISTORY_NODES, count, replaced_count)
        } else {
            MAX_RECORD_NODES
        };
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
            let had_blob = self.rows.contains_key(&blob);
            if had_blob && self.name == CHATS {
                files.retire(&self.source.path, &self.rows, &blob)?;
            }
            let mut link = None;
            if let Some(row) = value {
                ensure(
                    row[if self.name == BLOBS { "key" } else { "id" }].as_str() == Some(&id)
                        && version < i64::MAX as u64,
                )?;
                version += 1;
                let mut bytes = Vec::new();
                put_int(&mut bytes, version as usize);
                let budget = nodes.min(MAX_RECORD_NODES);
                let mut left = budget;
                let wire = encode::encode(&row, &mut left)?;
                nodes -= budget - left;
                remaining = remaining.checked_sub(wire.len()).ok_or(())?;
                drop(row);
                if self.name == CHATS && wire.len() >= 64 * 1024 {
                    link = Some(files.stage(
                        &self.source.path,
                        db,
                        self.rows.get(&generator),
                        &wire,
                        &mut bytes,
                    )?);
                } else {
                    ensure(wire.len() <= MAX_VALUE)?;
                    let compressed = snap::raw::Encoder::new()
                        .compress_vec(&wire)
                        .map_err(|_| ())?;
                    if compressed.len() + 3 < wire.len() {
                        bytes.extend([0xff, 0x11, 2]);
                        bytes.extend(compressed);
                    } else {
                        bytes.extend(wire);
                    }
                }
                batch.push((key, Some(bytes)));
                batch.push((exists, Some(integer(version))));
            } else {
                batch.push((key, None));
                batch.push((exists, None));
            }
            if had_blob || link.is_some() {
                batch.push((blob, link));
            }
        }
        if let Some(next) = files.counter() {
            if self.table.is_none() {
                batch.retain(|(key, _)| key != &generator);
            }
            batch.push((generator, Some(next)));
        }
        batch.push((version_key, Some(integer(version))));
        // Keep SSTables, earlier logs and CURRENT untouched. A WriteBatch is
        // replayed in sequence order by Chromium's idb_cmp1, not byte order.
        // Retain opaque keys and deletes that may shadow an older table.
        let added = batch
            .iter()
            .map(|(k, v)| k.len() + v.as_ref().map_or(0, Vec::len))
            .sum::<usize>();
        let compact = self.log.length >= 8 << 20
            || self.log.count - self.log.base_count >= 50_000
            || self.log.count + batch.len() > 250_000
            || self.log.decoded + added > MAX_TOTAL
            || added + added / 1024 + batch.len() * 12 + 32 > self.source.remaining;
        if compact {
            let mut latest = BTreeMap::new();
            for (seq, key) in self.log.keys {
                let value = self.rows.remove(&key);
                latest.insert(key, (seq, value));
            }
            for (index, (key, value)) in batch.drain(..).enumerate() {
                latest.insert(key, (self.log.last + 1 + index as u64, value));
            }
            let mut ordered: Vec<_> = latest
                .into_iter()
                .filter(|(_, (_, value))| value.is_some() || self.log.base_count != 0)
                .collect();
            ordered.sort_unstable_by_key(|(_, (seq, _))| *seq);
            batch.extend(ordered.into_iter().map(|(key, (_, value))| (key, value)));
            ensure(self.log.base_count + batch.len() <= 250_000)?;
        }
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
        let path = self.source.path.join(self.log.name);
        if compact {
            let bytes = frame(&record, 0);
            ensure(
                bytes.len() <= self.source.remaining + self.log.length
                    && self.log.base_bytes + record.len() <= MAX_TOTAL,
            )?;
            let mut original = Vec::new();
            open(&path)?
                .take(self.log.length as u64 + 1)
                .read_to_end(&mut original)
                .map_err(|_| ())?;
            ensure(original.len() == self.log.length)?;
            files.published = true;
            FileVaultStore::write_atomic(&path, &bytes).map_err(|_| ())?;
            let sync = || {
                #[cfg(unix)]
                File::open(&self.source.path)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|_| ())?;
                Ok(())
            };
            if sync().and_then(|_| finish()).is_err() {
                FileVaultStore::write_atomic(&path, &original).map_err(|_| ())?;
                sync()?;
                files.published = false;
                return Err(());
            }
            files.finish();
            return Ok(());
        }
        let bytes = frame(&record, self.log.length);
        ensure(bytes.len() <= self.source.remaining)?;
        #[cfg(unix)]
        let mut out = checked_open(&path, OFlags::WRONLY | OFlags::APPEND)?;
        #[cfg(windows)]
        let mut out = super::super::windows_io::append_log(&path)?;
        ensure(out.metadata().map_err(|_| ())?.len() == self.log.length as u64)?;
        files.published = true;
        if out.write_all(&bytes).and_then(|_| out.sync_all()).is_err() || finish().is_err() {
            out.set_len(self.log.length as u64)
                .and_then(|_| out.sync_all())
                .map_err(|_| ())?;
            files.published = false;
            return Err(());
        }
        files.finish();
        Ok(())
    }
}

fn last_version(rows: &Rows, key: &[u8], fresh: bool) -> Result<u64> {
    if fresh {
        return Ok(1);
    }
    let raw = rows.get(key).ok_or(())?;
    ensure((1..=8).contains(&raw.len()))?;
    let version = raw.iter().rev().fold(0u64, |n, b| (n << 8) | u64::from(*b));
    ensure(version < i64::MAX as u64)?;
    Ok(version)
}

fn create_origin(root: &Path) -> Result<()> {
    check_directory(root)?;
    let parent = root.join("IndexedDB");
    if !parent.try_exists().map_err(|_| ())? {
        fs::create_dir(&parent).map_err(|_| ())?;
    }
    check_directory(&parent)?;
    let dir = root.join(PATH);
    fs::create_dir(&dir).map_err(|_| ())?;
    check_directory(&dir)?;
    let create = |name: &str, data: &[u8]| {
        let mut file = File::create_new(dir.join(name)).map_err(|_| ())?;
        file.write_all(data)
            .and_then(|_| file.sync_all())
            .map_err(|_| ())
    };
    create("LOCK", &[])?;
    #[cfg(unix)]
    let _lock = {
        let f = checked_open(&dir.join("LOCK"), OFlags::RDWR)?;
        fcntl_lock(&f, FlockOperation::NonBlockingLockExclusive).map_err(|_| ())?;
        f
    };
    #[cfg(windows)]
    let _lock = lock_database(&dir.join("LOCK"))?;
    create("000003.log", &[])?;
    create(
        "MANIFEST-000001",
        &frame(b"\x01\x08idb_cmp1\x02\x03\x03\x04\x04\x00", 0),
    )?;
    create("CURRENT", b"MANIFEST-000001\n")
}

fn key_path(key: bool) -> Vec<u8> {
    let mut data = vec![0, 0, 1];
    put_string(&mut data, if key { "key" } else { "id" });
    data
}

pub(super) fn put_string(out: &mut Vec<u8>, text: &str) {
    put_int(out, text.encode_utf16().count());
    out.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
}

// Chromium IndexedDB schema 5: create the database name, store names and
// their metadata in the same batch as the first record. Never upgrade an
// existing database or synthesize an absent store inside one.
fn create_database(
    rows: &Rows,
    name: (&str, &str),
    batch: &mut Vec<(Vec<u8>, Option<Vec<u8>>)>,
) -> Result<(u8, u8)> {
    let mut put = |k, v| batch.push((k, Some(v)));
    let max = vec![0, 0, 0, 0, 1];
    let db = if rows.is_empty() {
        put(vec![0, 0, 0, 0, 0], vec![5]);
        put(vec![0, 0, 0, 0, 2], vec![21, 0, 0, 0, 16]);
        put(vec![0, 0, 0, 0, 50, 0], vec![8, 1]);
        1
    } else {
        ensure(rows.get(&vec![0, 0, 0, 0, 0]).is_some_and(|v| v == &[5]))?;
        let [last] = rows.get(&max).ok_or(())?.as_slice() else {
            return Err(());
        };
        last.checked_add(1).ok_or(())?
    };
    ensure(!rows.keys().any(|k| k.starts_with(&[0, db])))?;
    put(max, vec![db]);
    let mut key = vec![0, 0, 0, 0, 201];
    put_string(&mut key, "app_netcatty_0@1");
    put_string(&mut key, name.0);
    put(key, vec![db]);
    put(
        vec![0, db, 0, 0, 3],
        vec![if name == CHATS { 2 } else { 1 }],
    );
    put(vec![0, db, 0, 0, 4], vec![1]);
    put(vec![0, db, 0, 0, 5], vec![2]);
    for (table, label) in [(1, name.1), (2, "meta")] {
        if table == 2 && name != CHATS {
            break;
        }
        let mut key = vec![0, db, 0, 0, 200];
        put_string(&mut key, label);
        put(key, vec![table]);
        for (kind, value) in [
            label.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            key_path(table == 2 || name == BLOBS),
            vec![0],
            vec![0],
            vec![1],
            vec![30],
            vec![1],
            vec![1],
        ]
        .into_iter()
        .enumerate()
        {
            put(vec![0, db, 0, 0, 50, table, kind as u8], value);
        }
    }
    Ok((db, 1))
}

fn integer(n: u64) -> Vec<u8> {
    n.to_le_bytes()[..(64 - n.leading_zeros()).div_ceil(8).max(1) as usize].to_vec()
}

pub(super) fn put_int(out: &mut Vec<u8>, mut value: usize) {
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
