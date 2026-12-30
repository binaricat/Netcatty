//! This namespace belongs to the local profile. Neither imported agent rows
//! nor sync payloads are sources for the values delivered to the child.
use netcatty_domain::storage::SecretStore;
use netcatty_transport::external_agent::ClaudeOptions;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const ACCOUNT: &str = "claude-card-v1";
pub(super) const ERROR: &str = "ai.claude.invalid";
const STORAGE: &str = "ai.providers.headers.saveError";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default, Serialize, Deserialize, Clone)]
pub(super) struct Saved {
    pub(super) config: String,
    pub(super) settings: String,
    pub(super) env: String,
    pub(super) executable: String,
    pub(super) revision: uuid::Uuid,
}

fn resolve(value: &str, home: Option<&Path>) -> Result<PathBuf> {
    let path = Path::new(value);
    let path = if let Ok(tail) = path.strip_prefix("~") {
        home.ok_or(ERROR)?.join(tail)
    } else {
        path.to_owned()
    };
    if !path.is_absolute() || value.chars().any(char::is_control) {
        return Err(ERROR);
    }
    Ok(path)
}

pub(super) fn canonical(command: &str) -> Option<String> {
    if !Path::new(command).is_absolute() {
        return None;
    }
    let path = std::fs::canonicalize(command).ok()?;
    path.is_file()
        .then(|| path.to_str().map(str::to_owned))
        .flatten()
}

impl Saved {
    pub(super) fn active(&self) -> bool {
        !self.config.is_empty() || !self.settings.is_empty() || !self.env.is_empty()
    }
    pub(super) fn read(store: &dyn SecretStore) -> Result<Self> {
        store
            .get_secret(ACCOUNT)
            .map_err(|_| STORAGE)?
            .map(|data| serde_json::from_str(&data).map_err(|_| STORAGE))
            .transpose()
            .map(Option::unwrap_or_default)
    }
    pub(super) fn write(&self, store: &dyn SecretStore) -> Result<()> {
        if !self.active() {
            return store.delete_secret(ACCOUNT).map_err(|_| STORAGE);
        }
        // Store the draft securely even if incomplete. A pending unsafe edit
        // must not silently launch with an earlier credential or endpoint.
        store
            .set_secret(ACCOUNT, &serde_json::to_string(self).map_err(|_| STORAGE)?)
            .map_err(|_| STORAGE)?;
        self.validate()
    }
    pub(super) fn validate(&self) -> Result<()> {
        if self.active() && self.executable.is_empty() {
            return Err(ERROR);
        }
        ClaudeOptions::local(
            None,
            self.settings
                .starts_with('{')
                .then_some(self.settings.as_str()),
            &self.env,
        )
        .map(|_| ())
    }
    fn options(&self, command: &str, home: Option<&Path>) -> Result<ClaudeOptions> {
        if canonical(command).as_ref() != Some(&self.executable) {
            return Err(ERROR);
        }
        let config = (!self.config.is_empty())
            .then(|| resolve(&self.config, home))
            .transpose()?;
        if config.as_ref().is_some_and(|dir| !dir.is_dir()) {
            return Err(ERROR);
        }
        let mut raw = String::new();
        let settings = if self.settings.is_empty() {
            None
        } else if self.settings.starts_with('{') {
            Some(self.settings.as_str())
        } else {
            use std::io::Read;
            let path = resolve(&self.settings, home)?;
            if !path.is_file() {
                return Err(ERROR);
            }
            let file = std::fs::File::open(path).map_err(|_| ERROR)?;
            file.take(65537)
                .read_to_string(&mut raw)
                .map_err(|_| ERROR)?;
            if raw.len() > 65536 {
                return Err(ERROR);
            }
            Some(raw.as_str())
        };
        ClaudeOptions::local(config.as_deref(), settings, &self.env)
    }
}

pub(super) fn store(root: &Path) -> Arc<dyn SecretStore> {
    super::super::managed_store::open(root, "managed-claude")
}

pub(crate) fn for_launch(
    root: Option<&Path>,
    agent: &str,
    command: &str,
) -> Result<(ClaudeOptions, Option<uuid::Uuid>)> {
    let Some(root) = root.filter(|_| matches!(agent, "claude" | "discovered_claude")) else {
        return Ok(Default::default());
    };
    let saved = Saved::read(store(root).as_ref())?;
    if !saved.active() {
        return Ok(Default::default());
    }
    #[cfg(any(test, feature = "ui-tests"))]
    let home = Some(root.to_owned());
    #[cfg(not(any(test, feature = "ui-tests")))]
    let home = dirs::home_dir();
    Ok((
        saved.options(command, home.as_deref())?,
        Some(saved.revision),
    ))
}
