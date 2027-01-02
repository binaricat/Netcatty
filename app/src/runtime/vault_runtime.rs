//! Live Vault persistence, secret store, lossless UI<->Domain mapping,
//! 7-format import/export, real SSH keygen/import, and `~/.ssh/known_hosts` import.

mod browser_bookmarks;
mod proxy_profiles;
mod cloud_provider_preferences;
mod identity_credentials;
pub(crate) const KEYCHAIN_EDIT_CONFLICT: &str =
    "This item changed in another window or during sync. Reopen it before saving.";
mod group_credentials;
mod group_settings;
mod agent_groups;
mod agent_hosts;
pub(crate) mod desktop_logs;
mod window_saves;
mod reset;
pub(crate) mod chat_sessions;
pub(crate) mod chat_backup;
pub(crate) mod chat_mirror;
mod chat_manage;
mod chat_proof;
mod chat_title_requests;
pub(crate) mod secret_seal;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
#[cfg(test)]
use netcatty_domain::importers::CsvImporter;
use netcatty_domain::importers::{
    parse_openssh_known_hosts, FinalShellImporter, ImportFormat, MobaXtermImporter,
    NetcattyJsonImporter, OpenSshConfigImporter, PuttyRegImporter, RdpFileImporter,
    SecureCrtImporter, VaultImportResult, VaultImporter,
};
use netcatty_domain::models::{
    sanitize_host, BuiltInHostProtocol, ConnectionLog, GroupConfig, Host,
    HostProtocol as DomainProto, IdentityAuthMethod, KeyCategory, KeySource, KeyType, Note,
    PortForwardRule, PortForwardStatus, PortForwardType, ProxyConfig, ProxyProfile, ProxyType,
    RemoteDesktopCert, ScriptLanguage, ScriptTrigger as DomainTrigger, Snippet,
    SnippetKind as DomainSnippetKind, SshKey, SyncPayload, VaultBackupInfo, VaultSnapshot,
};
use netcatty_domain::snippet_parameters::Template;
use netcatty_domain::{
    import_official_netcatty_backup, DomainError, FileVaultStore, KeyringSecretStore,
    MemorySecretStore, SecretStore, VaultStore, WebCryptoCompatibleCrypto,
};
use uuid::Uuid;

use crate::chrome::vault::keychain::{
    IdentityEntry, KeychainState, SshKeyEntry,
};
use crate::chrome::vault::known_hosts::{KnownHostItem, KnownHostsState, RdCertItem};
use crate::chrome::vault::logs::{ConnectionLogItem, ConnectionLogsState};
use crate::chrome::vault::notes::{NotesState, VaultNoteItem};
use crate::chrome::vault::port_forwarding::{
    ForwardRuleType, PortForwardRuleItem, PortForwardingState,
};
use crate::chrome::vault::proxies::{ProxiesState, ProxyKind, ProxyProfileItem};
use crate::chrome::vault::snippets::{
    ScriptTrigger as UiTrigger, SnippetItem, SnippetKind as UiSnippetKind, SnippetsState,
};
use crate::chrome::vault::subpages::VaultSubpagesState;
use crate::model::{HostEntry, HostGroup, HostProtocol};


mod csv_credentials;
mod managed_ssh;
pub use managed_ssh::ManagedSshSource;
pub(crate) use managed_ssh::ManagedSelection;


mod types;
mod persistence;
mod host_ops;
mod subpages_and_logs;
mod import_export;
mod plugin_import;
mod plugin_snippets;
mod plugin_credentials;
pub(crate) use netcatty_domain::importers::plugin::{PluginImportCounts, PluginImportPreview};
mod key_ops;
mod helpers;

pub use types::*;
pub use helpers::*;
#[allow(unused_imports)]
use self::{helpers::*, types::*};

/// The last successful save and the visible window normally have the same
/// contents. Keep one copy until a write needs an independent rollback point.
#[derive(Debug, Clone, PartialEq)]
struct SharedSnapshot(Arc<VaultSnapshot>);

impl From<VaultSnapshot> for SharedSnapshot {
    fn from(snapshot: VaultSnapshot) -> Self {
        Self(Arc::new(snapshot))
    }
}

impl std::ops::Deref for SharedSnapshot {
    type Target = VaultSnapshot;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for SharedSnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

/// Local vault with OS credential storage, or an explicitly supplied isolated test store.
pub struct VaultRuntime {
    store: FileVaultStore,
    secrets: Arc<dyn SecretStore>,
    provider_keys: Arc<dyn SecretStore>,
    snapshot: SharedSnapshot,
    last_saved: parking_lot::Mutex<SharedSnapshot>,
}


impl VaultRuntime {
    /// Incremental log and host updates can modify both copies independently.
    /// Only coalesce identical states. Never discard an unsaved edit or change
    /// the base used for inter-window conflict detection.
    pub(crate) fn share_saved_snapshot(&mut self) {
        let saved = self.last_saved.get_mut();
        if !Arc::ptr_eq(&self.snapshot.0, &saved.0) && self.snapshot == *saved {
            saved.clone_from(&self.snapshot);
        }
    }
}

#[cfg(test)]
#[path = "vault_runtime/vault_runtime_tests.rs"]
mod vault_runtime_tests;

#[cfg(all(test, target_os = "linux"))]
mod host_identity_tests;

#[cfg(test)]
#[path = "vault_runtime/csv_rollback_tests.rs"]
mod csv_rollback_tests;

#[cfg(all(test, windows))]
mod windows_backup_lab;

#[cfg(test)]
mod transcript_tests;

#[cfg(all(test,target_os="macos"))]
pub(crate) mod desktop_tests;

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
pub(crate) fn desktop_session_fixture(profile: &Path, local: &Path) -> VaultRuntime {
    fs::write(profile.join("fixture-only"), "Netcatty").unwrap();
    desktop_tests::run(profile, "seed-session-local", 0);
    desktop_tests::open(profile, local)
}

#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
pub(crate) fn desktop_preferences_fixture(profile: &Path, local: &Path) -> VaultRuntime {
    fs::write(profile.join("fixture-only"), "Netcatty").unwrap();
    desktop_tests::run(profile, "seed-system", 0);
    desktop_tests::open(profile, local)
}
