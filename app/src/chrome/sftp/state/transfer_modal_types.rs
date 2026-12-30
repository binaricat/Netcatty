use super::*;

/// Transfer direction between panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpTransferDirection {
    Upload,
    Download,
    RemoteToRemote,
    LocalCopy,
}

impl SftpTransferDirection {
    pub const fn stored(self) -> &'static str {
        match self {
            Self::Upload => "upload",
            Self::Download => "download",
            Self::RemoteToRemote => "remote-to-remote",
            Self::LocalCopy => "local-copy",
        }
    }

    pub fn restored(direction: &str, source: &str, target: &str) -> Self {
        match direction {
            "remote-to-remote" => Self::RemoteToRemote,
            "local-copy" => Self::LocalCopy,
            // The early native preview recorded every local copy as an upload.
            _ if source == LOCAL_FS_KEY && target == LOCAL_FS_KEY => Self::LocalCopy,
            "download" => Self::Download,
            _ => Self::Upload,
        }
    }
}

impl From<netcatty_transport::TransferDirection> for SftpTransferDirection {
    fn from(direction: netcatty_transport::TransferDirection) -> Self {
        use netcatty_transport::TransferDirection as Wire;
        match direction {
            Wire::Upload => Self::Upload,
            Wire::Download => Self::Download,
            Wire::RemoteToRemote => Self::RemoteToRemote,
            Wire::LocalToLocal => Self::LocalCopy,
        }
    }
}

/// Lifecycle state of a single transfer queue task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpTransferStatus {
    Queued,
    Active,
    Pausing,
    Paused,
    Interrupted,
    Attention,
    Completed,
    Failed,
    Cancelled,
}

impl SftpTransferStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Active => "Transferring",
            Self::Pausing => "Pausing",
            Self::Paused => "Paused",
            Self::Interrupted => "Interrupted",
            Self::Attention => "Attention",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    pub const fn is_in_flight(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Active | Self::Pausing | Self::Paused | Self::Interrupted | Self::Attention
        )
    }

    pub const fn is_clearable(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }

    pub(in crate::chrome::sftp) const fn counts_as_active(self) -> bool {
        matches!(self, Self::Queued | Self::Active | Self::Pausing)
    }

    pub const fn to_task_status(self) -> TransferTaskStatus {
        match self {
            Self::Queued => TransferTaskStatus::Queued,
            Self::Active => TransferTaskStatus::Transferring,
            Self::Pausing => TransferTaskStatus::Pausing,
            Self::Paused => TransferTaskStatus::Paused,
            Self::Interrupted => TransferTaskStatus::Interrupted,
            Self::Attention => TransferTaskStatus::Attention,
            Self::Completed => TransferTaskStatus::Completed,
            Self::Failed => TransferTaskStatus::Failed,
            Self::Cancelled => TransferTaskStatus::Cancelled,
        }
    }
}

/// Filter tabs on the transfer queue header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpTransferFilter {
    All,
    Active,
    Completed,
    Failed,
}

impl SftpTransferFilter {
    pub const ALL: &[Self] = &[Self::All, Self::Active, Self::Completed, Self::Failed];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
        }
    }

    pub fn matches(self, status: SftpTransferStatus) -> bool {
        match self {
            Self::All => true,
            Self::Active => status.is_in_flight(),
            Self::Completed => status == SftpTransferStatus::Completed,
            Self::Failed => matches!(
                status,
                SftpTransferStatus::Failed | SftpTransferStatus::Cancelled
            ),
        }
    }
}

/// One transfer task shown in the bottom `SftpTransferQueue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpTransferItem {
    pub id: String,
    pub file_name: String,
    pub source_path: String,
    pub target_path: String,
    pub source_label: String,
    pub target_label: String,
    pub direction: SftpTransferDirection,
    pub status: SftpTransferStatus,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub details: TransferDetails,
    pub error: Option<String>,
}

