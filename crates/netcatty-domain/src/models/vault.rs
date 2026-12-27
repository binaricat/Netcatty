//! Keychain, PortForwardRule, Snippet, Note, KnownHost, RemoteDesktopCert, and ConnectionLog models.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    EntityId, HostIconColorId, HostIconColorMode, HostIconId, HostIconMode, HostProtocol,
    MultiLineRunMode, TimestampMs,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyType {
    #[serde(rename = "RSA")]
    Rsa,
    #[serde(rename = "ECDSA")]
    Ecdsa,
    #[serde(rename = "ED25519")]
    Ed25519,
    #[serde(rename = "ED25519-SK")]
    Ed25519Sk,
    #[serde(rename = "ECDSA-SK")]
    EcdsaSk,
}

impl KeyType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rsa => "RSA",
            Self::Ecdsa => "ECDSA",
            Self::Ed25519 => "ED25519",
            Self::Ed25519Sk => "ED25519-SK",
            Self::EcdsaSk => "ECDSA-SK",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeySource {
    Generated,
    Imported,
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyCategory {
    Key,
    Certificate,
    Identity,
}

/// Wire-compatible SSHKey (`../netcatty/domain/models/connection.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKey {
    pub id: EntityId,
    pub label: String,
    #[serde(rename = "type")]
    pub key_type: KeyType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_size: Option<u32>,
    pub private_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_passphrase: Option<bool>,
    pub source: KeySource,
    pub category: KeyCategory,
    pub created: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

/// Typed Certificate wrapper backed by the same Keychain wire shape (`category == Certificate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Certificate {
    pub id: EntityId,
    pub label: String,
    pub key_type: KeyType,
    pub certificate: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    pub created: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl From<Certificate> for SshKey {
    fn from(cert: Certificate) -> Self {
        Self {
            id: cert.id,
            label: cert.label,
            key_type: cert.key_type,
            key_size: None,
            private_key: cert.private_key.unwrap_or_default(),
            public_key: cert.public_key,
            certificate: Some(cert.certificate),
            passphrase: None,
            save_passphrase: None,
            source: KeySource::Imported,
            category: KeyCategory::Certificate,
            created: cert.created,
            file_path: None,
            order: cert.order,
            extras: cert.extras,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IdentityAuthMethod {
    Password,
    Key,
    Certificate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub id: EntityId,
    pub label: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    pub auth_method: IdentityAuthMethod,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<EntityId>,
    pub created: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardType {
    Local,
    Remote,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardStatus {
    #[default]
    Inactive,
    Connecting,
    Active,
    Error,
    Unknown,
}

/// Wire-compatible `PortForwardingRule` (`../netcatty/domain/models/portForwarding.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortForwardRule {
    pub id: EntityId,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(rename = "type")]
    pub kind: PortForwardType,
    pub local_port: u16,
    pub bind_address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_start: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_reconnect: Option<bool>,
    /// Runtime projection for UI; authoritative status lives in `PortForwardService`.
    #[serde(default)]
    pub status: PortForwardStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<TimestampMs>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnippetKind {
    Snippet,
    Script,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLanguage {
    Javascript,
    Python,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScriptTrigger {
    Manual,
    OnConnect,
    OnOutput,
}

/// Hierarchical slash-separated package path (matches `snippetPackages: string[]`).
pub type SnippetPackage = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub id: EntityId,
    pub label: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<SnippetPackage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub targets: Option<Vec<EntityId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_groups: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub targets_all_hosts: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_auto_run: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_line_run_mode: Option<MultiLineRunMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<SnippetKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<ScriptLanguage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<ScriptTrigger>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger_pattern: Option<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

/// Wire-compatible `VaultNote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: EntityId,
    pub title: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked_host_ids: Option<Vec<EntityId>>,
    pub created_at: TimestampMs,
    pub updated_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_pinned: Option<bool>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHost {
    pub id: EntityId,
    pub hostname: String,
    pub port: u16,
    pub key_type: String,
    pub public_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub discovered_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<TimestampMs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub converted_to_host_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

/// Trusted Remote Desktop (RDP/VNC) TLS certificate record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopCert {
    pub id: EntityId,
    pub hostname: String,
    pub port: u16,
    pub protocol: String, // "rdp" | "vnc"
    pub subject: String,
    pub fingerprint_sha256: String,
    pub trusted_at: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<TimestampMs>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellHistoryEntry {
    pub id: EntityId,
    pub command: String,
    pub host_id: EntityId,
    pub host_label: String,
    pub session_id: EntityId,
    pub timestamp: TimestampMs,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopRecordingClip {
    pub id: EntityId,
    pub started_at: TimestampMs,
    pub ended_at: TimestampMs,
    pub duration_ms: u64,
    pub bytes: u64,
    pub mime_type: String,
    pub has_audio: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_thumbnail: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSessionEvent {
    pub id: EntityId,
    pub timestamp: TimestampMs,
    pub kind: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopResolution {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopSessionMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<RemoteDesktopResolution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunneled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor_count: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disconnect_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_id: Option<EntityId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionLog {
    pub id: EntityId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<EntityId>,
    pub host_id: EntityId,
    pub host_label: String,
    pub hostname: String,
    pub username: String,
    pub protocol: HostProtocol,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_os: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_distro: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_icon_mode: Option<HostIconMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_icon_id: Option<HostIconId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_icon_color_mode: Option<HostIconColorMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_icon_color: Option<HostIconColorId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_icon_color_custom: Option<String>,
    pub start_time: TimestampMs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time: Option<TimestampMs>,
    pub local_username: String,
    pub local_hostname: String,
    pub saved: bool,
    // Snapshots, history rows and replay tabs share the immutable text.
    // Serde still reads and writes the existing terminalData string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_data: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_id: Option<EntityId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recordings: Option<Vec<RemoteDesktopRecordingClip>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_desktop_meta: Option<RemoteDesktopSessionMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_desktop_events: Option<Vec<RemoteDesktopSessionEvent>>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

// ============================================================================
// Vault Notes Sanitization, Markdown Import/Export & 3-Way Reconciliation
// (`domain/notes.ts`, `domain/vaultNotesReconciliation.ts`,
// `10a-122`, `10a-129`, `10a-134`, `10a-361`, `10a-362`)
// ============================================================================

fn clean_note_string_vec(values: Option<Vec<String>>) -> Option<Vec<String>> {
    let items = values?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in items {
        let trimmed = raw.trim().to_string();
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            out.push(trimmed);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn clean_note_group_path(value: &str) -> String {
    value
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn ancestor_note_group_paths(path: &str) -> Vec<String> {
    let clean = clean_note_group_path(path);
    let segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    (1..=segs.len()).map(|n| segs[..n].join("/")).collect()
}

pub fn sanitize_note_title(title: &str) -> String {
    title.trim().to_string()
}

/// Sanitize a single `Note` (`domain/notes.ts:26-49`, `10a-122`).
pub fn sanitize_vault_note(mut note: Note, now_ms: TimestampMs) -> Note {
    if note.id.trim().is_empty() {
        note.id = uuid::Uuid::new_v4().to_string();
    }
    note.title = sanitize_note_title(&note.title);
    note.group = note
        .group
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    note.tags = clean_note_string_vec(note.tags);
    note.linked_host_ids = clean_note_string_vec(note.linked_host_ids);
    if note.created_at <= 0 {
        note.created_at = now_ms;
    }
    if note.updated_at <= 0 {
        note.updated_at = note.created_at;
    }
    if note.is_pinned != Some(true) {
        note.is_pinned = None;
    }
    note
}

/// Native clients previously derived IDs from the note count. Keep the first
/// occurrence (the record existing ID-based links resolved to) and rekey only
/// later collisions. Reserve every existing ID, including IDs later in the file.
pub fn duplicate_note_id_repairs<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<(usize, String)> {
    let mut existing = std::collections::HashSet::new();
    let mut duplicates = Vec::new();
    for (index, id) in ids.into_iter().enumerate() {
        if !existing.insert(id.to_owned()) {
            duplicates.push(index);
        }
    }
    duplicates.into_iter().map(|index| {
        let replacement = loop {
            let id = uuid::Uuid::new_v4().to_string();
            if existing.insert(id.clone()) {
                break id;
            }
        };
        (index, replacement)
    }).collect()
}

pub fn repair_duplicate_note_ids(notes: &mut [Note]) {
    for (index, id) in duplicate_note_id_repairs(notes.iter().map(|note| note.id.as_str())) {
        notes[index].id = id;
    }
}

#[path = "vault_order.rs"]
mod vault_order;
pub use vault_order::{
    apply_forward_order, apply_note_order, next_forward_order, next_note_order, next_snippet_order,
    ordered_forward_rules,
    ordered_notes,
};

/// Sanitize and normalize vault note ordering (`domain/notes.ts:51-52`, `10a-122`).
pub fn normalize_vault_notes(notes: Vec<Note>, now_ms: TimestampMs) -> Vec<Note> {
    let mut out: Vec<Note> = notes
        .into_iter()
        .map(|n| sanitize_vault_note(n, now_ms))
        .collect();
    let orders = vault_order::orders(out.iter().map(|n| n.order));
    for (note, order) in out.iter_mut().zip(orders) {
        note.order = Some(order);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultNotesExportScope {
    All,
    Group(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultNoteMarkdownExportFile {
    pub name: String,
    pub content: String,
}

fn is_reserved_windows_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || ((lower.starts_with("com") || lower.starts_with("lpt"))
            && lower.len() == 4
            && matches!(lower.as_bytes()[3], b'1'..=b'9'))
}

pub fn sanitize_note_export_file_name_part(value: Option<&str>, fallback: &str) -> String {
    let replaced: String = value
        .unwrap_or("")
        .trim()
        .chars()
        .map(|c| {
            if (c as u32) < 32 || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '-'
            } else {
                c
            }
        })
        .collect();
    let collapsed = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = collapsed.trim_end_matches('.').trim();
    let safe = if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        fallback.to_string()
    } else {
        cleaned.to_string()
    };
    let (stem, ext) = match safe.find('.') {
        Some(idx) => (&safe[..idx], &safe[idx..]),
        None => (safe.as_str(), ""),
    };
    let without_reserved = if is_reserved_windows_stem(stem.trim_end()) {
        format!("{}_{}", stem.trim_end(), ext)
    } else {
        safe
    };
    // Electron slices UTF-16 before TextEncoder replaces any split surrogate.
    let units: Vec<u16> = without_reserved.encode_utf16().take(120).collect();
    let truncated = String::from_utf16_lossy(&units);
    if truncated.is_empty() {
        fallback.to_string()
    } else {
        truncated
    }
}

pub fn is_note_group_inside(path: Option<&str>, group: &str) -> bool {
    let clean_path = path.map(clean_note_group_path).unwrap_or_default();
    let clean_group = clean_note_group_path(group);
    !clean_group.is_empty()
        && (clean_path == clean_group || clean_path.starts_with(&format!("{clean_group}/")))
}

/// Export Markdown files preserving folder hierarchy and case-insensitively deduplicating
/// colliding filenames, directory/file clashes, and colliding sanitized group paths
/// (`domain/notes.ts:203-264`, `10a-129`).
pub fn build_vault_note_markdown_export_files(
    notes: &[Note],
    scope: &VaultNotesExportScope,
    now_ms: TimestampMs,
) -> Vec<VaultNoteMarkdownExportFile> {
    let mut normalized = normalize_vault_notes(notes.to_vec(), now_ms);
    normalized.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| crate::collation::compare(&a.id, &b.id)));
    let notes_for_export: Vec<Note> = match scope {
        VaultNotesExportScope::All => normalized,
        VaultNotesExportScope::Group(g) => {
            let group = clean_note_group_path(g);
            if group.is_empty() {
                Vec::new()
            } else {
                normalized
                    .into_iter()
                    .filter(|n| is_note_group_inside(n.group.as_deref(), &group))
                    .collect()
            }
        }
    };

    let mut group_paths_seen = std::collections::HashSet::new();
    let mut group_paths: Vec<String> = Vec::new();
    for note in &notes_for_export {
        if let Some(g) = note.group.as_deref() {
            let clean = clean_note_group_path(g);
            let segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
            for depth in 1..=segs.len() {
                let path = segs[..depth].join("/");
                if group_paths_seen.insert(path.clone()) {
                    group_paths.push(path);
                }
            }
        }
    }
    group_paths.sort_by_key(|p| p.split('/').count());

    let mut exported_group_segments: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut used_dir_names_by_parent: std::collections::HashMap<
        String,
        std::collections::HashSet<String>,
    > = std::collections::HashMap::new();

    for group_path in &group_paths {
        let segs: Vec<&str> = group_path.split('/').filter(|s| !s.is_empty()).collect();
        let parent_path = if segs.len() > 1 {
            Some(segs[..segs.len() - 1].join("/"))
        } else {
            None
        };
        let parent_segments = parent_path
            .as_deref()
            .and_then(|p| exported_group_segments.get(p))
            .cloned()
            .unwrap_or_default();
        let parent_key = parent_segments.join("/").to_lowercase();
        let used_dirs = used_dir_names_by_parent.entry(parent_key).or_default();
        let leaf = segs.last().copied().unwrap_or(group_path.as_str());
        let base_name = sanitize_note_export_file_name_part(Some(leaf), "folder");
        let mut candidate = base_name.clone();
        let mut suffix = 2usize;
        while used_dirs.contains(&candidate.to_lowercase()) {
            candidate = format!("{base_name}-{suffix}");
            suffix += 1;
        }
        used_dirs.insert(candidate.to_lowercase());
        let mut next_segs = parent_segments;
        next_segs.push(candidate);
        exported_group_segments.insert(group_path.clone(), next_segs);
    }

    let entries: Vec<(&Note, Vec<String>, String)> = notes_for_export
        .iter()
        .enumerate()
        .map(|(idx, note)| {
            let segs = note
                .group
                .as_deref()
                .map(clean_note_group_path)
                .and_then(|g| exported_group_segments.get(&g).cloned())
                .unwrap_or_default();
            let base =
                sanitize_note_export_file_name_part(Some(&note.title), &format!("note-{}", idx + 1));
            (note, segs, base)
        })
        .collect();

    let mut directory_names = std::collections::HashSet::new();
    for (_, segs, _) in &entries {
        for depth in 1..=segs.len() {
            directory_names.insert(segs[..depth].join("/").to_lowercase());
        }
    }

    let mut used_names = std::collections::HashSet::new();
    entries
        .into_iter()
        .map(|(note, mut segs, base_name)| {
            segs.push(base_name);
            let base_path = segs.join("/");
            let mut candidate = format!("{base_path}.md");
            let mut suffix = 2usize;
            while used_names.contains(&candidate.to_lowercase())
                || directory_names.contains(&candidate.to_lowercase())
            {
                candidate = format!("{base_path}-{suffix}.md");
                suffix += 1;
            }
            used_names.insert(candidate.to_lowercase());
            VaultNoteMarkdownExportFile {
                name: candidate,
                content: note.content.clone(),
            }
        })
        .collect()
}

pub fn derive_note_import_title(file_name: &str, content: &str) -> String {
    if let Some(heading) = netcatty_notes_core::extract_note_headings(content)
        .into_iter()
        .find(|heading| heading.level == 1)
    {
        return heading.text;
    }
    let lower = file_name.to_ascii_lowercase();
    let stripped = if lower.ends_with(".markdown") {
        &file_name[..file_name.len() - 9]
    } else if lower.ends_with(".txt") {
        &file_name[..file_name.len() - 4]
    } else if lower.ends_with(".md") {
        &file_name[..file_name.len() - 3]
    } else {
        file_name
    };
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        "Untitled note".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn build_vault_note_from_markdown_import(
    file_name: &str,
    content: &str,
    group: Option<&str>,
    order: i64,
    now_ms: TimestampMs,
) -> Note {
    sanitize_vault_note(
        Note {
            id: uuid::Uuid::new_v4().to_string(),
            title: derive_note_import_title(file_name, content),
            content: content.to_string(),
            group: group.filter(|s| !s.trim().is_empty()).map(ToOwned::to_owned),
            tags: None,
            linked_host_ids: None,
            created_at: now_ms,
            updated_at: now_ms,
            order: Some(order),
            is_pinned: None,
            extras: BTreeMap::new(),
        },
        now_ms,
    )
}

#[derive(Debug, Clone)]
pub struct MarkdownImportPayload {
    pub file_name: String,
    pub content: String,
    pub title: Option<String>,
}

/// Import markdown payloads with explicit title override and sequential `order`
/// (`domain/notes.ts:446-471`, `10a-134`).
pub fn import_markdown_payloads_to_vault_notes(
    payloads: &[MarkdownImportPayload],
    existing_notes: &[Note],
    target_group: Option<&str>,
    now_ms: TimestampMs,
) -> (Vec<Note>, usize) {
    let mut combined = existing_notes.to_vec();
    let mut order = next_note_order(&combined);
    for payload in payloads {
        let mut note = build_vault_note_from_markdown_import(
            &payload.file_name,
            &payload.content,
            target_group,
            order,
            now_ms,
        );
        if let Some(explicit) = payload
            .title
            .as_deref()
            .map(sanitize_note_title)
            .filter(|t| !t.is_empty())
        {
            note.title = explicit;
        }
        combined.push(note);
        order = order.saturating_add(vault_order::STEP);
    }
    (normalize_vault_notes(combined, now_ms), payloads.len())
}

pub fn is_supported_note_import_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".txt")
}

/// Filter `.md`/`.markdown`/`.txt` files, import them, and report `skipped_count`
/// (`domain/notes.ts:473-505`, `10a-134`).
pub fn import_markdown_files_to_vault_notes<F>(
    file_names: &[String],
    existing_notes: &[Note],
    target_group: Option<&str>,
    now_ms: TimestampMs,
    mut read_content: F,
) -> (Vec<Note>, usize, usize)
where
    F: FnMut(&str) -> Option<String>,
{
    let mut payloads = Vec::new();
    let mut skipped_count = 0usize;
    for file_name in file_names {
        if !is_supported_note_import_file(file_name) {
            skipped_count += 1;
            continue;
        }
        if let Some(content) = read_content(file_name) {
            payloads.push(MarkdownImportPayload {
                file_name: file_name.clone(),
                content,
                title: None,
            });
        } else {
            skipped_count += 1;
        }
    }
    let (notes, imported_count) =
        import_markdown_payloads_to_vault_notes(&payloads, existing_notes, target_group, now_ms);
    (notes, imported_count, skipped_count)
}

/// 3-way reconcile `{ base, ours, theirs }` notes without timestamp-based winner selection;
/// conflicting concurrent edits retain both by creating an exportable `"<title> (conflict copy)"`
/// note with a new UUID and next sequential order (`domain/vaultNotesReconciliation.ts:9-39`,
/// `10a-361`, `10a-362`).
pub fn rebase_pending_vault_notes(
    base: &[Note],
    ours: &[Note],
    theirs: &[Note],
    now_ms: TimestampMs,
) -> Vec<Note> {
    let base_map: std::collections::HashMap<&str, &Note> =
        base.iter().map(|n| (n.id.as_str(), n)).collect();
    let ours_map: std::collections::HashMap<&str, &Note> =
        ours.iter().map(|n| (n.id.as_str(), n)).collect();
    let theirs_map: std::collections::HashMap<&str, &Note> =
        theirs.iter().map(|n| (n.id.as_str(), n)).collect();

    let mut ordered_ids: Vec<&str> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for id in ours
        .iter()
        .map(|n| n.id.as_str())
        .chain(theirs.iter().map(|n| n.id.as_str()))
    {
        if seen_ids.insert(id) {
            ordered_ids.push(id);
        }
    }

    let mut all_for_order = ours.to_vec();
    all_for_order.extend(theirs.iter().cloned());
    let mut copy_order = next_note_order(&all_for_order);

    let mut notes = Vec::new();
    let mut copies = Vec::new();

    for id in ordered_ids {
        let ancestor = base_map.get(id).copied();
        let local = ours_map.get(id).copied();
        let remote = theirs_map.get(id).copied();
        if local == ancestor {
            if let Some(r) = remote {
                notes.push(r.clone());
            }
        } else if remote == ancestor || local == remote {
            if let Some(l) = local {
                notes.push(l.clone());
            }
        } else {
            if let Some(l) = local {
                notes.push(l.clone());
            }
            if let Some(r) = remote {
                if local.is_none() {
                    notes.push(r.clone());
                } else {
                    let mut conflict = r.clone();
                    conflict.id = uuid::Uuid::new_v4().to_string();
                    conflict.title = format!("{} (conflict copy)", r.title);
                    conflict.order = Some(copy_order);
                    copy_order = copy_order.saturating_add(1);
                    copies.push(conflict);
                }
            }
        }
    }
    notes.extend(copies);
    normalize_vault_notes(notes, now_ms)
}

#[cfg(test)]
#[path = "vault_tests.rs"]
mod vault_notes_tests;
