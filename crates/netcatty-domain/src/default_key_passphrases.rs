//! Encrypted default SSH key passphrases (`application/defaultKeyPassphrases.ts`).
//!
//! The map itself is stored by the secret store. This module only owns path
//! identity: Windows paths compare case-insensitively, and `~` aliases share
//! one saved passphrase with the home-directory form.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

pub const SECRET_SLOT: &str = "ssh:default-key-passphrases";
pub(crate) const ELECTRON_STORAGE_KEY: &str = "netcatty_default_key_passphrases_v1";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultKeyPassphraseFile {
    #[serde(default)]
    pub entries: BTreeMap<String, String>,
}

pub fn path_key(path: &str) -> String {
    let path = path.trim();
    if is_windows_path(path) {
        path.replace('\\', "/").to_lowercase()
    } else {
        path.to_owned()
    }
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
        || path.starts_with(r"\\")
        || path.starts_with("//")
}

/// Paths that must resolve to the same saved passphrase.
pub fn alias_paths(path: &str, home: Option<&str>) -> Vec<String> {
    let path = path.trim();
    let mut aliases = Vec::new();
    let mut push = |value: String| {
        if !value.is_empty() && !aliases.iter().any(|existing: &String| existing == &value) {
            aliases.push(value);
        }
    };
    push(path.to_owned());
    let normalized = if is_windows_path(path) {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    push(normalized.clone());
    let Some(home) = home.map(str::trim).filter(|home| !home.is_empty()) else {
        return aliases;
    };
    let normalized_home = home.replace('\\', "/").trim_end_matches('/').to_owned();
    let comparable_home = path_key(&normalized_home);
    let comparable_key = path_key(&normalized);
    let prefix = format!("{comparable_home}/");
    if let Some(suffix) = comparable_key.strip_prefix(&prefix) {
        push(format!("~/{suffix}"));
    } else if let Some(suffix) = normalized.strip_prefix("~/") {
        push(format!("{normalized_home}/{suffix}"));
        let native_home = home.trim_end_matches(['\\', '/']);
        let separator = if home.contains('\\') { "\\" } else { "/" };
        push(format!(
            "{native_home}{separator}{}",
            suffix.replace('/', separator)
        ));
    }
    aliases
}

impl DefaultKeyPassphraseFile {
    pub fn save(&mut self, path: &str, passphrase: &str, home: Option<&str>) {
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        let alias_keys: HashSet<_> = alias_paths(path, home).iter().map(|p| path_key(p)).collect();
        self.entries
            .retain(|stored, _| stored == path || !alias_keys.contains(&path_key(stored)));
        self.entries.insert(path.to_owned(), passphrase.to_owned());
    }

    pub fn load<'a>(&'a self, path: &str, home: Option<&str>) -> Option<&'a str> {
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        if let Some(value) = self.entries.get(path) {
            return Some(value.as_str());
        }
        let alias_keys: HashSet<_> = alias_paths(path, home).iter().map(|p| path_key(p)).collect();
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .filter(|(stored, _)| alias_keys.contains(&path_key(stored)))
            .collect();
        matches.sort_by_key(|(stored, _)| *stored != path);
        matches.first().map(|(_, value)| value.as_str())
    }

    pub fn remove(&mut self, paths: &[String], home: Option<&str>) {
        let mut keys = HashSet::new();
        for path in paths {
            for alias in alias_paths(path, home) {
                keys.insert(path_key(&alias));
            }
        }
        self.entries.retain(|stored, _| !keys.contains(&path_key(stored)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_and_absolute_paths_share_one_passphrase_and_windows_case_folds() {
        let home = "/home/alice";
        let mut store = DefaultKeyPassphraseFile::default();
        store.save("~/.ssh/id_ed25519", "correct horse", Some(home));
        assert_eq!(
            store.load("/home/alice/.ssh/id_ed25519", Some(home)),
            Some("correct horse")
        );
        store.save("/home/alice/.ssh/id_ed25519", "battery staple", Some(home));
        assert_eq!(store.entries.len(), 1);
        assert_eq!(
            store.load("~/.ssh/id_ed25519", Some(home)),
            Some("battery staple")
        );

        let mut windows = DefaultKeyPassphraseFile::default();
        windows.save(r"C:\Users\Alice\.ssh\id_rsa", "win-secret", Some(r"C:\Users\Alice"));
        assert_eq!(
            windows.load(r"c:/users/alice/.ssh/id_rsa", Some(r"C:\Users\Alice")),
            Some("win-secret")
        );
        windows.remove(&[r"C:\Users\Alice\.ssh\id_rsa".into()], Some(r"C:\Users\Alice"));
        assert!(windows.entries.is_empty());
    }

    #[test]
    fn blank_passphrase_is_stored_and_unrelated_paths_stay() {
        let mut store = DefaultKeyPassphraseFile::default();
        store.save("/keys/a", "one", None);
        store.save("/keys/b", "", None);
        assert_eq!(store.load("/keys/b", None), Some(""));
        assert_eq!(store.load("/keys/a", None), Some("one"));
    }
}
