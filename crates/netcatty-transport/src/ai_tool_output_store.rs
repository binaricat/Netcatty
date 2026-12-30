use crate::ai_context_budget::text::{boundary, text};
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

#[path = "ai_tool_output_live.rs"]
pub(super) mod live;

pub const TOOL_OUTPUT_READ_MAX_CHARS: usize = 12_000;
pub const TOOL_OUTPUT_MAX_HANDLE_CHARS: usize = 4_000_000;
pub const TOOL_OUTPUT_MAX_HANDLES_PER_SESSION: usize = 64;
pub const TOOL_OUTPUT_MAX_CHARS_PER_SESSION: usize = 8_000_000;
pub const TOOL_OUTPUT_MAX_HANDLES_GLOBAL: usize = 256;
pub const TOOL_OUTPUT_MAX_CHARS_GLOBAL: usize = 32_000_000;
pub const TOOL_OUTPUT_TTL_MS: u64 = 30 * 60 * 1_000;
const TOOL_OUTPUT_SEARCH_CONTEXT_CHARS: usize = 320;
const TOOL_OUTPUT_SEARCH_MAX_MATCHES: usize = 20;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolOutputReadMode {
    #[default]
    Head,
    Tail,
    Full,
    Range,
    Search,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutputHandle {
    pub id: String,
    pub chat_session_id: String,
    pub capability_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub total_chars: usize,
    pub stored_chars: usize,
    pub source_truncated: bool,
    #[cfg(test)]
    #[serde(skip)]
    pub preview: String,
    pub stored_at: u64,
    pub accessed_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutputReadResult {
    pub handle_id: String,
    pub mode: ToolOutputReadMode,
    pub content: String,
    pub total_chars: usize,
    pub stored_chars: usize,
    pub source_truncated: bool,
    pub start_offset: usize,
    pub end_offset: usize,
    pub next_offset: usize,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_offsets: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub struct StoreToolOutputInput {
    pub chat_session_id: String,
    pub capability_id: String,
    pub content: RedactedModelOutput,
    pub session_id: Option<String>,
    #[cfg(test)]
    pub preview_chars: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadToolOutputInput {
    pub handle_id: String,
    #[serde(default)]
    pub mode: ToolOutputReadMode,
    #[serde(default, deserialize_with = "optional_count")]
    pub max_chars: Option<usize>,
    #[serde(default, deserialize_with = "optional_count")]
    pub offset: Option<usize>,
    pub query: Option<String>,
}

fn optional_count<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<usize>, D::Error> {
    Ok(Option::<f64>::deserialize(input)?.map(|number| number as usize))
}

pub struct RedactedModelOutput(String);

impl RedactedModelOutput {
    pub fn from_tool_result(name: &str, output: &str) -> Self {
        let masked = netcatty_domain::model_redaction::redact_result(output);
        Self(super::model_tool_result(name, &masked))
    }
}

struct StoredOutput {
    handle: ToolOutputHandle,
    content: std::sync::Arc<[u16]>,
}

const DENY_BITS: usize = 1 << 22;

struct LifecycleDenySet {
    seed: RandomState,
    bits: DenyBits,
}

// Keep exactly the same Bloom filter positions and collision semantics. Most
// profiles only set four bits per closed terminal. Bound tree overhead and
// switch to constant-time lookups for long-lived, high-churn sessions.
const SPARSE_LIMIT: usize = 8192;
enum DenyBits {
    Sparse(std::collections::BTreeSet<u32>),
    Dense(Box<[u64]>),
}

impl LifecycleDenySet {
    fn bits(&self, chat: Option<&str>, terminal: Option<&str>) -> [usize; 4] {
        let hash = self.seed.hash_one((chat, terminal));
        let step = (hash >> 32) | 1;
        std::array::from_fn(|i| hash.wrapping_add(i as u64 * step) as usize % DENY_BITS)
    }

    fn add(&mut self, chat: Option<&str>, terminal: Option<&str>) {
        let bits = self.bits(chat, terminal);
        match &mut self.bits {
            DenyBits::Sparse(set) => {
                set.extend(bits.map(|bit| bit as u32));
                if set.len() >= SPARSE_LIMIT {
                    let mut words = vec![0u64; DENY_BITS / 64].into_boxed_slice();
                    for &bit in set.iter() {
                        words[bit as usize / 64] |= 1 << (bit % 64);
                    }
                    self.bits = DenyBits::Dense(words);
                }
            }
            DenyBits::Dense(words) => {
                for bit in bits {
                    words[bit / 64] |= 1 << (bit % 64);
                }
            }
        }
    }

    fn contains(&self, chat: Option<&str>, terminal: Option<&str>) -> bool {
        self.bits(chat, terminal).into_iter().all(|bit| match &self.bits {
            DenyBits::Sparse(set) => set.contains(&(bit as u32)),
            DenyBits::Dense(words) => words[bit / 64] & (1 << (bit % 64)) != 0,
        })
    }
}

#[cfg(test)]
pub const LARGE_USER_INPUT_THRESHOLD: usize = 25_000;
pub const LARGE_USER_INPUT_HEAD_CHARS: usize = 12_000;
pub const LARGE_USER_INPUT_TAIL_CHARS: usize = 4_000;

fn sanitize_fs_segment(raw: &str) -> Option<String> {
    let sanitized: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        None
    } else {
        Some(sanitized)
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

pub(crate) fn remove_chat_disk_dir(root: &std::path::Path, chat: &str) {
    if let Some(seg) = sanitize_fs_segment(chat) {
        let _ = std::fs::remove_dir_all(root.join(seg));
    }
}

pub struct ToolOutputStore {
    inner: Mutex<ToolOutputStoreInner>,
    disk_root: Option<std::path::PathBuf>,
    max_handle_chars: usize,
    max_handles_per_session: usize,
    max_chars_per_session: usize,
    max_handles_global: usize,
    max_chars_global: usize,
    now: fn() -> u64,
}

struct ToolOutputStoreInner {
    lru: VecDeque<StoredOutput>,
    denied: LifecycleDenySet,
}

impl ToolOutputStoreInner {
    fn prune_expired(&mut self, now: u64) {
        self.lru
            .retain(|entry| now.saturating_sub(entry.handle.accessed_at) < TOOL_OUTPUT_TTL_MS);
    }

    fn touch(&mut self, chat: &str, id: &str, now: u64) -> Option<&StoredOutput> {
        self.prune_expired(now);
        let index = self
            .lru
            .iter()
            .position(|entry| entry.handle.chat_session_id == chat && entry.handle.id == id)?;
        let mut entry = self.lru.remove(index)?;
        entry.handle.accessed_at = now;
        self.lru.push_back(entry);
        self.lru.back()
    }

    fn enforce_limits(&mut self, chat: Option<&str>, max_handles: usize, max_chars: usize) {
        let mut count = 0;
        let mut chars = 0;
        for entry in self
            .lru
            .iter()
            .filter(|entry| chat.is_none_or(|id| entry.handle.chat_session_id == id))
        {
            count += 1;
            chars += entry.content.len();
        }
        self.lru.retain(|entry| {
            if chat.is_some_and(|id| entry.handle.chat_session_id != id)
                || (count <= max_handles && chars <= max_chars)
            {
                return true;
            }
            count -= 1;
            chars -= entry.content.len();
            false
        });
    }
}

impl ToolOutputStore {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_optional_disk_root(None)
    }

    pub fn with_disk_root(root: std::path::PathBuf) -> Self {
        Self::with_optional_disk_root(Some(root))
    }

    fn with_optional_disk_root(disk_root: Option<std::path::PathBuf>) -> Self {
        Self {
            inner: Mutex::new(ToolOutputStoreInner {
                lru: VecDeque::new(),
                denied: LifecycleDenySet {
                    seed: RandomState::new(),
                    bits: DenyBits::Sparse(Default::default()),
                },
            }),
            disk_root,
            max_handle_chars: TOOL_OUTPUT_MAX_HANDLE_CHARS,
            max_handles_per_session: TOOL_OUTPUT_MAX_HANDLES_PER_SESSION,
            max_chars_per_session: TOOL_OUTPUT_MAX_CHARS_PER_SESSION,
            max_handles_global: TOOL_OUTPUT_MAX_HANDLES_GLOBAL,
            max_chars_global: TOOL_OUTPUT_MAX_CHARS_GLOBAL,
            now: now_ms,
        }
    }

    fn persist_to_disk(&self, handle: &ToolOutputHandle, utf8_content: &str) {
        let Some(ref root) = self.disk_root else {
            return;
        };
        let (Some(chat_seg), Some(id_seg)) = (
            sanitize_fs_segment(&handle.chat_session_id),
            sanitize_fs_segment(&handle.id),
        ) else {
            return;
        };
        let dir = root.join(chat_seg);
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let meta_path = dir.join(format!("{id_seg}.json"));
        let txt_path = dir.join(format!("{id_seg}.txt"));
        if let Ok(meta_json) = serde_json::to_vec(handle) {
            let _ = std::fs::write(&meta_path, meta_json);
            let _ = std::fs::write(&txt_path, utf8_content.as_bytes());
        }
    }

    fn restore_from_disk(&self, chat: &str, id: &str, now: u64) -> Option<StoredOutput> {
        let root = self.disk_root.as_ref()?;
        let chat_seg = sanitize_fs_segment(chat)?;
        let id_seg = sanitize_fs_segment(id)?;
        let dir = root.join(chat_seg);
        let meta_bytes = std::fs::read(dir.join(format!("{id_seg}.json"))).ok()?;
        let txt = std::fs::read_to_string(dir.join(format!("{id_seg}.txt"))).ok()?;
        let mut handle: ToolOutputHandle = serde_json::from_slice(&meta_bytes).ok()?;
        if handle.chat_session_id != chat || handle.id != id {
            return None;
        }
        handle.accessed_at = now;
        let units: Vec<u16> = txt.encode_utf16().collect();
        Some(StoredOutput {
            handle,
            content: units.into(),
        })
    }

    pub fn store(&self, input: StoreToolOutputInput) -> Option<ToolOutputHandle> {
        self.store_with_id(input, None)
    }

    pub fn store_with_id(
        &self,
        input: StoreToolOutputInput,
        custom_id: Option<String>,
    ) -> Option<ToolOutputHandle> {
        let chat = input.chat_session_id.as_str();
        if chat.trim().is_empty()
            || input
                .session_id
                .as_deref()
                .is_some_and(|id| id.trim().is_empty())
        {
            return None;
        }
        let total_chars = input.content.0.encode_utf16().count();
        let content = retain_bounded_content(&input.content.0, total_chars, self.max_handle_chars);
        let persisted_utf8 = text(&content);
        let mut inner = self.inner.lock();
        if inner.denied.contains(Some(chat), None)
            || input.session_id.as_deref().is_some_and(|term| {
                inner.denied.contains(None, Some(term))
                    || inner.denied.contains(Some(chat), Some(term))
            })
        {
            return None;
        }
        let now = (self.now)();
        inner.prune_expired(now);
        let handle_id = custom_id
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| format!("tool-output-{}", uuid::Uuid::new_v4()));
        inner
            .lru
            .retain(|entry| !(entry.handle.chat_session_id == chat && entry.handle.id == handle_id));
        let handle = ToolOutputHandle {
            id: handle_id,
            chat_session_id: chat.to_owned(),
            capability_id: input.capability_id,
            session_id: input.session_id,
            total_chars,
            stored_chars: content.len(),
            source_truncated: content.len() < total_chars,
            #[cfg(test)]
            preview: text(&content[..boundary(&content, input.preview_chars.unwrap_or(240))]),
            stored_at: now,
            accessed_at: now,
        };
        inner.lru.push_back(StoredOutput {
            handle: handle.clone(),
            content: content.into(),
        });
        inner.enforce_limits(
            Some(chat),
            self.max_handles_per_session,
            self.max_chars_per_session,
        );
        inner.enforce_limits(None, self.max_handles_global, self.max_chars_global);
        let kept = inner
            .lru
            .back()
            .is_some_and(|entry| entry.handle.id == handle.id);
        drop(inner);
        if kept {
            self.persist_to_disk(&handle, &persisted_utf8);
            Some(handle)
        } else {
            None
        }
    }

    #[cfg(test)]
    /// Compatibility for fixed-threshold callers. Never replace the input
    /// with a partial preview if its complete model-visible copy cannot be saved.
    pub fn fit_large_user_input_for_model(&self, chat: &str, input: &str) -> String {
        self.fit_large_user_input_for_budget(chat, input, |text| text.chars().count() <= LARGE_USER_INPUT_THRESHOLD)
            .unwrap_or_else(|| input.to_owned())
    }

    /// Return a model-visible input that fits the caller's budget, or None
    /// if it cannot be preserved in full. Test the full-storage quota before
    /// creating a handle so an unsavable paste cannot evict older outputs.
    pub fn fit_large_user_input_for_budget(
        &self,
        chat: &str,
        input: &str,
        fits: impl Fn(&str) -> bool,
    ) -> Option<String> {
        if fits(input) { return Some(input.to_owned()); }
        let max_complete_units = self.max_handle_chars.min(self.max_chars_per_session).min(self.max_chars_global);
        if chat.trim().is_empty() || self.max_handles_per_session == 0 || self.max_handles_global == 0
            || input.encode_utf16().take(max_complete_units.saturating_add(1)).count() > max_complete_units
        { return None; }
        // The original transcript stays in chat history; credentials must not
        // enter the saved-output store as unmasked model-facing data.
        let safe = super::secret_redaction::redact_secrets_for_model(input, Some(chat));
        if fits(&safe) { return Some(safe); }
        let units = safe.encode_utf16().count();
        if units > max_complete_units { return None; }
        let total_chars = safe.chars().count();
        let handle_id = format!("user-input-{:016x}", fnv1a_64(safe.as_bytes()));
        let notice = format!("[Large user input saved in full (model-visible copy, {total_chars} characters) as handle \"{handle_id}\" — use tool_output_read(handleId=\"{handle_id}\", mode=\"range\", offset=..., maxChars=...) to read omitted instructions or constraints before acting.]");
        let preview = |head: usize, tail: usize| {
            let head = safe.chars().take(head).collect::<String>();
            let tail = safe.chars().skip(total_chars.saturating_sub(tail)).collect::<String>();
            format!("{head}\n\n{notice}\n\n{tail}")
        };
        // Do not consume quota before checking that a complete handle reference fits.
        let fitted = [preview(LARGE_USER_INPUT_HEAD_CHARS, LARGE_USER_INPUT_TAIL_CHARS), preview(256, 256), notice]
            .into_iter().find(|text| text.len() < safe.len() && fits(text))?;
        let saved = self.store_with_id(StoreToolOutputInput {
            chat_session_id: chat.to_owned(), capability_id: "user_input".into(),
            session_id: None, content: RedactedModelOutput(safe),
            #[cfg(test)]
            preview_chars: Some(240),
        }, Some(handle_id))?;
        let current = self.get(chat, &saved.id)?;
        if current.source_truncated || current.stored_chars != units || current.total_chars != units { return None; }
        Some(fitted)
    }

    fn is_handle_denied(inner: &ToolOutputStoreInner, chat: &str, session_id: Option<&str>) -> bool {
        inner.denied.contains(Some(chat), None)
            || session_id.is_some_and(|term| {
                inner.denied.contains(None, Some(term))
                    || inner.denied.contains(Some(chat), Some(term))
            })
    }

    pub fn get(&self, chat: &str, id: &str) -> Option<ToolOutputHandle> {
        let now = (self.now)();
        let mut inner = self.inner.lock();
        if let Some(entry) = inner.touch(chat, id, now) {
            return Some(entry.handle.clone());
        }
        if inner.denied.contains(Some(chat), None) {
            return None;
        }
        drop(inner);
        let restored = self.restore_from_disk(chat, id, now)?;
        let mut inner = self.inner.lock();
        if Self::is_handle_denied(&inner, chat, restored.handle.session_id.as_deref()) {
            return None;
        }
        let handle = restored.handle.clone();
        inner.lru.push_back(restored);
        Some(handle)
    }

    pub fn list_pending_handles(&self, chat: &str) -> Vec<ToolOutputHandle> {
        let mut inner = self.inner.lock();
        inner.prune_expired((self.now)());
        inner
            .lru
            .iter()
            .filter(|entry| entry.handle.chat_session_id == chat)
            .map(|entry| entry.handle.clone())
            .collect()
    }

    pub fn prune_session(&self, chat: &str) {
        let mut inner = self.inner.lock();
        inner.denied.add(Some(chat), None);
        inner
            .lru
            .retain(|entry| entry.handle.chat_session_id != chat);
        drop(inner);
        if let Some(ref root) = self.disk_root {
            remove_chat_disk_dir(root, chat);
        }
    }

    #[cfg(test)]
    pub fn prune_terminal_session(&self, chat: &str, terminal: &str) {
        let mut inner = self.inner.lock();
        inner.denied.add(Some(chat), Some(terminal));
        inner.lru.retain(|entry| {
            entry.handle.chat_session_id != chat
                || entry.handle.session_id.as_deref() != Some(terminal)
        });
    }

    pub fn prune_terminal_session_everywhere(&self, terminal: &str) {
        let mut inner = self.inner.lock();
        inner.denied.add(None, Some(terminal));
        inner
            .lru
            .retain(|entry| entry.handle.session_id.as_deref() != Some(terminal));
    }

    pub fn read_chunk(
        &self,
        chat: &str,
        input: &ReadToolOutputInput,
    ) -> Option<ToolOutputReadResult> {
        let now = (self.now)();
        let mut inner = self.inner.lock();
        if inner.touch(chat, &input.handle_id, now).is_none() {
            if inner.denied.contains(Some(chat), None) {
                return None;
            }
            drop(inner);
            let restored = self.restore_from_disk(chat, &input.handle_id, now)?;
            inner = self.inner.lock();
            if Self::is_handle_denied(&inner, chat, restored.handle.session_id.as_deref()) {
                return None;
            }
            inner.lru.push_back(restored);
        }
        let entry = inner.touch(chat, &input.handle_id, now)?;
        let snapshot = entry.content.clone();
        let body = &snapshot[..];
        let limit = input
            .max_chars
            .unwrap_or(TOOL_OUTPUT_READ_MAX_CHARS)
            .clamp(1, TOOL_OUTPUT_READ_MAX_CHARS);
        let start = match input.mode {
            ToolOutputReadMode::Head | ToolOutputReadMode::Full => 0,
            ToolOutputReadMode::Tail => body.len().saturating_sub(limit),
            ToolOutputReadMode::Range | ToolOutputReadMode::Search => {
                input.offset.unwrap_or_default().min(body.len())
            }
        };
        let mut result = ToolOutputReadResult {
            handle_id: entry.handle.id.clone(),
            mode: input.mode,
            total_chars: entry.handle.total_chars,
            stored_chars: body.len(),
            source_truncated: entry.handle.source_truncated,
            start_offset: start,
            end_offset: 0,
            next_offset: 0,
            has_more: false,
            content: String::new(),
            match_offsets: None,
            error: None,
        };
        drop(inner);
        if input.mode == ToolOutputReadMode::Search {
            result.search(body, input.query.as_deref().unwrap_or_default(), limit);
            self.get(chat, &input.handle_id)?;
        } else {
            result.start_offset = boundary(body, start);
            if result.start_offset < start && input.mode == ToolOutputReadMode::Tail {
                result.start_offset += 2;
            }
            // Align the source cursor before counting the requested UTF-16 units.
            result.end_offset = boundary(body, result.start_offset + limit);
            result.content = text(&body[result.start_offset..result.end_offset]);
            let too_small = result.start_offset == result.end_offset
                && (result.start_offset < body.len()
                    || (input.mode == ToolOutputReadMode::Tail && !body.is_empty()));
            if too_small {
                result.error = Some("Read limit too small for the next character. Do not repeat this range with the same limit.".into());
            }
            result.has_more = !too_small && result.end_offset < body.len();
        }
        result.next_offset = result.end_offset;
        Some(result)
    }
}

fn retain_bounded_content(content: &str, total: usize, limit: usize) -> Vec<u16> {
    if total <= limit {
        return content.encode_utf16().collect();
    }
    let marker = format!(
        "\n\n[... source output exceeded local handle limit; {} chars omitted ...]\n\n",
        total - limit
    );
    let head = if marker.len() >= limit {
        limit
    } else {
        (limit - marker.len()) / 2
    };
    let mut units: Vec<_> = content.encode_utf16().take(head).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    if marker.len() < limit {
        let tail = limit - marker.len() - head;
        units.extend(marker.encode_utf16());
        units.extend(
            content
                .encode_utf16()
                .skip(total - tail)
                .skip_while(|c| matches!(c, 0xdc00..=0xdfff)),
        );
    }
    units
}

impl ToolOutputReadResult {
    fn search(&mut self, body: &[u16], query: &str, limit: usize) {
        let offsets = self.match_offsets.insert(Vec::new());
        if query.is_empty() {
            let message = "Search query is required.";
            self.content = message[..limit.min(message.len())].into();
            return;
        }
        let mut cursor = boundary(body, self.start_offset);
        if cursor < self.start_offset {
            cursor += 2;
        }
        // Match JavaScript's length-preserving case fold for capital dotted I.
        let original = text(&body[cursor..]).replace('İ', "i");
        let folded = original.to_lowercase();
        let needle = query.replace('İ', "i").to_lowercase();
        let mut chars = original.chars().peekable();
        let mut folded_byte = 0;
        let mut original_unit = cursor;
        let mut original_offset = |byte: usize, round_up: bool| {
            while folded_byte < byte {
                let Some(&c) = chars.peek() else { break };
                let width = c.to_lowercase().map(char::len_utf8).sum::<usize>();
                if !round_up && folded_byte + width > byte {
                    break;
                }
                folded_byte += width;
                original_unit += c.len_utf16();
                chars.next();
            }
            original_unit
        };
        let mut remaining = limit;
        for (index, _) in folded.match_indices(&needle) {
            let pos = original_offset(index, false);
            let after = original_offset(index + needle.len(), true);
            let left = boundary(body, pos.saturating_sub(TOOL_OUTPUT_SEARCH_CONTEXT_CHARS));
            let right = boundary(body, after + TOOL_OUTPUT_SEARCH_CONTEXT_CHARS);
            let prefix = format!("[match offset={pos}]\n");
            let size = prefix.len() + right - left;
            if !offsets.is_empty() {
                if offsets.len() == TOOL_OUTPUT_SEARCH_MAX_MATCHES || size + 2 > remaining {
                    self.has_more = true;
                    break;
                }
                self.content.push_str("\n\n");
                remaining -= 2;
            }
            self.content
                .push_str(&prefix[..prefix.len().min(remaining)]);
            let available = remaining.saturating_sub(prefix.len());
            self.content.push_str(&text(
                &body[left..boundary(body, right.min(left + available))],
            ));
            remaining = remaining.saturating_sub(size);
            offsets.push(pos);
            self.end_offset = after;
        }
        if offsets.is_empty() {
            self.end_offset = body.len();
            let message = "No matches found.";
            self.content = message[..limit.min(message.len())].into();
        }
    }
}

#[cfg(test)]
#[path = "ai_tool_output_store_tests.rs"]
mod tests;
