//! Per-picker local preferences shared by browser and sidebar downloads.
use crate::runtime::settings_runtime::{SettingsRuntime, SETTINGS_FILE_NAME};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    last_download_dir: Option<String>,
    sftp_extras: Option<Configured>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Configured {
    download_dir: Option<String>,
}

#[derive(Deserialize)]
struct Disk {
    settings: Options,
}

pub(crate) struct DownloadLocation {
    path: Option<PathBuf>,
    fallback: Options,
}

impl DownloadLocation {
    pub(crate) fn capture(settings: Option<&SettingsRuntime>, recent: Option<&Path>) -> Self {
        let extras = settings.map(|s| &s.settings().extras);
        Self {
            path: settings.map(|s| s.root_dir().join(SETTINGS_FILE_NAME)),
            fallback: Options {
                last_download_dir: recent
                    .and_then(Path::to_str)
                    .or_else(|| extras?.get("lastDownloadDir")?.as_str())
                    .map(str::to_owned),
                sftp_extras: extras
                    .and_then(|e| e.get("sftpExtras"))
                    .map(|se| Configured {
                        download_dir: se
                            .get("downloadDir")
                            .and_then(|v| v.as_str())
                            .map(str::to_owned),
                    }),
            },
        }
    }

    /// Run off the UI thread. Only project the two local path fields, without
    /// opening another settings runtime or triggering vault reconciliation.
    pub(crate) fn resolve(self) -> PathBuf {
        let disk = self
            .path
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice::<Disk>(&bytes).ok());
        let opts = disk.map(|d| d.settings).unwrap_or(self.fallback);
        initial_directory(
            opts.last_download_dir.as_deref(),
            opts.sftp_extras
                .as_ref()
                .and_then(|s| s.download_dir.as_deref()),
        )
    }
}

pub(crate) fn initial_directory(last: Option<&str>, configured: Option<&str>) -> PathBuf {
    [last, configured]
        .into_iter()
        .flatten()
        .map(str::trim)
        .map(PathBuf::from)
        .find(|path| path.is_absolute() && path.is_dir())
        .or_else(|| dirs::download_dir().filter(|path| path.is_absolute() && path.is_dir()))
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}
