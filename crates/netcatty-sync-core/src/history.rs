use netcatty_domain::models::{SyncHistoryAction, SyncedFile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const HISTORY_LIMIT: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryProvider {
    WebDav,
    S3,
    Github,
    GoogleDrive,
    OneDrive,
}

impl HistoryProvider {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "webdav" => Some(Self::WebDav),
            "s3" => Some(Self::S3),
            "github" => Some(Self::Github),
            // The saved profile uses short IDs while the transport uses
            // Electron's provider names.
            "googleDrive" | "google" => Some(Self::GoogleDrive),
            "oneDrive" | "onedrive" => Some(Self::OneDrive),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WebDav => "WebDAV",
            Self::S3 => "S3",
            Self::Github => "GitHub Gist",
            Self::GoogleDrive => "Google Drive",
            Self::OneDrive => "Microsoft OneDrive",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryFailure {
    Http(u16),
    Decrypt,
    Other,
}

impl HistoryFailure {
    pub fn transport(message: &str) -> Self {
        message
            .split_once("WebDAV ")
            .and_then(|(_, detail)| detail.split_once(" failed: HTTP "))
            .filter(|(operation, _)| matches!(*operation, "push" | "pull" | "MOVE" | "temp PUT"))
            .or_else(|| message.split_once("S3 PUT failed: HTTP "))
            .or_else(|| message.split_once("S3 GET failed: HTTP "))
            .or_else(|| message.split_once("GitHub Gist push failed: HTTP "))
            .or_else(|| message.split_once("GitHub Gist pull failed: HTTP "))
            .or_else(|| message.split_once("Drive push failed: HTTP "))
            .or_else(|| message.split_once("Drive pull failed: HTTP "))
            .and_then(|(_, status)| status.split_whitespace().next())
            .and_then(|code| code.parse::<u16>().ok())
            .filter(|code| (400..600).contains(code))
            .map(Self::Http)
            .unwrap_or(Self::Other)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub provider: HistoryProvider,
    pub timestamp: i64,
    pub action: SyncHistoryAction,
    pub version: u64,
    pub failure: Option<HistoryFailure>,
    source: Option<[u8; 32]>,
    #[serde(skip)]
    pub device_name: Option<String>,
}

fn device_label(name: &str) -> Option<String> {
    let name = name.trim();
    if name.split_whitespace().next().is_some_and(|word| {
        ["bearer", "basic", "authorization", "password", "token"]
            .iter()
            .any(|key| word.eq_ignore_ascii_case(key))
    }) {
        return None;
    }
    (!name.is_empty()
        && name.chars().count() <= 64
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._()-".contains(c)))
    .then(|| name.to_string())
}

fn source_id(file: &SyncedFile) -> [u8; 32] {
    Sha256::new()
        .chain_update(file.payload.as_bytes())
        .chain_update([0])
        .chain_update(file.meta.device_name.as_deref().unwrap_or_default())
        .finalize()
        .into()
}

pub fn visible(history: &[HistoryEvent], local: &str) -> Vec<HistoryEvent> {
    let mut rows = history.iter().take(10).cloned().collect::<Vec<_>>();
    for row in &mut rows {
        if row.action != SyncHistoryAction::Download {
            row.device_name = device_label(local);
        }
    }
    rows
}

pub fn restore_device(rows: &mut [HistoryEvent], provider: HistoryProvider, file: &SyncedFile) {
    if rows.iter().all(|row| row.source.is_none()) {
        return;
    }
    let source = source_id(file);
    for row in rows {
        if row.provider == provider && row.source == Some(source) && row.version == file.meta.version {
            row.device_name = file.meta.device_name.as_deref().and_then(device_label);
        }
    }
}

pub fn record(
    rows: &mut Vec<HistoryEvent>,
    previous: &[HistoryEvent],
    provider: HistoryProvider,
    timestamp: i64,
    action: SyncHistoryAction,
    version: u64,
    failure: Option<HistoryFailure>,
    download: Option<&SyncedFile>,
) {
    for row in rows.iter_mut() {
        if let Some(source) = row.source {
            row.device_name = previous
                .iter()
                .find(|old| old.provider == row.provider && old.version == row.version && old.source == Some(source))
                .and_then(|old| old.device_name.clone());
        }
    }
    rows.insert(
        0,
        HistoryEvent {
            provider,
            timestamp,
            action,
            version,
            failure,
            source: download.map(source_id),
            device_name: download
                .and_then(|file| file.meta.device_name.as_deref())
                .and_then(device_label),
        },
    );
    rows.truncate(HISTORY_LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_history_uses_known_provider_names_and_keeps_only_status_codes() {
        for (id, label, error) in [
            ("github", "GitHub Gist", "GitHub Gist push failed: HTTP 403"),
            ("googleDrive", "Google Drive", "Drive pull failed: HTTP 403"),
            ("oneDrive", "Microsoft OneDrive", "Drive push failed: HTTP 403"),
        ] {
            let provider = HistoryProvider::from_key(id).unwrap();
            assert_eq!(provider.label(), label);
            let failure = HistoryFailure::transport(&format!("{error} private-response"));
            assert_eq!(failure, HistoryFailure::Http(403));
        }
        assert_eq!(HistoryProvider::from_key("google"), Some(HistoryProvider::GoogleDrive));
        assert_eq!(HistoryProvider::from_key("onedrive"), Some(HistoryProvider::OneDrive));
        assert!(HistoryProvider::from_key("private-plugin-name").is_none());
        assert_eq!(HistoryFailure::transport("HTTP 412 private"), HistoryFailure::Other);
    }

    #[test]
    fn webdav_history_keeps_newest_fifty_and_shows_ten() {
        let mut rows = Vec::new();
        for version in 0..52 {
            record(
                &mut rows,
                &[],
                if version % 2 == 0 { HistoryProvider::WebDav } else { HistoryProvider::S3 },
                0,
                SyncHistoryAction::Upload,
                version,
                None,
                None,
            );
        }
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[49].version, 2);
        let shown = visible(&rows, "Local");
        assert_eq!(shown.len(), 10);
        assert_eq!(shown[0].provider, HistoryProvider::S3);
        assert_eq!(shown[9].provider, HistoryProvider::WebDav);
        assert_eq!((shown[0].version, shown[9].version), (51, 42));
        assert_eq!(shown[0].device_name.as_deref(), Some("Local"));
        assert!(rows[0].device_name.is_none());
    }

    #[test]
    fn webdav_history_filters_device_labels() {
        assert_eq!(
            device_label(&"\u{e9}".repeat(64)),
            Some("\u{e9}".repeat(64))
        );
        assert!(device_label(&"x".repeat(65)).is_none());
        assert!(device_label("guest:private@invalid").is_none());
        assert!(device_label("Bearer placeholder").is_none());
    }
}
