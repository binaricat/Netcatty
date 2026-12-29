//! Live SFTP runtime controller bridging `crate::chrome::sftp::SftpWorkspaceState`
//! and `crate::chrome::editor::CodeEditorState` to real `netcatty_transport::sftp`
//! (`LocalFsSession`, `RusshSftpSession`, `TransferController`, `ExternalEditWatcher`).

pub(crate) const RECONNECT_ENDPOINTS: &str = "Reconnect the original transfer endpoints before resuming";
mod history;
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn import_transfer_history(root: &Path, raw: &str) -> Result<(), TransportError> {
    history::TransferHistory::new(root).import_snapshot(raw)
}
pub(crate) mod download_location;
mod folder;
pub use folder::PackedDownloadOutcome;
mod overwrite;
#[cfg(test)]
pub(crate) mod pause_tests;
mod retry;
use overwrite::Replacement;
use folder::transfer_direction;
use std::collections::HashMap;
#[cfg(test)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use bytes::Bytes;
use chrono::{DateTime, Local};
use netcatty_transport::sftp::{
    open_sftp_or_scp, transfer_file_with_progress, ActiveFileProtocol, ExternalEditWatcher,
    LocalFsSession, SftpOpenOptions, SftpTransferSessionLeaseStore, TransferController,
};
use netcatty_transport::sftp::transfer_paths::{
    check_entry_name, external_edit_file_name, file_name, is_descendant, join_transfer_entry,
    normalize_for_compare,
};
use netcatty_transport::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection};
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{
    SftpEntry as TransportSftpEntry, SftpEntryKind as TransportEntryKind, SftpFilenameEncoding,
    SshConnectConfig, TransferCheckpoint, TransferDirection, TransferProgress, TransferState,
    TransportError,
};
use parking_lot::RwLock;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::chrome::editor::CodeEditorState;
use crate::chrome::sftp::state::{
    compute_conflict_rename, format_byte_size, join_posix_path, absolute_sftp_path,
    parent_posix_path, SftpConflictItem, SftpConflictResolution, SftpEncoding, SftpEntryKind,
    SftpFileEntry, SftpPaneSide, SftpTransferDirection, SftpTransferItem, SftpTransferStatus,
    SftpWorkspaceState, TransferDetails, LOCAL_FS_KEY,
};
use crate::chrome::sftp::transfer_center::{
    assert_sftp_file_fits_builtin_editor, can_replace_sftp_conflict,
    deserialize_sftp_transfer_center, get_sftp_conflict_type_key, group_paths_by_parent, prune_sftp_transfer_history,
    serialize_sftp_transfer_center,
    PersistedSftpTransferCenter, PersistedTransferTask, SftpConflictExistingType,
    MAX_BUILTIN_SFTP_EDITOR_BYTES,
};


mod types;
mod scheduler;
use scheduler::{PendingTransferSlot, TransferConcurrencyGate, TransferSlotGuard};
mod session_lifecycle;
mod file_ops;
mod transfer_exec;
mod admission;
mod external_edit;
pub(crate) mod transfer_channel;
pub(crate) mod s2s_staging;
pub(crate) mod staged_resume;
pub(crate) mod background_events;

pub use types::*;
pub use external_edit::{convert_entry, map_ui_encoding};
#[allow(unused_imports)]
use self::types::*;

struct CachedListing {
    current: Weak<Vec<SftpFileEntry>>,
    // Remote batch cancellation needs file metadata even after navigation.
    // Keep only a small recent set, sharing the rows with the UI.
    recent: Option<Arc<Vec<SftpFileEntry>>>,
}

/// Runtime controller managing real local & remote SFTP sessions, live listings,
/// cross-pane streaming transfers, built-in code editor read/write, and external editor sync.
pub struct LiveSftpController {
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) before_test_folder_copy: RwLock<Option<std::sync::mpsc::Sender<(String, tokio::sync::oneshot::Sender<()>)>>>,
    sessions: RwLock<HashMap<String, Arc<dyn SftpSession>>>,
    session_protocols: RwLock<HashMap<String, ActiveFileProtocol>>,
    session_leases: Arc<SftpTransferSessionLeaseStore>,
    channel_pool: Arc<transfer_channel::TransferChannelPool>,
    idle_transports: Arc<transfer_channel::StandaloneIdleTransportRegistry>,
    background_ingestor: Arc<background_events::BackgroundTransferIngestor>,
    s2s_resumes: RwLock<HashMap<String, s2s_staging::S2sTransferResume>>,
    staged_transfers: RwLock<HashMap<String, String>>,
    fingerprints: RwLock<HashMap<String, String>>,
    cached_dirs: RwLock<indexmap::IndexMap<(String, String), CachedListing>>,
    active_transfers: RwLock<HashMap<String, ActiveTransferHandle>>,
    concurrency_gate: Arc<TransferConcurrencyGate>,
    window_closed: CancellationToken,
    pending_retries: RwLock<HashMap<String, retry::RetryAttempt>>,
    control_epochs: retry::TransferControlEpochRegistry,
    dedicated_opener: RwLock<Option<DedicatedResumeOpener>>,
    history: Option<history::TransferHistory>,
    settings_root: Option<PathBuf>,
    external_watchers: RwLock<HashMap<PathBuf, ExternalEditBinding>>,
    external_writes: parking_lot::Mutex<HashMap<String, Weak<Mutex<()>>>>,
    host_key_store: Arc<dyn HostKeyStore>,
    progress_tx: async_channel::Sender<LiveTransferUpdate>,
    progress_rx: async_channel::Receiver<LiveTransferUpdate>,
    event_tx: async_channel::Sender<SftpRuntimeEvent>,
    event_rx: async_channel::Receiver<SftpRuntimeEvent>,
}


#[cfg(test)]
#[path = "sftp_runtime/sftp_runtime_tests.rs"]
mod sftp_runtime_tests;

#[cfg(test)]
mod challenge_tests;

#[cfg(test)]
#[path = "sftp_runtime/transfer_channel_tests.rs"]
mod transfer_channel_tests;

#[cfg(test)]
#[path = "sftp_runtime/wave4b_tests.rs"]
mod wave4b_tests;

#[cfg(test)]
#[path = "sftp_runtime/auth_parity_tests.rs"]
mod auth_parity_tests;
