//! Read only files selected by CURRENT and MANIFEST. Never merge orphaned
//! SSTables/logs, never silently skip a bad checksum or a partial write batch.
use super::*;

fn checksum(bytes: &[u8], stored: u32) -> Result<()> {
    ensure(
        crc32c::crc32c(bytes)
            .rotate_left(17)
            .wrapping_add(0xa282ead8)
            == stored,
    )
}

fn log(data: &[u8], mut handle: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut partial: Option<Vec<u8>> = None;
    for mut block in data.chunks(32768) {
        let full = block.len() == 32768;
        while !block.is_empty() {
            if block.len() < 7 {
                ensure(full && block.iter().all(|&b| b == 0))?;
                break;
            }
            let crc = u32::from_le_bytes(array(&mut block)?);
            let len = u16::from_le_bytes(array(&mut block)?) as usize;
            let fragment = take(&mut block, len + 1)?;
            checksum(fragment, crc)?;
            let payload = &fragment[1..];
            match fragment[0] {
                1 if partial.is_none() => handle(payload)?,
                2 if partial.is_none() => partial = Some(payload.to_vec()),
                x @ (3 | 4) => {
                    let row = partial.as_mut().ok_or(())?;
                    row.extend_from_slice(payload);
                    if x == 4 {
                        handle(row)?;
                        partial = None;
                    }
                }
                _ => return Err(()),
            }
        }
    }
    ensure(partial.is_none())
}

#[derive(Default)]
struct Manifest {
    comparator: bool,
    last: u64,
    wal: Option<usize>,
    previous: usize,
    tables: BTreeMap<usize, usize>,
}

impl Manifest {
    fn edit(&mut self, mut bytes: &[u8], expected: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            match varint(&mut bytes)? {
                1 => {
                    ensure(sized(&mut bytes)? == expected)?;
                    self.comparator = true;
                }
                2 => self.wal = Some(varint(&mut bytes)?),
                4 => self.last = varint(&mut bytes)? as u64,
                3 => {
                    varint(&mut bytes)?;
                }
                5 => {
                    varint(&mut bytes)?;
                    sized(&mut bytes)?;
                }
                6 => {
                    varint(&mut bytes)?;
                    self.tables.remove(&varint(&mut bytes)?).ok_or(())?;
                }
                7 => {
                    varint(&mut bytes)?;
                    let file = varint(&mut bytes)?;
                    let len = varint(&mut bytes)?;
                    ensure(self.tables.len() < 1024 && self.tables.insert(file, len).is_none())?;
                    sized(&mut bytes)?;
                    sized(&mut bytes)?;
                }
                9 => self.previous = varint(&mut bytes)?,
                _ => return Err(()),
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Records {
    rows: BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>, bool)>,
    final_log: bool,
    count: usize,
    decoded: usize,
}
impl Records {
    fn add(&mut self, key: &[u8], seq: u64, value: Option<&[u8]>) -> Result<()> {
        self.count += 1;
        // Prefix-compressed keys can expand many times over their on-disk size.
        self.decoded += key.len() + value.map_or(0, <[u8]>::len);
        ensure(self.decoded <= MAX_TOTAL)?;
        ensure(self.count <= 250_000 && key.len() <= 8192 && seq < (1 << 56))?;
        if let Some((prev, data, _)) = self.rows.get(key) {
            if *prev > seq {
                return Ok(());
            }
            if *prev == seq {
                return ensure(data.as_deref() == value);
            }
        }
        self.rows
            .insert(key.to_vec(), (seq, value.map(<[u8]>::to_vec), self.final_log));
        Ok(())
    }
    fn batch(&mut self, mut data: &[u8]) -> Result<()> {
        let start = u64::from_le_bytes(array(&mut data)?);
        let count = u32::from_le_bytes(array(&mut data)?);
        for index in 0..count {
            let kind = byte(&mut data)?;
            let key = sized(&mut data)?;
            let value = match kind {
                0 => None,
                1 => Some(sized(&mut data)?),
                _ => return Err(()),
            };
            self.add(key, start.checked_add(index as u64).ok_or(())?, value)?;
        }
        ensure(data.is_empty())
    }
}

fn handle(input: &mut &[u8]) -> Result<(usize, usize)> {
    Ok((varint(input)?, varint(input)?))
}

fn block(table: &[u8], (offset, size): (usize, usize), remaining: &mut usize) -> Result<Vec<u8>> {
    let mut cursor = table.get(offset..).ok_or(())?;
    let raw = take(&mut cursor, size.checked_add(1).ok_or(())?)?;
    checksum(raw, u32::from_le_bytes(array(&mut cursor)?))?;
    let data = &raw[..size];
    match raw[size] {
        0 => {
            *remaining = remaining.checked_sub(size).ok_or(())?;
            Ok(data.to_vec())
        }
        1 => {
            let len = snap::raw::decompress_len(data).map_err(|_| ())?;
            *remaining = remaining.checked_sub(len).ok_or(())?;
            snap::raw::Decoder::new()
                .decompress_vec(data)
                .map_err(|_| ())
        }
        _ => Err(()),
    }
}

fn entries(block: &[u8], mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>) -> Result<()> {
    let count = u32::from_le_bytes(block.last_chunk().copied().ok_or(())?) as usize;
    ensure(count > 0 && count < block.len() / 4)?;
    let mut data = &block[..block.len() - 4 * (count + 1)];
    let mut key = Vec::new();
    while !data.is_empty() {
        let shared = varint(&mut data)?;
        let suffix = varint(&mut data)?;
        let len = varint(&mut data)?;
        ensure(shared <= key.len() && suffix <= 8200 && shared + suffix <= 8200)?;
        key.truncate(shared);
        key.extend_from_slice(take(&mut data, suffix)?);
        visit(&key, take(&mut data, len)?)?;
    }
    Ok(())
}

fn table(bytes: &[u8], rows: &mut Records, remaining: &mut usize) -> Result<()> {
    let mut footer = bytes.last_chunk::<48>().ok_or(())?.as_slice();
    ensure(footer[40..] == 0xdb4775248b80fb57u64.to_le_bytes())?;
    let meta = handle(&mut footer)?;
    let index = handle(&mut footer)?;
    let body = &bytes[..bytes.len() - 48];
    block(body, meta, remaining)?;
    let index = block(body, index, remaining)?;
    let mut next = 0;
    entries(&index, |_, mut data| {
        let location = handle(&mut data)?;
        ensure(data.is_empty() && location.0 == next)?;
        let decoded = block(body, location, remaining)?;
        next += location.1 + 5;
        entries(&decoded, |key, value| {
            let tag = u64::from_le_bytes(key.last_chunk().copied().ok_or(())?);
            let payload = match tag & 255 {
                0 if value.is_empty() => None,
                1 => Some(value),
                _ => return Err(()),
            };
            rows.add(&key[..key.len() - 8], tag >> 8, payload)
        })
    })
}

pub(super) fn manifest_name(current: &[u8]) -> Result<&str> {
    let name = std::str::from_utf8(current)
        .map_err(|_| ())?
        .strip_suffix('\n')
        .ok_or(())?;
    let number = name.strip_prefix("MANIFEST-").ok_or(())?;
    ensure(!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))?;
    Ok(name)
}

#[cfg(test)]
pub(super) fn live(source: &mut Source) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
    snapshot(source).map(|(rows, _)| rows)
}

