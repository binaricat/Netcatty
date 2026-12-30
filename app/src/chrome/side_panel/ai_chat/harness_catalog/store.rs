//! Device-local cache, separate from the Electron file. Treat the latter as
//! read-only and never hydrate by backend alone.
use super::Scope;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};

pub(super) const CACHE: &str = "native-agent-models-v1.json";
pub(super) const LEGACY: &str = "model-catalog-last-known.json";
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
    !rows.is_empty() && rows.len() <= 800 && rows.iter().all(|id|
        !id.is_empty() && id.len() <= 256 && !id.starts_with('-')
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-/:".contains(&c)))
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

pub(super) fn legacy(file: &Path, backend: &str, key: &str) -> Option<Entry> {
    let raw: serde_json::Value = read(file)?;
    if raw["version"] != 1 { return None; }
    let row = raw["entries"].get(key)?;
    if row["backend"] != backend { return None; }
    let models: Vec<_> = row["models"].as_array()?.iter()
        .map(|m| m["id"].as_str().map(str::to_owned)).collect::<Option<_>>()?;
    let fetched_at = chrono::DateTime::parse_from_rfc3339(row["fetchedAt"].as_str()?)
        .ok()?.timestamp_millis().try_into().ok()?;
    valid(&models).then_some(Entry { models, fetched_at })
}

// Preserve the exact Electron sdkStreamHandlers ordering, including empty slots.
const ENV_KEYS: &[&str] = &[
    "HOME", "USERPROFILE", "XDG_CONFIG_HOME", "CODEX_HOME", "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENCODE_BIN", "OPENCODE_CONFIG", "OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG_CONTENT",
    "MIMOCODE_HOME", "MIMOCODE_BIN", "MIMOCODE_BIN_PATH", "MIMOCODE_CONFIG", "MIMOCODE_CONFIG_DIR",
    "MIMOCODE_MIMO_ONLY", "XDG_DATA_HOME", "XDG_CACHE_HOME", "CLAUDE_CODE_EXECUTABLE",
    "CODEBUDDY_CODE_PATH", "CODEBUDDY_API_KEY", "CODEBUDDY_AUTH_TOKEN", "CODEBUDDY_INTERNET_ENVIRONMENT",
    "XAI_API_KEY", "GROK_CONFIG_DIR", "COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN",
    "GH_CONFIG_DIR", "CURSOR_API_KEY",
];

impl Scope {
    pub(super) fn keys(&self) -> (String, String) {
        let mut env = Sha256::new();
        for (i, name) in ENV_KEYS.iter().enumerate() {
            if i > 0 { env.update([0]); }
            env.update(name.as_bytes());
            env.update(b"=");
            env.update(std::env::var(name).unwrap_or_default().as_bytes());
        }
        let runtime = if self.runtime == "codex-app-server" { "app-server" } else { "sdk" };
        let auth = if self.cursor_cli { "cli-login" } else { "api-key" };
        let legacy = format!("{}\0{}\0{runtime}:{auth}\0{:x}", self.backend, self.command, env.finalize());
        let mut native = Sha256::new();
        native.update(legacy.as_bytes());
        for value in [&self.agent, &self.runtime, &self.version] {
            native.update([0]);
            native.update(value.as_bytes());
        }
        for name in ["OPENAI_API_KEY", "OPENAI_BASE_URL", "OPENAI_ORG_ID", "XAI_BASE_URL"] {
            native.update([0]);
            native.update(std::env::var(name).unwrap_or_default().as_bytes());
        }
        (format!("{:x}",native.finalize()), legacy)
    }
}