/// Folder ownership and completed-transfer notices retained in the transfer center.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TransferDetails {
    pub known_empty: bool,
    pub confirm_pause: bool,
    /// Live-only checkpoint failure. A normal pause in flight has no error.
    pub pause_failure: Option<String>,
    pub unpublished:bool,
    pub control_kind: Option<super::super::transfer_center::TransferControlKind>,
    pub packed_target_paths: Option<Vec<String>>,
    pub dismiss_packed: bool,
    /// Hide only this settled attempt while a parent still needs its resume record.
    /// This is a presentation flag and is never written to transfer history.
    pub dismissed_child: bool,
    pub retryable: Option<bool>,
    pub checkpoint_bytes: Option<u64>,
    pub source_host_id: Option<String>,
    pub target_host_id: Option<String>,
    pub target_connection_id: Option<String>,
    pub target_connection_key: Option<String>,
    pub owner_id: Option<String>,
    /// Live GPUI shell owning this mirrored row. Never persisted.
    pub peer_window: Option<u64>,
    /// Identity of one live prompt, shared only by windows of this profile.
    pub prompt: Option<std::sync::Arc<SftpConflictItem>>,
    pub priority: u64,
    pub parent_id: Option<String>,
    pub is_directory: bool,
    pub background: bool,
    pub progress_mode: Option<String>,
    pub phase: Option<String>,
    pub start_time: u64,
    pub warning: Option<String>,
    /// Loaded from the journal without a live owner for the original stream.
    pub restored: bool,
    pub reconnect_required: bool,
}

impl TransferDetails {
    pub fn packed_download(&self) -> bool {
        self.control_kind == Some(super::super::transfer_center::TransferControlKind::PackedDownload)
    }

    pub fn persisted_resumable(&self) -> Option<bool> {
        (self.unpublished || self.packed_download()).then_some(false)
    }

    pub fn persisted_retryable(&self) -> Option<bool> {
        self.persisted_resumable().or(self.retryable)
    }
}

/// Completed children of a live directory are evidence needed to resume it.
pub fn removable_transfer_ids(items: &[SftpTransferItem], matches: impl Fn(&SftpTransferItem) -> bool) -> Vec<String> {
    let unfinished: std::collections::HashSet<_> = items.iter().filter(|item| !item.can_dismiss()).map(|item| item.id.as_str()).collect();
    let removing: std::collections::HashSet<_> = items.iter().filter(|item| item.can_dismiss() && matches(item)
        && !item.details.parent_id.as_deref().is_some_and(|id| unfinished.contains(id)))
        .map(|item| item.id.as_str()).collect();
    items.iter().filter(|item| removing.contains(item.id.as_str())
        || item.details.parent_id.as_deref().is_some_and(|id| removing.contains(id)))
        .map(|item| item.id.clone()).collect()
}

pub(crate) const IMPORTED_TRANSFER_PREFIX: &str = "electron-history:";

impl SftpTransferItem {
    pub(crate) fn pause_failed(&self) -> bool {
        self.status == SftpTransferStatus::Pausing && self.details.pause_failure.is_some()
    }

    pub(crate) fn reconnecting(&self) -> bool {
        self.details.reconnect_required && self.error.is_none()
            && matches!(self.status, SftpTransferStatus::Queued | SftpTransferStatus::Active)
    }

    pub(crate) fn is_imported_history(&self) -> bool {
        self.id.starts_with(IMPORTED_TRANSFER_PREFIX)
    }

    pub(crate) fn blocks_window_close(&self) -> bool {
        self.details.peer_window.is_none()
            && self.details.parent_id.is_none()
            && self.status.is_in_flight()
            && !self.is_imported_history()
    }

    pub(crate) fn can_dismiss(&self) -> bool {
        self.is_imported_history() || self.status.is_clearable()
    }

    /// The global center aggregates every owner. Only this view's tasks belong
    /// in its bottom queue, including legacy live rows identified by endpoint.
    pub(in crate::chrome::sftp) fn in_main_queue(&self) -> bool {
        if self.details.peer_window.is_some() { return false; }
        if let Some(owner) = self.details.owner_id.as_deref().filter(|id| !id.is_empty()) {
            return owner == "main-sftp-view";
        }
        let sidebar = |key: &str| key.starts_with("host:") && key.contains("#sidebar=");
        !sidebar(&self.source_label)
            && !sidebar(&self.target_label)
            && !self.details.target_connection_id.as_deref().is_some_and(sidebar)
    }

    pub(crate) fn publication_unknown(&self) -> bool {
        super::super::publication_unknown(self.details.warning.as_deref())
    }

    pub fn can_retry(&self) -> bool {
        if self.is_imported_history() || self.publication_unknown() || self.details.packed_download() || self.details.unpublished {
            return false;
        }
        if self.status == SftpTransferStatus::Failed && self.details.retryable == Some(false)
            && self.details.checkpoint_bytes.unwrap_or_default() == 0 {
            return false;
        }
        matches!(self.status, SftpTransferStatus::Failed | SftpTransferStatus::Interrupted | SftpTransferStatus::Attention)
            || (self.status == SftpTransferStatus::Paused && self.details.reconnect_required)
    }

