use super::{mutate_session_ui, App, RemoteDesktopSharedFolder};
use netcatty_domain::{
    models::{Host, Identity},
    remote_desktop::{resolve_remote_desktop_connection_spec, RemoteDesktopProtocol},
    FileVaultStore,
};
use netcatty_transport::{remote_desktop::rdpdr_jail::session::DriveProfile, types::RdpConfig};
use sha2::{Digest, Sha256};
use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(super) struct History {
    id: String,
    group: Option<String>,
    source: Option<String>,
    profile: DriveProfile,
    rows: OnceCell<Vec<RemoteDesktopSharedFolder>>,
}

pub(crate) fn bind(
    session: &str,
    host: Option<&Host>,
    profile: Option<&DriveProfile>,
    cx: &mut App,
) {
    mutate_session_ui(session, cx, |ui| {
        ui.folder_history = host.zip(profile).map(|(host, profile)| {
            Rc::new(History {
                id: host.id.clone(),
                group: host.group.clone(),
                source: host.managed_source_id.clone(),
                profile: profile.clone(),
                rows: OnceCell::new(),
            })
        });
    });
}

impl History {
    // Resolve the old endpoint independently. A matching ID alone is not a match.
    fn matches(&self, root: &Path, host: &Host, identities: &[Identity]) -> bool {
        if host.group != self.group || host.managed_source_id != self.source {
            return false;
        }
        let spec =
            resolve_remote_desktop_connection_spec(host, RemoteDesktopProtocol::Rdp, identities);
        let cfg = RdpConfig {
            hostname: spec.hostname,
            port: spec.port,
            username: spec.username,
            domain: (!spec.domain.is_empty()).then_some(spec.domain),
            ..Default::default()
        };
        DriveProfile::for_host(root, &host.id, &host.hostname, &cfg).as_ref() == Some(&self.profile)
    }

    // Keep only a local dismissal hash. Never stat a path supplied by Electron.
    fn marker(&self, root: &Path, path: &Path) -> PathBuf {
        let mut digest = Sha256::new();
        digest.update(self.id.as_bytes());
        digest.update([0]);
        digest.update(path.as_os_str().as_encoded_bytes());
        root.join("rdp-history-dismissed")
            .join(format!("{:x}", digest.finalize()))
    }

    pub(super) fn dismiss(&self, path: &Path) {
        if !self
            .rows
            .get()
            .is_some_and(|rows| rows.iter().any(|row| Path::new(&row.path) == path))
        {
            return;
        }
        if let Some(root) = netcatty_domain::profile_directory::profile_directory() {
            let marker = self.marker(&root, path);
            if std::fs::create_dir_all(root.join("rdp-history-dismissed")).is_ok() {
                let _ = std::fs::File::create_new(marker);
            }
        }
    }

    pub(super) fn pending(&self) -> Vec<&RemoteDesktopSharedFolder> {
        let Some(root) = netcatty_domain::profile_directory::profile_directory() else {
            return vec![];
        };
        self.rows
            .get_or_init(|| {
                let Some((host, identities, rows)) =
                    FileVaultStore::desktop_folder_history(&root, &self.id)
                else {
                    return vec![];
                };
                if !self.matches(&root, &host, &identities) {
                    return vec![];
                }
                let mut devices = std::collections::HashSet::new();
                let mut paths = std::collections::HashSet::new();
                rows.into_iter()
                    .filter_map(|value| {
                        let row: RemoteDesktopSharedFolder = serde_json::from_value(value).ok()?;
                        (row.device_id >= 10
                            && !row.name.trim().is_empty()
                            && !row.id.trim().is_empty()
                            && Path::new(&row.path).is_absolute()
                            && devices.insert(row.device_id)
                            && paths.insert(row.path.clone()))
                        .then_some(row)
                    })
                    .collect()
            })
            .iter()
            .filter(|row| {
                !self
                    .marker(&root, Path::new(&row.path))
                    .try_exists()
                    .unwrap_or(true)
            })
            .collect()
    }
}

#[test]
fn history_requires_the_same_saved_target_and_login() {
    let root = tempfile::tempdir().unwrap();
    let mut host: Host = serde_json::from_value(serde_json::json!({
        "id":"saved", "label":"lab", "hostname":"lab.invalid", "protocol":"rdp",
        "username":"tester", "port":3395
    }))
    .unwrap();
    let cfg = RdpConfig {
        hostname: host.hostname.clone(),
        port: 3395,
        username: host.username.clone(),
        ..Default::default()
    };
    let profile = DriveProfile::for_host(root.path(), &host.id, &host.hostname, &cfg).unwrap();
    let history = History {
        id: host.id.clone(),
        group: None,
        source: None,
        profile,
        rows: OnceCell::new(),
    };
    assert!(history.matches(root.path(), &host, &[]));
    assert!(!history.profile.has_saved());
    host.port = Some(3396);
    assert!(!history.matches(root.path(), &host, &[]));
    host.port = Some(3395);
    host.username = "other".into();
    assert!(!history.matches(root.path(), &host, &[]));
    host.identity_id = Some("login".into());
    let identities = [serde_json::from_value(serde_json::json!({
        "id":"login", "label":"test", "username":"tester", "authMethod":"password", "created":1
    }))
    .unwrap()];
    assert!(history.matches(root.path(), &host, &identities));
    host.id = "other".into();
    assert!(!history.matches(root.path(), &host, &identities));
}
