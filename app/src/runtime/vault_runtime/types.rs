use super::*;

/// Opt-in environment variable that seeds the 3 local Test Lab hosts
/// (`127.0.0.1:22222` SSH, `127.0.0.1:22223` Telnet, `127.0.0.1:15900` VNC)
/// on a brand-new empty vault. By default a fresh vault starts empty, matching
/// official Netcatty's first-run empty state.
pub const SEED_TEST_LAB_ENV: &str = "NETCATTY_GPUI_SEED_TEST_LAB";

pub(super) fn should_seed_test_lab() -> bool {
    std::env::var(SEED_TEST_LAB_ENV).ok().as_deref() == Some("1")
}

pub(crate) fn initial_snapshot() -> VaultSnapshot {
    if should_seed_test_lab() {
        return build_test_lab_snapshot();
    }
    let mut snapshot = VaultSnapshot::default();
    snapshot.payload.snippets = serde_json::from_str(include_str!("../../../assets/initial-snippets.json"))
        .expect("validated initial snippet catalog");
    snapshot
}

/// Export format supported by `VaultRuntime::export_hosts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    NetcattyJson,
    OpenSshConfig,
    Csv,
}

/// Generated OpenSSH keypair result returned by `VaultRuntime::generate_ssh_key`.
#[derive(Debug, Clone)]
pub struct GeneratedSshKey {
    pub key: SshKey,
    pub fingerprint: String,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SshKeyGenerationOptions {
    pub bits: Option<u32>,
    pub remember_passphrase: bool,
    pub resident: bool,
    pub verify_required: bool,
}

pub const DEFAULT_LOCAL_BACKUP_RETENTION: usize = 20;
pub const MIN_LOCAL_BACKUP_RETENTION: usize = 1;
pub const MAX_LOCAL_BACKUP_RETENTION: usize = 100;
pub(super) const LOCAL_BACKUP_RETENTION_FILE: &str = "local-vault-backup-max-count";
pub(super) const LOCAL_BACKUP_KEY_SECRET: &str = "local-vault-backup-key";


pub(crate) enum ImportCommitError {
    Failed(DomainError),
    RollbackFailed(DomainError),
}

impl From<DomainError> for ImportCommitError {
    fn from(error: DomainError) -> Self {
        Self::Failed(error)
    }
}