    pub fn can_copy_target_path(&self) -> bool {
        let path = self.target_path.trim();
        self.status == SftpTransferStatus::Completed && !path.is_empty() && path != "(temp)"
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.status == SftpTransferStatus::Completed {
            return 1.0;
        }
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.transferred_bytes as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
    }

    pub fn progress_percent(&self) -> u8 {
        (self.progress_ratio() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Request returned by `SftpWorkspaceState::apply` when the user opens a file
/// for editing in the built-in multi-tab code editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEditorRequest {
    pub title: String,
    pub path: String,
    pub host_label: String,
    pub fs_key: String,
    pub owner_tab_id: String,
    pub host_id: String,
    pub size: u64,
    pub encoding: String,
}

/// Archive format supported by the Create Archive modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpArchiveFormat {
    TarGz,
    Zip,
}

impl SftpArchiveFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::TarGz => ".tar.gz",
            Self::Zip => ".zip",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TarGz => "TAR.GZ",
            Self::Zip => "ZIP",
        }
    }
}

impl SftpArchiveFormat {
    // Radix Select searches the prefix typed in the last second. Repeated
    // letters cycle matches. Keep only enough text for the longest label.
    pub(super) fn search(
        buffer: &mut Option<(std::time::Instant, String)>,
        key: char,
        now: std::time::Instant,
    ) -> Option<Self> {
        let (last, query) = buffer.get_or_insert_with(|| (now, String::new()));
        if now.duration_since(*last).as_secs() >= 1 {
            query.clear();
        }
        *last = now;
        if query.len() <= "TAR.GZ".len() {
            query.push(key);
        }
        let prefix = if query.chars().all(|c| c == key) { &query[..key.len_utf8()] } else { query.as_str() };
        let prefix = prefix.to_ascii_uppercase();
        [Self::TarGz, Self::Zip].into_iter().find(|format| format.label().starts_with(&prefix))
    }

    pub(super) fn update_extension(self, name: &mut String) {
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(self.extension()) {
            for suffix in [".tar.gz", ".zip"] {
                if lower.ends_with(suffix) {
                    name.truncate(name.len() - suffix.len());
                    break;
                }
            }
            name.push_str(self.extension());
        }
    }
}

/// Resolution choice in the transfer conflict modal (`FileConflictAction` parity).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpConflictResolution {
    Overwrite,
    Skip,
    Rename,
    Merge,
    Stop,
}

/// Pending file/folder conflict record for the conflict resolution dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpConflictItem {
    pub transfer_id: String,
    pub source_fs_key: String,
    pub target_fs_key: String,
    pub target_side: SftpPaneSide,
    pub target_dir: String,
    pub file_name: String,
    pub source_path: String,
    pub target_path: String,
    pub is_directory: bool,
    pub existing_type: Option<SftpConflictExistingType>,
    pub apply_to_all_count: Option<usize>,
    pub existing_size: u64,
    pub new_size: u64,
    pub existing_modified: String,
    pub new_modified: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostPickerEntry {
    EmptyPane,
    SwitchTab,
}

#[derive(Debug, Clone)]
pub enum SftpSwitchTarget {
    Local,
    Host {
        host: HostEntry,
        source_session_id: Option<String>,
    },
}

impl PartialEq for SftpSwitchTarget {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local, Self::Local) => true,
            (
                Self::Host {
                    host: a,
                    source_session_id: sa,
                },
                Self::Host {
                    host: b,
                    source_session_id: sb,
                },
            ) => a.id == b.id && a.hostname == b.hostname && a.port == b.port && a.username == b.username && sa == sb,
            _ => false,
        }
    }
}

impl Eq for SftpSwitchTarget {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpVisibleRow {
    Entry {
        entry: ListedEntry,
        depth: usize,
        parent_dir: Arc<str>,
    },
    TreeLoading {
        parent_path: String,
        depth: usize,
    },
    TreeError {
        parent_path: String,
        depth: usize,
    },
}

/// Floating pane popovers (only one open at a time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpPopover {
    HostPicker(SftpPaneSide, HostPickerEntry),
    Bookmarks(SftpPaneSide),
    More(SftpPaneSide),
    Encoding(SftpPaneSide),
    TextEncoding(SftpPaneSide),
    ColumnMenu(SftpPaneSide),
    TabMenu {
        extended: bool,
        side: SftpPaneSide,
        tab_id: String,
    },
    ContextMenu {
        side: SftpPaneSide,
        entry_name: String,
        entry_path: Option<String>,
    },
}

