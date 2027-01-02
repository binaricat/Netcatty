//! Device-local model cache for the native client.
use super::Scope;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};

pub(super) const CACHE: &str = "native-agent-models-v1.json";
pub(super) const TTL: u64 = 12 * 60 * 60 * 1000;
pub(super) const RETRY: u64 = 15 * 60 * 1000;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    pub fetched_at: u64,
    pub models: Vec<String>,
}

impl Entry {
    pub(super) fn fresh(&self, now: u64) -> bool {
        now.checked_sub(self.fetched_at).is_some_and(|age| age < TTL)
    }
}

pub(super) fn valid(rows: &[String]) -> bool {
    !rows.is_empty()
        && rows.len() <= 800
        && rows.iter().all(|id| {
            // Claude Code advertises long-context aliases such as sonnet[1m].
            let base = id.strip_suffix("[1m]").unwrap_or(id);
            !base.is_empty()
                && id.len() <= 256
                && !base.starts_with('-')
                && base.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c))
        })
}

fn read<T: serde::de::DeserializeOwned>(file: &Path) -> Option<T> {
    let file = std::fs::File::open(file).ok()?;
    if !file.metadata().ok()?.is_file() { return None; }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_BYTES as usize { return None; }
    serde_json::from_slice(&bytes).ok()
}

type Entries = BTreeMap<String, Entry>;

pub(super) fn load(file: &Path, key: &str) -> Option<Entry> {
    read::<Entries>(file)?.remove(key).filter(|entry| valid(&entry.models))
}

pub(super) fn save(file: &Path, key: &str, entry: &Entry) -> Option<()> {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if !valid(&entry.models) { return None; }
    let _lock = WRITE.lock().ok()?;
    let mut rows: Entries = if file.try_exists().ok()? { read(file)? } else { Entries::new() };
    rows.insert(key.to_owned(), entry.clone());
    while rows.len() > 32 {
        let first = rows.iter().min_by_key(|(_, v)| v.fetched_at)?.0.clone();
        rows.remove(&first);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(file.parent()?).ok()?;
    let bytes = serde_json::to_vec(&rows).ok()?;
    if bytes.len() > MAX_BYTES as usize { return None; }
    std::io::Write::write_all(&mut tmp, &bytes).ok()?;
    tmp.as_file().sync_all().ok()?;
    tmp.persist(file).ok()?;
    Some(())
}

const ENV_KEYS: &[&str] = &[
    "HOME", "USERPROFILE", "XDG_CONFIG_HOME", "CODEX_HOME", "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENCODE_BIN", "OPENCODE_CONFIG", "OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG_CONTENT",
    "MIMOCODE_HOME", "MIMOCODE_BIN", "MIMOCODE_BIN_PATH", "MIMOCODE_CONFIG", "MIMOCODE_CONFIG_DIR",
    "MIMOCODE_MIMO_ONLY", "XDG_DATA_HOME", "XDG_CACHE_HOME", "CLAUDE_CODE_EXECUTABLE",
    "CODEBUDDY_CODE_PATH", "CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN", "CODEBUDDY_INTERNET_ENVIRONMENT",
    "XAI_API_KEY", "GROK_CONFIG_DIR", "COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN",
    "GH_CONFIG_DIR", "CURSOR_API_KEY", "OPENAI_API_KEY", "OPENAI_BASE_URL", "OPENAI_ORG_ID", "XAI_BASE_URL",
];

impl Scope {
    pub(super) fn key(&self) -> String {
        let mut digest = Sha256::new();
        for value in [&self.agent, &self.backend, &self.command, &self.runtime, &self.version] {
            digest.update(value.as_bytes());
            digest.update([0]);
        }
        digest.update([u8::from(self.cursor_cli)]);
        if let Some(revision) = self.revision {
            digest.update(revision.as_bytes());
        }
        for name in ENV_KEYS {
            digest.update([0]);
            digest.update(name.as_bytes());
            digest.update(b"=");
            digest.update(std::env::var(name).unwrap_or_default().as_bytes());
        }
        format!("{:x}", digest.finalize())
    }
}
