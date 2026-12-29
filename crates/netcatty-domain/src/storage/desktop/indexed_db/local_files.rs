//! Large uncompressed Blink values can hold many individually valid files.
//! Index their byte ranges first. Only materialize a range if the regular
//! structured-clone decoder places it in a message attachment.
use super::*;
use base64::Engine as _;
use sha2::Digest;
use std::io::{BufReader, Seek, SeekFrom};

const MAX_FILE: usize = 20 << 20;
const MAX_ENCODED: usize = MAX_FILE.div_ceil(3) * 4;

fn integer(input: &mut impl Read, wire: &mut Vec<u8>) -> Result<usize> {
    let start = wire.len();
    for _ in 0..9 {
        let mut b = [0];
        input.read_exact(&mut b).map_err(|_| ())?;
        wire.push(b[0]);
        if b[0] < 128 {
            return varint(&mut &wire[start..]);
        }
    }
    Err(())
}

impl Decoder<'_> {
    pub(super) fn stream_chat(
        &mut self,
        file: File,
        meta: fs::Metadata,
        header: [u8; 17],
        device: &Device,
        attachment_budget: &mut usize,
    ) -> Result<Option<Value>> {
        let mut input = BufReader::new(file);
        let mut wire = header.to_vec();
        let mut ranges = BTreeMap::new();
        let budget = self.source.remaining.min(self.limit).min(MAX_CHAT);
        let mut base64 = false;
        let mut skipped = 0usize;
        if meta.len() > (budget + *attachment_budget) as u64 {
            return Ok(None);
        }
        // This pass copies tokens, not arbitrary substring matches. Container
        // structure, references, lengths and node limits are checked by blink.
        while (wire.len() + skipped) < meta.len() as usize {
            if wire.len() >= budget {
                return Ok(None);
            }
            let mut tag = [0];
            input.read_exact(&mut tag).map_err(|_| ())?;
            wire.push(tag[0]);
            let mut next = false;
            let len = match tag[0] {
                b'"' | b'S' | b'c' => {
                    let start = wire.len();
                    let n = integer(&mut input, &mut wire)?;
                    if base64 && tag[0] != b'c' && (MAX_ROW..=MAX_ENCODED).contains(&n) {
                        let pos = wire.len() + skipped;
                        ensure(pos + n <= meta.len() as usize)?;
                        input.seek_relative(n as i64).map_err(|_| ())?;
                        let token = Uuid::new_v4().to_string();
                        wire.truncate(start);
                        wire.push(token.len() as u8);
                        wire.extend(token.as_bytes());
                        skipped = pos + n - wire.len();
                        ranges.insert(token, (pos, n));
                        base64 = false;
                        continue;
                    }
                    n
                }
                b'^' | b'I' | b'U' | b'{' | b'A' | b'a' => {
                    integer(&mut input, &mut wire)?;
                    0
                }
                b'$' | b'@' => {
                    integer(&mut input, &mut wire)?;
                    integer(&mut input, &mut wire)?;
                    0
                }
                b'N' => 8,
                0 | b'o' | b'T' | b'F' | b'0' | b'_' => 0,
                _ => return Err(()),
            };
            let start = wire.len();
            if start + len > budget {
                return Ok(None);
            }
            wire.resize(start + len, 0);
            input.read_exact(&mut wire[start..]).map_err(|_| ())?;
            if matches!(tag[0], b'"' | b'S') {
                next = &wire[start..] == b"base64Data";
            }
            base64 = next;
        }
        if wire.len() > budget {
            return Ok(None);
        }
        self.source.remaining -= wire.len();
        let mut row = blink::decode(&wire, &mut self.limit, &mut self.nodes, MAX_CHAT)?;
        drop(wire);
        let mut used = BTreeSet::new();
        let mut session_bytes = 0;
        for message in row
            .get_mut("messages")
            .and_then(Value::as_array_mut)
            .ok_or(())?
        {
            for field in ["attachments", "images"] {
                for item in message
                    .get_mut(field)
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    let Some(token) = item["base64Data"].as_str() else {
                        continue;
                    };
                    let Some(&(pos, len)) = ranges.get(token) else {
                        continue;
                    };
                    session_bytes += len;
                    if session_bytes > MAX_HISTORY || len > *attachment_budget {
                        return Ok(None);
                    }
                    *attachment_budget -= len;
                    used.insert(token.to_owned());
                    input.seek(SeekFrom::Start(pos as u64)).map_err(|_| ())?;
                    let mut data = vec![0; len];
                    input.read_exact(&mut data).map_err(|_| ())?;
                    let bytes = BASE64.decode(data).map_err(|_| ())?;
                    ensure(bytes.len() <= MAX_FILE)?;
                    let id = format!("{:x}", Sha256::digest(&bytes));
                    let key = format!("chat-attachment-{id}");
                    let sealed = device.protect_private_data(&key, &bytes).map_err(|_| ())?;
                    FileVaultStore::write_atomic(&device.root.join(key), sealed.as_bytes())
                        .map_err(|_| ())?;
                    item["base64Data"] = "".into();
                    item["localAttachment"] = id.into();
                }
            }
        }
        let after = input.get_ref().metadata().map_err(|_| ())?;
        ensure(
            used.len() == ranges.len()
                && after.len() == meta.len()
                && after.modified().ok() == meta.modified().ok(),
        )?;
        Ok(Some(row))
    }
}

impl FileVaultStore {
    // The vault writer lock covers both import and garbage collection. Never
    // remove old files until the replacement vault has been published.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::storage) fn prune_chat_files(&self, live: &BTreeSet<String>) {
        let Ok(entries) = fs::read_dir(&self.root_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_prefix("chat-attachment-"))
            else {
                continue;
            };
            if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) && !live.contains(id) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::storage) fn chat_file_ids(rows: &[Value]) -> BTreeSet<String> {
        rows.iter()
            .flat_map(|row| row["messages"].as_array().into_iter().flatten())
            .flat_map(|m| {
                ["images", "attachments"]
                    .into_iter()
                    .flat_map(move |k| m[k].as_array().into_iter().flatten())
            })
            .filter_map(|a| a["localAttachment"].as_str().map(str::to_owned))
            .collect()
    }

    pub fn expand_chat_files(
        &self,
        row: &mut Value,
        budget: &mut usize,
    ) -> std::result::Result<(), DomainError> {
        for message in row
            .get_mut("messages")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            for field in ["attachments", "images"] {
                for item in message
                    .get_mut(field)
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    let Some(id) = item["localAttachment"].as_str() else {
                        continue;
                    };
                    let data = self.chat_attachment(id).ok_or_else(|| {
                        DomainError::Storage("Cannot read a protected chat attachment".into())
                    })?;
                    *budget = budget.checked_sub(data.len()).ok_or_else(|| {
                        DomainError::Storage("Chat backup exceeds size limit".into())
                    })?;
                    item["base64Data"] = data.into();
                    item.as_object_mut().unwrap().remove("localAttachment");
                }
            }
        }
        Ok(())
    }

    pub fn chat_attachment(&self, id: &str) -> Option<String> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let key = format!("chat-attachment-{id}");
        let mut sealed = String::new();
        open(&self.root_dir.join(&key))
            .ok()?
            .take((MAX_ENCODED + 128) as u64)
            .read_to_string(&mut sealed)
            .ok()?;
        let bytes = self
            .device
            .as_ref()?
            .reveal_private_data(&key, &sealed)
            .ok()?;
        (bytes.len() <= MAX_FILE && format!("{:x}", Sha256::digest(&bytes)) == id)
            .then(|| BASE64.encode(&*bytes))
    }
}