/// Active modal dialog in the SFTP workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMutation {
    pub id: uuid::Uuid,
    pub fs_key: String,
    pub busy: bool,
    pub confirm_overwrite: bool,
}

impl EntryMutation {
    pub(super) fn new(fs_key: &str) -> Self {
        Self { id: uuid::Uuid::new_v4(), fs_key: fs_key.to_owned(), busy: false, confirm_overwrite: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpCredentialKind {
    Password,
    Passphrase,
    KeyboardInteractive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadTarget {
    pub(crate) tab_id: String,
    pub(crate) fs_key: String,
    pub(crate) local: bool,
    pub(crate) host_id: Option<String>,
    pub(crate) endpoint: String,
}

/// A pending change belongs to one connection, even if its key is reused.
/// A weak reference keeps a confirmation from extending the session lifetime.
#[derive(Debug, Clone)]
pub struct MutationSession(pub(crate) std::sync::Weak<dyn netcatty_transport::traits::SftpSession>);

impl PartialEq for MutationSession {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}
impl Eq for MutationSession {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpModalState {
    Credentials {request:uuid::Uuid, kind:SftpCredentialKind, side:SftpPaneSide, host_id:String, title:String, instructions:String, fields:Vec<(String,bool)>},
    Chmod {
        mutation: EntryMutation,
        tab_id: String,
        error: Option<String>,
        loaded: bool,
        side: SftpPaneSide,
        directory: String,
        file_name: String,
        mode: u16,
    },
    ArchiveCreate {
        mutation: EntryMutation,
        tab_id:String,
        format_open:bool,
        highlighted_format: SftpArchiveFormat,
        format_search: Option<(std::time::Instant, String)>,
        side: SftpPaneSide,
        directory: String,
        source_names: Vec<String>,
        archive_name: String,
        format: SftpArchiveFormat,
        error: Option<String>,
    },
    Conflict {
        items: Vec<SftpConflictItem>,
        apply_to_all: bool,
    },
    MoveCopy {
        side: SftpPaneSide,
        source_dir: String,
        source_paths: Vec<String>,
        mutation: EntryMutation,
        target_dir: String,
        lookup: Option<uuid::Uuid>,
        suggestions: Vec<String>,
        selected: Option<usize>,
        is_copy: bool,
        error: Option<String>,
    },
    NewEntry {
        tab_id: String,
        session: Option<MutationSession>,
        mutation: EntryMutation,
        side: SftpPaneSide,
        directory: String,
        is_folder: bool,
        name: String,
        error: Option<String>,
    },
    Rename {
        tab_id: String,
        session: Option<MutationSession>,
        mutation: EntryMutation,
        side: SftpPaneSide,
        directory: String,
        original_name: String,
        new_name: String,
        error: Option<String>,
    },
    ClipboardUpload {
        images: Vec<Arc<gpui_kit::Image>>,
        request: uuid::Uuid,
        side: SftpPaneSide,
        target: UploadTarget,
        directory: String,
        paths: Vec<String>,
    },
    BookmarkRemoval { side: SftpPaneSide, tab_id: String, bookmark: SftpBookmark },
    DeleteConfirm {
        request: uuid::Uuid,
        session: Option<MutationSession>,
        side: SftpPaneSide,
        tab_id: String,
        fs_key: String,
        directory: String,
        host_label: String,
        targets: Vec<String>,
        is_deleting: bool,
        error: Option<String>,
    },
    HostKeyVerification {
        request: uuid::Uuid,
        side: SftpPaneSide,
        host_id: String,
        hostname: String,
        port: u16,
        key_type: String,
        fingerprint: String,
        disputed: bool,
        previous_fingerprint: Option<String>,
        progress_logs: Vec<String>,
    },
}

impl SftpModalState {
    pub(crate) fn belongs_to_sidebar(&self)->bool {
        match self {
            Self::BookmarkRemoval{side,..}|Self::ClipboardUpload{side,..}|Self::Credentials{side,..}|Self::Chmod{side,..}|Self::ArchiveCreate{side,..}|Self::MoveCopy{side,..}|Self::NewEntry{side,..}|Self::Rename{side,..}|Self::DeleteConfirm{side,..}|Self::HostKeyVerification{side,..} => *side==SftpPaneSide::Sidebar,
            Self::Conflict{..}=>false,
        }
    }
}
