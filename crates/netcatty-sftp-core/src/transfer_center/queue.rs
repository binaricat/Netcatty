use super::*;

pub const MAX_BUILTIN_SFTP_EDITOR_BYTES: u64 = 10 * 1024 * 1024;

pub fn assert_sftp_file_fits_builtin_editor(size: Option<u64>) -> Result<(), String> {
    if size.unwrap_or(0) <= MAX_BUILTIN_SFTP_EDITOR_BYTES {
        return Ok(());
    }
    Err(
        "This file is too large for the built-in editor (maximum 10 MB). Download it or open it with another app."
            .to_string(),
    )
}

// ---------------------------------------------------------------------------
// 2. Delete Confirmation Target Path Derivation (`SftpPaneDialogs.tsx:126-146`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteConfirmDisplay {
    pub is_single_target: bool,
    pub delete_path: Option<String>,
    pub show_delete_list: bool,
    pub delete_list_items: Vec<String>,
}

pub(super) fn posix_basename(path: &str) -> String {
    let trimmed = path.trim_end_matches(crate::path::path_separator(path));
    if trimmed.is_empty() {
        return "/".to_string();
    }
    crate::path::path_leaf(trimmed)
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

pub fn derive_delete_confirm_display(
    targets: &[String],
    current_path: Option<&str>,
) -> DeleteConfirmDisplay {
    let is_single_target = targets.len() == 1;
    let unique_parents: Vec<String> = {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for target in targets {
            let parent = parent_posix_path(target);
            if !parent.is_empty() && seen.insert(parent.clone()) {
                out.push(parent);
            }
        }
        out
    };

    let delete_path = if is_single_target {
        targets.first().cloned()
    } else if unique_parents.len() == 1 {
        unique_parents.first().cloned()
    } else if unique_parents.len() > 1 {
        Some("Multiple locations".to_string())
    } else {
        current_path.map(str::to_string)
    };

    let show_delete_list = targets.len() > 1;
    let delete_list_items = if !show_delete_list {
        Vec::new()
    } else if unique_parents.len() == 1 {
        targets
            .iter()
            .map(|t| {
                let name = posix_basename(t);
                if name.is_empty() { t.clone() } else { name }
            })
            .collect()
    } else {
        targets.to_vec()
    };

    DeleteConfirmDisplay {
        is_single_target,
        delete_path,
        show_delete_list,
        delete_list_items,
    }
}

// ---------------------------------------------------------------------------
// 3. Conflict Typing, Replace/Unlink Safety & Dialog Presentation
//    (`domain/sftpConflict.ts` + `components/sftp/SftpConflictDialog.tsx`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SftpConflictExistingType {
    File,
    Directory,
    Symlink,
}

impl SftpConflictExistingType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
            Self::Symlink => "symlink",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "file" => Some(Self::File),
            "directory" => Some(Self::Directory),
            "symlink" => Some(Self::Symlink),
            _ => None,
        }
    }
}

pub fn get_sftp_conflict_type_key(
    is_directory: bool,
    existing_type: Option<SftpConflictExistingType>,
) -> String {
    let incoming = if is_directory { "directory" } else { "file" };
    let existing = match existing_type {
        Some(SftpConflictExistingType::File) => "file",
        Some(SftpConflictExistingType::Directory) => "directory",
        Some(SftpConflictExistingType::Symlink) => "symlink",
        None => "unknown",
    };
    format!("{incoming}:{existing}")
}

/// Fail-closed conflict replacement rule (`domain/sftpConflict.ts:8-20`):
/// - Unknown destination type: allowed for incoming file, disallowed for incoming folder.
/// - Symlink destination: allowed for both incoming file and folder (unlinks symlink first).
/// - File/directory destination: allowed iff incoming kind matches existing kind.
pub fn can_replace_sftp_conflict(
    is_directory: bool,
    existing_type: Option<SftpConflictExistingType>,
) -> bool {
    match existing_type {
        None => !is_directory,
        Some(SftpConflictExistingType::Symlink) => true,
        Some(SftpConflictExistingType::Directory) => is_directory,
        Some(SftpConflictExistingType::File) => !is_directory,
    }
}