#[derive(Default)]
pub(super) struct Journal {
    pub(super) name: String,
    pub(super) length: usize,
    pub(super) last: u64,
    pub(super) base_count: usize,
    pub(super) base_bytes: usize,
    pub(super) count: usize,
    pub(super) decoded: usize,
    pub(super) keys: Vec<(u64, Vec<u8>)>,
}

pub(super) fn snapshot(source: &mut Source) -> Result<(Rows, Journal)> {
    let current = source.read("CURRENT", 128)?;
    let name = manifest_name(&current)?;
    let mut manifest = Manifest::default();
    log(&source.read(name, 4 << 20)?, |edit| manifest.edit(edit, source.comparator))?;
    ensure(manifest.comparator)?;
    let wal = manifest.wal.ok_or(())?;
    let mut rows = Records::default();
    let mut remaining = MAX_TOTAL;
    for (file, len) in manifest.tables {
        let data = source.read(&format!("{file:06}.ldb"), MAX_TOTAL)?;
        ensure(data.len() == len)?;
        table(&data, &mut rows, &mut remaining)?;
    }
    let mut logs = BTreeSet::new();
    for item in fs::read_dir(&source.path).map_err(|_| ())? {
        let name = item
            .map_err(|_| ())?
            .file_name()
            .into_string()
            .map_err(|_| ())?;
        if let Some(stem) = name.strip_suffix(".log") {
            let num = stem.parse::<usize>().map_err(|_| ())?;
            ensure(format!("{num:06}") == stem)?;
            if num >= wal || num == manifest.previous {
                ensure(logs.len() < 32 && logs.insert(num))?;
            }
        }
    }
    ensure(
        !logs.is_empty()
            && (wal == 0 || logs.contains(&wal))
            && (manifest.previous == 0 || logs.contains(&manifest.previous)),
    )?;
    let mut journal = Journal { last: manifest.last, ..Default::default() };
    let newest = logs.last().copied().ok_or(())?;
    for num in logs {
        if num == newest {
            rows.final_log = true;
            journal.base_count = rows.count;
            journal.base_bytes = rows.decoded;
        }
        journal.name = format!("{num:06}.log");
        let bytes = source.read(&journal.name, MAX_TOTAL)?;
        journal.length = bytes.len();
        log(&bytes, |batch| rows.batch(batch))?;
    }
    ensure(source.read("CURRENT", 128)? == current)?;
    journal.count = rows.count;
    journal.decoded = rows.decoded;
    let mut live = Rows::new();
    for (key, (seq, value, final_log)) in rows.rows {
        journal.last = journal.last.max(seq);
        if final_log {
            journal.keys.push((seq, key.clone()));
        }
        if let Some(value) = value { live.insert(key, value); }
    }
    Ok((live, journal))
}