/// Returns `true` strictly for confirmed symlinks so replace unlinks the link
/// itself instead of following it (`domain/sftpConflict.ts:22-24`).
pub fn should_unlink_sftp_conflict_before_replace(
    existing_type: Option<SftpConflictExistingType>,
) -> bool {
    matches!(existing_type, Some(SftpConflictExistingType::Symlink))
}

pub fn describe_sftp_incoming_kind(is_directory: bool) -> &'static str {
    if is_directory { "directory" } else { "file" }
}

pub fn describe_sftp_existing_kind(
    existing_type: Option<SftpConflictExistingType>,
) -> &'static str {
    if matches!(existing_type, Some(SftpConflictExistingType::Directory)) {
        "directory"
    } else {
        "file"
    }
}

pub fn sftp_replace_type_mismatch(
    is_directory: bool,
    existing_type: Option<SftpConflictExistingType>,
    target_path: &str,
) -> String {
    format!(
        "Cannot replace existing {} with {}: {target_path}",
        describe_sftp_existing_kind(existing_type),
        describe_sftp_incoming_kind(is_directory),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpConflictButtonVariant {
    Default,
    Outline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpConflictPreferredAction {
    Merge,
    Replace,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SftpConflictDialogPresentation {
    pub title_key: &'static str,
    pub description_key: &'static str,
    pub show_file_metadata: bool,
    pub show_directory_replace_warning: bool,
    pub merge_variant: SftpConflictButtonVariant,
    pub replace_variant: SftpConflictButtonVariant,
}

pub fn get_sftp_conflict_dialog_presentation(
    is_directory: bool,
    existing_type: Option<SftpConflictExistingType>,
) -> SftpConflictDialogPresentation {
    let is_destructive_directory_replace =
        is_directory && matches!(existing_type, Some(SftpConflictExistingType::Directory));
    let description_key = if !is_directory {
        "sftp.conflict.desc"
    } else {
        match existing_type {
            Some(SftpConflictExistingType::File) => "sftp.conflict.folderFileDesc",
            Some(SftpConflictExistingType::Symlink) => "sftp.conflict.folderSymlinkDesc",
            Some(SftpConflictExistingType::Directory) => "sftp.conflict.folderDesc",
            None => "sftp.conflict.folderUnknownDesc",
        }
    };

    SftpConflictDialogPresentation {
        title_key: if is_directory {
            "sftp.conflict.folderTitle"
        } else {
            "sftp.conflict.title"
        },
        description_key,
        show_file_metadata: !is_directory,
        show_directory_replace_warning: is_destructive_directory_replace,
        merge_variant: if is_destructive_directory_replace {
            SftpConflictButtonVariant::Default
        } else {
            SftpConflictButtonVariant::Outline
        },
        replace_variant: if is_destructive_directory_replace {
            SftpConflictButtonVariant::Outline
        } else {
            SftpConflictButtonVariant::Default
        },
    }
}

pub fn preferred_conflict_action(
    is_directory: bool,
    existing_type: Option<SftpConflictExistingType>,
) -> SftpConflictPreferredAction {
    let can_merge = is_directory && matches!(existing_type, Some(SftpConflictExistingType::Directory));
    let can_replace = can_replace_sftp_conflict(is_directory, existing_type);
    if can_merge {
        SftpConflictPreferredAction::Merge
    } else if can_replace && existing_type.is_some() {
        SftpConflictPreferredAction::Replace
    } else {
        SftpConflictPreferredAction::Duplicate
    }
}

// ---------------------------------------------------------------------------
// 4. Transfer Center Persistence, Restart Recovery & Fair Scheduler
//    (`domain/sftpTransferCenter.ts`)
// ---------------------------------------------------------------------------

pub const SFTP_TRANSFER_CENTER_VERSION: u32 = 1;
pub const SFTP_TRANSFER_HISTORY_MAX: usize = 200;
pub const SFTP_TRANSFER_HISTORY_MAX_AGE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferTaskStatus {
    Pending,
    Queued,
    Transferring,
    Pausing,
    Paused,
    Interrupted,
    Attention,
    Completed,
    Failed,
    Cancelled,
}

impl TransferTaskStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Queued => "queued",
            Self::Transferring => "transferring",
            Self::Pausing => "pausing",
            Self::Paused => "paused",
            Self::Interrupted => "interrupted",
            Self::Attention => "attention",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "queued" => Some(Self::Queued),
            "transferring" => Some(Self::Transferring),
            "pausing" => Some(Self::Pausing),
            "paused" => Some(Self::Paused),
            "interrupted" => Some(Self::Interrupted),
            "attention" => Some(Self::Attention),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    pub const fn is_running(self) -> bool {
        matches!(self, Self::Transferring | Self::Pausing)
    }

    pub const fn is_restored_interrupted(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Queued | Self::Transferring | Self::Pausing | Self::Paused
        )
    }

    pub const fn is_path_conflict_active(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Queued | Self::Transferring | Self::Pausing | Self::Paused
        )
    }

    pub const fn is_resumable_status(self) -> bool {
        matches!(
            self,
            Self::Paused | Self::Interrupted | Self::Failed | Self::Attention
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferControlKind {
    Standard,
    PackedDownload,
    CompressedUpload,
}

impl TransferControlKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::PackedDownload => "packed-download",
            Self::CompressedUpload => "compressed-upload",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "standard" => Some(Self::Standard),
            "packed-download" => Some(Self::PackedDownload),
            "compressed-upload" => Some(Self::CompressedUpload),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedConflictPayload {
    pub transfer_id: String,
    pub file_name: String,
    pub source_path: String,
    pub target_path: String,
    pub is_directory: bool,
    pub existing_type: Option<SftpConflictExistingType>,
    pub existing_size: u64,
    pub new_size: u64,
    pub existing_modified: u64,
    pub new_modified: u64,
}

/// Secret-safe persisted transfer record matching `SAFE_TASK_KEYS` in
/// `domain/sftpTransferCenter.ts:32-49`. Unknown fields (e.g. `password`,
/// `privateKey`) are automatically stripped on deserialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedTransferTask {
    pub id: String,
    pub file_name: String,
    pub source_path: String,
    pub target_path: String,
    pub directory_checkpoint: Option<DirectoryCheckpoint>,
    pub directory_entry_index: Option<u64>,
    pub directory_entry_identity: Option<String>,
    pub packed_target_paths: Option<Vec<String>>,
    pub source_connection_id: String,
    pub target_connection_id: String,
    /// Journal metadata only. Reconnect always verifies the actual endpoint.
    pub target_is_local: Option<bool>,
    pub target_host_id: Option<String>,
    pub target_connection_key: Option<String>,
    pub direction: String,
    pub status: TransferTaskStatus,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub speed: u64,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub background: Option<bool>,
    pub progress_mode: Option<String>,
    pub start_time: u64,
    pub end_time: Option<u64>,
    pub is_directory: bool,
    pub parent_task_id: Option<String>,
    pub source_last_modified: Option<u64>,
    pub preflight_stat_skipped: Option<bool>,
    pub retryable: Option<bool>,
    pub owner_id: Option<String>,
    pub source_host_id: Option<String>,
    pub source_host_label: Option<String>,
    pub target_host_label: Option<String>,
    pub phase: Option<String>,
    pub control_kind: Option<TransferControlKind>,
    pub resumable: Option<bool>,
    pub checkpoint_bytes: Option<u64>,
    pub priority: Option<u64>,
    pub updated_at: Option<u64>,
    pub conflict: Option<PersistedConflictPayload>,
    pub reconnect_required: Option<bool>,
    pub lifecycle_epoch: Option<u64>,
    /// GPUI local publication receipt. Only fixed-size identity digests, never paths or credentials.
    pub save_as_receipt: Option<String>,
    /// Keep cleared child checkpoints usable for a failed directory retry.
    pub dismissed_child: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedSftpTransferCenter {
    pub version: u32,
    pub tasks: Vec<PersistedTransferTask>,
}

impl Default for PersistedSftpTransferCenter {
    fn default() -> Self {
        Self {
            version: SFTP_TRANSFER_CENTER_VERSION,
            tasks: Vec::new(),
        }
    }
}

pub fn sanitize_sftp_transfer_task(
    mut task: PersistedTransferTask,
    restore_after_restart: bool,
    mut on_restored_packed_task: Option<&mut dyn FnMut(&str)>,
) -> Option<PersistedTransferTask> {
    if task.id.is_empty()
        || task.file_name.is_empty()
        || task.source_path.is_empty()
        || task.target_path.is_empty()
    {
        return None;
    }

    task.parent_task_id = task.parent_task_id.filter(|id| !id.is_empty());
    task.dismissed_child &= task.parent_task_id.is_some()
        && matches!(task.status, TransferTaskStatus::Completed | TransferTaskStatus::Cancelled);
    if !task.id.starts_with("saveas-v2-")
        || task.is_directory
        || task.phase.as_deref() != Some("publishing")
        || task.status != TransferTaskStatus::Transferring
        || !matches!(task.direction.as_str(), "download" | "local-copy")
        || !task.save_as_receipt.as_deref().is_some_and(|digest| {
            digest.len() == 128 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    {
        task.save_as_receipt = None;
    }
    if !task.is_directory || task.parent_task_id.is_some() || task.status.is_terminal() {
        task.directory_checkpoint = None;
    }
    task.directory_entry_index = task.directory_entry_index.filter(|&i| i <= 9_007_199_254_740_991);
    task.directory_entry_identity = task.directory_entry_identity.filter(|id| {
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    });
    if let Some(paths) = task.packed_target_paths.take() {
        let valid: Vec<String> = paths.into_iter().filter(|p| !p.is_empty()).collect();
        if !valid.is_empty() {
            task.packed_target_paths = Some(valid);
        }
    }

    if task
        .warning
        .as_deref()
        .is_none_or(|w| {
            // JavaScript trim includes the BOM but excludes NEXT LINE.
            w.chars().all(|c| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
        })
    {
        task.warning = None;
    }
    if task.preflight_stat_skipped != Some(true) {
        task.preflight_stat_skipped = None;
    }

    if restore_after_restart {
        if task.control_kind == Some(TransferControlKind::PackedDownload)
            && !task.status.is_terminal()
        {
            if let Some(cb) = on_restored_packed_task.as_deref_mut() {
                cb(&task.id);
            }
            task.status = TransferTaskStatus::Cancelled;
            task.speed = 0;
            task.retryable = Some(false);
            task.resumable = Some(false);
            task.reconnect_required = Some(false);
            task.phase = None;
        }

        if task.status.is_restored_interrupted()
            || task.status == TransferTaskStatus::Interrupted
        {
            task.status = TransferTaskStatus::Interrupted;
            task.speed = 0;
            task.reconnect_required = Some(true);
            task.phase = None;
            task.lifecycle_epoch = None;
            if task.error.as_deref().is_some_and(str::is_empty) {
                task.error = None;
            }
        }

        if task.control_kind == Some(TransferControlKind::CompressedUpload)
            && task.status == TransferTaskStatus::Attention
        {
            task.reconnect_required = Some(true);
        }
    }

    if task.status.is_terminal() && task.conflict.is_some() {
        task.conflict = None;
    }

    Some(task)
}

pub(super) fn task_to_json(task: &PersistedTransferTask) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), Value::String(task.id.clone()));
    m.insert("fileName".into(), Value::String(task.file_name.clone()));
    m.insert("sourcePath".into(), Value::String(task.source_path.clone()));
    m.insert("targetPath".into(), Value::String(task.target_path.clone()));
    if let Some(index) = task.directory_entry_index {
        m.insert("directoryEntryIndex".into(), json!(index));
    }
    if let Some(identity) = &task.directory_entry_identity {
        m.insert("directoryEntryIdentity".into(), json!(identity));
    }
    if let Some(checkpoint) = &task.directory_checkpoint {
        m.insert("directoryResumeCheckpoint".into(), checkpoint.json());
    }
    if let Some(paths) = &task.packed_target_paths {
        m.insert("packedTargetPaths".into(), json!(paths));
    }
    m.insert("sourceConnectionId".into(), Value::String(task.source_connection_id.clone()));
    m.insert("targetConnectionId".into(), Value::String(task.target_connection_id.clone()));
    if let Some(local) = task.target_is_local {
        m.insert("targetIsLocal".into(), Value::Bool(local));
    }
    if let Some(v) = &task.target_host_id {
        m.insert("targetHostId".into(), Value::String(v.clone()));
    }
    if let Some(v) = &task.target_connection_key {
        m.insert("targetConnectionKey".into(), Value::String(v.clone()));
    }
    m.insert("direction".into(), Value::String(task.direction.clone()));
    m.insert("status".into(), Value::String(task.status.as_str().into()));
    m.insert("totalBytes".into(), json!(task.total_bytes));
    m.insert("transferredBytes".into(), json!(task.transferred_bytes));
    m.insert("speed".into(), json!(task.speed));
    if let Some(v) = &task.error {
        m.insert("error".into(), Value::String(v.clone()));
    }
    if let Some(mode) = &task.progress_mode {
        m.insert("progressMode".into(), Value::String(mode.clone()));
    }
    if let Some(background) = task.background {
        m.insert("background".into(), Value::Bool(background));
    }
    if let Some(v) = &task.warning {
        m.insert("warning".into(), Value::String(v.clone()));
    }
    m.insert("startTime".into(), json!(task.start_time));
    if let Some(v) = task.end_time {
        m.insert("endTime".into(), json!(v));
    }
    m.insert("isDirectory".into(), Value::Bool(task.is_directory));
    if let Some(v) = &task.parent_task_id {
        m.insert("parentTaskId".into(), Value::String(v.clone()));
    }
    if let Some(v) = task.source_last_modified {
        m.insert("sourceLastModified".into(), json!(v));
    }
    if let Some(v) = task.preflight_stat_skipped {
        m.insert("preflightStatSkipped".into(), Value::Bool(v));
    }
    if let Some(v) = task.retryable {
        m.insert("retryable".into(), Value::Bool(v));
    }
    if let Some(v) = &task.owner_id {
        m.insert("ownerId".into(), Value::String(v.clone()));
    }
    if let Some(v) = &task.source_host_id {
        m.insert("sourceHostId".into(), Value::String(v.clone()));
    }
    if let Some(v) = &task.source_host_label {
        m.insert("sourceHostLabel".into(), Value::String(v.clone()));
    }
    if let Some(v) = &task.target_host_label {
        m.insert("targetHostLabel".into(), Value::String(v.clone()));
    }
    if task.dismissed_child {
        m.insert("dismissedChild".into(), Value::Bool(true));
    }
    if let Some(v) = &task.save_as_receipt {
        m.insert("saveAsReceipt".into(), Value::String(v.clone()));
    }
    if let Some(v) = &task.phase {
        m.insert("phase".into(), Value::String(v.clone()));
    }
    if let Some(v) = task.control_kind {
        m.insert("controlKind".into(), Value::String(v.as_str().into()));
    }
    if let Some(v) = task.resumable {
        m.insert("resumable".into(), Value::Bool(v));
    }
    if let Some(v) = task.checkpoint_bytes {
        m.insert("checkpointBytes".into(), json!(v));
    }
    if let Some(v) = task.priority {
        m.insert("priority".into(), json!(v));
    }
    if let Some(v) = task.updated_at {
        m.insert("updatedAt".into(), json!(v));
    }
    if let Some(c) = &task.conflict {
        let mut cm = Map::new();
        cm.insert("transferId".into(), Value::String(c.transfer_id.clone()));
        cm.insert("fileName".into(), Value::String(c.file_name.clone()));
        cm.insert("sourcePath".into(), Value::String(c.source_path.clone()));
        cm.insert("targetPath".into(), Value::String(c.target_path.clone()));
        cm.insert("isDirectory".into(), Value::Bool(c.is_directory));
        if let Some(et) = c.existing_type {
            cm.insert("existingType".into(), Value::String(et.as_str().into()));
        }
        cm.insert("existingSize".into(), json!(c.existing_size));
        cm.insert("newSize".into(), json!(c.new_size));
        cm.insert("existingModified".into(), json!(c.existing_modified));
        cm.insert("newModified".into(), json!(c.new_modified));
        m.insert("conflict".into(), Value::Object(cm));
    }
    if let Some(v) = task.reconnect_required {
        m.insert("reconnectRequired".into(), Value::Bool(v));
    }
    if let Some(v) = task.lifecycle_epoch {
        m.insert("lifecycleEpoch".into(), json!(v));
    }
    Value::Object(m)
}

pub(super) fn task_from_json(val: &Value) -> Option<PersistedTransferTask> {
    let obj = val.as_object()?;
    let id = obj.get("id")?.as_str()?.to_string();
    let file_name = obj.get("fileName")?.as_str()?.to_string();
    let source_path = obj.get("sourcePath")?.as_str()?.to_string();
    let target_path = obj.get("targetPath")?.as_str()?.to_string();
    let status = obj
        .get("status")
        .and_then(Value::as_str)
        .and_then(TransferTaskStatus::from_str_opt)?;

    let packed_target_paths = obj
        .get("packedTargetPaths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        });
    let conflict = obj.get("conflict").and_then(Value::as_object).and_then(|c| {
        Some(PersistedConflictPayload {
            transfer_id: c.get("transferId")?.as_str()?.to_string(),
            file_name: c.get("fileName")?.as_str()?.to_string(),
            source_path: c.get("sourcePath")?.as_str()?.to_string(),
            target_path: c.get("targetPath")?.as_str()?.to_string(),
            is_directory: c.get("isDirectory").and_then(Value::as_bool).unwrap_or(false),
            existing_type: c
                .get("existingType")
                .and_then(Value::as_str)
                .and_then(SftpConflictExistingType::from_str_opt),
            existing_size: c.get("existingSize").and_then(Value::as_u64).unwrap_or(0),
            new_size: c.get("newSize").and_then(Value::as_u64).unwrap_or(0),
            existing_modified: c.get("existingModified").and_then(Value::as_u64).unwrap_or(0),
            new_modified: c.get("newModified").and_then(Value::as_u64).unwrap_or(0),
        })
    });

    Some(PersistedTransferTask {
        id,
        file_name,
        source_path,
        target_path,
        directory_entry_index: obj.get("directoryEntryIndex")
            .and_then(Value::as_f64)
            .filter(|n| *n >= 0.0 && n.fract() == 0.0)
            .map(|n| n as u64),
        directory_entry_identity: obj.get("directoryEntryIdentity")
            .and_then(Value::as_str)
            .map(str::to_owned),
        directory_checkpoint: if obj.contains_key("completedFileTable") { None } else {
            obj.get("directoryResumeCheckpoint").and_then(DirectoryCheckpoint::parse)
        },
        packed_target_paths,
        source_connection_id: obj
            .get("sourceConnectionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target_connection_id: obj
            .get("targetConnectionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        target_is_local: obj.get("targetIsLocal").and_then(Value::as_bool),
        target_host_id: obj.get("targetHostId").and_then(Value::as_str).map(str::to_string),
        target_connection_key: obj
            .get("targetConnectionKey")
            .and_then(Value::as_str)
            .map(str::to_string),
        direction: obj
            .get("direction")
            .and_then(Value::as_str)
            .unwrap_or("upload")
            .to_string(),
        status,
        total_bytes: obj.get("totalBytes").and_then(Value::as_u64).unwrap_or(0),
        transferred_bytes: obj.get("transferredBytes").and_then(Value::as_u64).unwrap_or(0),
        speed: obj.get("speed").and_then(Value::as_u64).unwrap_or(0),
        error: obj.get("error").and_then(Value::as_str).map(str::to_string),
        progress_mode: obj.get("progressMode").and_then(Value::as_str).map(str::to_owned),
        background: obj.get("background").and_then(Value::as_bool),
        warning: obj.get("warning").and_then(Value::as_str).map(str::to_string),
        start_time: obj.get("startTime").and_then(Value::as_u64).unwrap_or(0),
        end_time: obj.get("endTime").and_then(Value::as_u64),
        is_directory: obj.get("isDirectory").and_then(Value::as_bool).unwrap_or(false),
        parent_task_id: obj.get("parentTaskId").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string),
        source_last_modified: obj.get("sourceLastModified").and_then(Value::as_u64),
        preflight_stat_skipped: obj.get("preflightStatSkipped").and_then(Value::as_bool),
        retryable: obj.get("retryable").and_then(Value::as_bool),
        owner_id: obj.get("ownerId").and_then(Value::as_str).map(str::to_string),
        source_host_id: obj.get("sourceHostId").and_then(Value::as_str).map(str::to_string),
        source_host_label: obj
            .get("sourceHostLabel")
            .and_then(Value::as_str)
            .map(str::to_string),
        target_host_label: obj
            .get("targetHostLabel")
            .and_then(Value::as_str)
            .map(str::to_string),
        phase: obj.get("phase").and_then(Value::as_str).map(str::to_string),
        control_kind: obj
            .get("controlKind")
            .and_then(Value::as_str)
            .and_then(TransferControlKind::from_str_opt),
        resumable: obj.get("resumable").and_then(Value::as_bool),
        checkpoint_bytes: obj.get("checkpointBytes").and_then(Value::as_u64),
        priority: obj.get("priority").and_then(Value::as_u64),
        updated_at: obj.get("updatedAt").and_then(Value::as_u64),
        conflict,
        reconnect_required: obj.get("reconnectRequired").and_then(Value::as_bool),
        lifecycle_epoch: obj.get("lifecycleEpoch").and_then(Value::as_u64),
        dismissed_child: obj.get("dismissedChild").and_then(Value::as_bool).unwrap_or(false),
        save_as_receipt: obj.get("saveAsReceipt").and_then(Value::as_str).map(str::to_owned),
    })
}

pub fn serialize_sftp_transfer_center(tasks: &[PersistedTransferTask]) -> String {
    let mut clean: Vec<Value> = tasks
        .iter()
        .cloned()
        .filter_map(|t| sanitize_sftp_transfer_task(t, false, None))
        .map(|t| task_to_json(&t))
        .collect();
    directory_checkpoint::compact(&mut clean);
    let payload = json!({
        "version": SFTP_TRANSFER_CENTER_VERSION,
        "tasks": clean,
    });
    serde_json::to_string(&payload).unwrap_or_else(|_| {
        format!("{{\"version\":{SFTP_TRANSFER_CENTER_VERSION},\"tasks\":[]}}")
    })
}


#[cfg(test)]
mod persisted_row_tests {
    use super::*;

    #[test]
    fn empty_parent_is_a_root_and_does_not_discard_the_directory_checkpoint() {
        let raw = json!({
            "id": "folder", "fileName": "src", "sourcePath": "/src", "targetPath": "/dst",
            "status": "paused", "isDirectory": true, "parentTaskId": "",
            "directoryResumeCheckpoint": {
                "version": 2, "coveredEntries": 3, "completedEntries": 2,
                "manifestHash": "a".repeat(64), "legacyPaths": ["/unused"]
            },
            "preflightStatSkipped": "true", "warning": "\u{feff} ",
            "packedTargetPaths": ["", 42, "/dst/file"],
            "directoryEntryIndex": 9007199254740992_u64,
            "directoryEntryIdentity": "B".repeat(64)
        });
        let mut task = task_from_json(&raw).unwrap();
        assert!(task.parent_task_id.is_none());
        task.parent_task_id = Some(String::new());
        let clean = sanitize_sftp_transfer_task(task, true, None).unwrap();
        assert!(clean.parent_task_id.is_none());
        assert_eq!(clean.status, TransferTaskStatus::Interrupted);
        assert!(clean.warning.is_none() && clean.preflight_stat_skipped.is_none());
        assert!(clean.directory_entry_identity.is_none() && clean.directory_entry_index.is_none());
        let saved = task_to_json(&clean);
        assert_eq!(saved["packedTargetPaths"], json!(["/dst/file"]));
        assert_eq!(saved["directoryResumeCheckpoint"].as_object().unwrap().len(), 4);
        assert_eq!(saved["directoryResumeCheckpoint"]["completedEntries"], 2);
    }
}
