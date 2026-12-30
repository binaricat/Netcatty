use super::*;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum FileMenuCommand { CopyPath, Duplicate, MoveToParent, Edit, OpenWith, OpenDefault, InsertPath, ChangeTerminalDir, ExternalEditor }

#[derive(Debug, Clone, Default)]
pub enum BookmarkMenu {
    #[default]
    Browse,
    Manage,
    Rename { global: bool, id: String, draft: String, edit: uuid::Uuid },
}

/// Every user interaction emitted by the SFTP view, panes, transfer queue, and modals.
#[derive(Debug, Clone)]
pub enum SftpAction {
    AnswerCredentials { request: uuid::Uuid, values: super::super::credentials::Answers },
    // Pane focus, split & magnification
    FocusPane(SftpPaneSide),
    SetSplitRatio(f32),
    NudgeSplitRatio(f32),
    ResetSplitRatio,
    ToggleMagnify(SftpPaneSide),
    RestoreMagnify,

    // Per-pane tabs & host picker
    ReorderTab { side: SftpPaneSide, dragged: String, target: String, after: bool },
    MoveTabToOtherSide { side: SftpPaneSide, tab_id: String },
    OpenTabMenu { side: SftpPaneSide, tab_id: String, extended: bool, position: gpui_kit::Point<gpui_kit::Pixels> },
    DuplicateTab { side: SftpPaneSide, tab_id: String, current_path: bool },
    SelectTab {
        side: SftpPaneSide,
        tab_id: String,
    },
    CloseTab {
        side: SftpPaneSide,
        tab_id: String,
    },
    DisconnectTab {
        side: SftpPaneSide,
        tab_id: String,
    },
    OpenLocalTab(SftpPaneSide),
    OpenHostTab {
        side: SftpPaneSide,
        host: HostEntry,
    },
    OpenConnectedHostTab {
        side: SftpPaneSide,
        host: HostEntry,
        source_session_id: Option<String>,
    },
    SwitchTabTarget {
        side: SftpPaneSide,
        tab_id: String,
        target: SftpSwitchTarget,
    },
    OpenColumnMenu(SftpPaneSide, gpui_kit::Point<gpui_kit::Pixels>),
    ResizeColumns(SftpPaneSide, super::super::column_layout::ColumnWidths),
    ToggleColumnVisibility(super::super::column_layout::SftpColumnKey),
    ToggleDirectoriesFirst(SftpPaneSide),

    // Popovers
    TogglePopover(SftpPopover),
    ClosePopover,
    SetHostPickerQuery(SftpPaneSide, HostPickerEntry, String),
    HostPickerStep {
        delta: isize,
        item_count: usize,
    },
    HostPickerPointerMoved,
    AddEmptyTab(SftpPaneSide),

    // Navigation & path bar
    NavigateBack(SftpPaneSide),
    NavigateForward(SftpPaneSide),
    NavigateUp(SftpPaneSide),
    NavigateHome(SftpPaneSide),
    NavigateTo {
        side: SftpPaneSide,
        path: String,
    },
    BeginEditPath(SftpPaneSide),
    SetPathInput {
        side: SftpPaneSide,
        edit: uuid::Uuid,
        value: String,
        completion: Option<usize>,
    },
    HighlightPathSuggestion { side: SftpPaneSide, edit: uuid::Uuid, index: usize },
    CommitPathEdit { side: SftpPaneSide, edit: uuid::Uuid, value: String },
    CancelPathEdit(SftpPaneSide),

    // Bookmarks
    BookmarkMenu(BookmarkMenu),
    SetBookmarkDraft { edit: uuid::Uuid, draft: String },
    ToggleCurrentBookmark(SftpPaneSide),
    AddGlobalBookmark(SftpPaneSide),
    NavigateBookmark {
        side: SftpPaneSide,
        path: String,
    },
    RequestDeleteBookmark { side: SftpPaneSide, bookmark: SftpBookmark },
    DeleteBookmark {
        global: bool,
        side: SftpPaneSide,
        bookmark_id: String,
    },
    RenameBookmark {
        edit: uuid::Uuid,
        global: bool,
        side: SftpPaneSide,
        bookmark_id: String,
        label: String,
    },
    ReorderBookmark {
        global: bool,
        side: SftpPaneSide,
        from_id: String,
        to_id: String,
    },

    // Toolbar toggles & settings
    EditToolbarLayout(crate::chrome::toolbar_customization::Change, Vec<&'static str>),
    SetToolbarLayout(serde_json::Value),
    ToggleViewMode(SftpPaneSide),
    CopyCurrentPath(SftpPaneSide),
    ToggleDensity(SftpPaneSide),
    ToggleFilter(SftpPaneSide),
    FocusFilter { side: SftpPaneSide, take_focus: bool },
    DismissFilter(SftpPaneSide),
    EscapeFilter(SftpPaneSide),
    SetFilter {
        side: SftpPaneSide,
        directory: FilterDirectory,
        query: String,
    },
    SetEncoding {
        side: SftpPaneSide,
        encoding: SftpEncoding,
    },
    SetTextEncoding {
        side: SftpPaneSide,
        encoding: &'static str,
    },
    ToggleHiddenFiles(SftpPaneSide),
    RefreshPane(SftpPaneSide),
    ToggleErrorLogs(SftpPaneSide),

    // Sorting & selection
    SortBy {
        side: SftpPaneSide,
        field: SftpSortField,
    },
    ClickListRow { side: SftpPaneSide, name: String, additive: bool, range: bool },
    SelectEntry {
        side: SftpPaneSide,
        name: String,
        additive: bool,
        range: bool,
    },
    ClearSelection(SftpPaneSide),
    SelectAllVisible(SftpPaneSide),
    Typeahead {side:SftpPaneSide,key:char},
    MoveSelection {
        side: SftpPaneSide,
        delta: i32,
        extend: bool,
    },
    SelectTreePath {
        side: SftpPaneSide,
        entry_path: String,
        additive: bool,
        range: bool,
    },
    SetTreePathState {
        side: SftpPaneSide,
        dir_path: String,
        loading: bool,
        error: bool,
    },
    ActivateTreePath {
        side: SftpPaneSide,
        entry_path: String,
    },
    ToggleTreeDir {
        side: SftpPaneSide,
        dir_path: String,
    },
    CopySelected(SftpPaneSide),
    CutSelected(SftpPaneSide),
    PasteClipboard(SftpPaneSide),
    PasteNativeClipboard(SftpPaneSide),
    CancelClipboardUpload(uuid::Uuid),
    ConfirmClipboardUpload(uuid::Uuid),
    DropFileRows {
        source:SftpPaneSide, source_tab:String, source_key:String,
        source_connection: uuid::Uuid, paths:std::sync::Arc<[String]>,
        side:SftpPaneSide, tab:String, key:String, directory:String,
    },
    DropLocalPaths { side:SftpPaneSide, directory:String, paths:Vec<std::path::PathBuf> },
    FileMenu { side:SftpPaneSide, target:String, command:FileMenuCommand },
    RequestUploadFiles {
        side: SftpPaneSide,
        target_dir: String,
    },
    RequestUploadFolder {
        side: SftpPaneSide,
        target_dir: String,
    },
    RequestDownloadToLocal {
        side: SftpPaneSide,
        paths: Vec<String>,
    },
    DismissHostKeyVerification(uuid::Uuid),
    ResolveHostKeyVerification {
        request: uuid::Uuid,
        accept: bool,
        save: bool,
    },

    // Row activation & file operations
    ActivateEntry {
        side: SftpPaneSide,
        name: String,
    },
    OpenEntryInEditor {
        side: SftpPaneSide,
        name: String,
    },
    TransferSelectedToOpposite(SftpPaneSide),
    TransferEntryToOpposite {
        side: SftpPaneSide,
        name: String,
    },
    DeleteEntry {
        side: SftpPaneSide,
        name: String,
    },

    // Modals: open / edit / submit / close
    OpenNewEntryModal {
        side: SftpPaneSide,
        is_folder: bool,
        tree_directory: Option<String>,
    },
    OpenRenameModal {
        side: SftpPaneSide,
        name: String,
    },
    OpenChmodModal {
        side: SftpPaneSide,
        name: String,
    },
    OpenArchiveCreateModal {
        side: SftpPaneSide,
        names: Vec<String>,
    },
    ExtractArchive {
        side: SftpPaneSide,
        archive_name: String,
    },
    OpenMoveCopyModal {
        side: SftpPaneSide,
        names: Vec<String>,
        is_copy: bool,
    },
    OpenDeleteConfirm {
        side: SftpPaneSide,
        targets: Vec<String>,
    },
    ConfirmDelete,
    SetDeleteProgress {
        is_deleting: bool,
        error: Option<String>,
    },
    EnqueueConflict(SftpConflictItem),
    CloseModal,

    // Chmod modal edits
    ToggleChmodBit(u16),
    SetChmodMode(u16),
    SetChmodOctalInput(String),
    ApplyChmod,
    ReadChmod,

    // Archive modal edits
    SetArchiveName(String),
    SetArchiveFormat(SftpArchiveFormat),
    ToggleArchiveFormat,
    HighlightArchiveFormat(SftpArchiveFormat),
    TypeArchiveFormat(char),
    CloseArchiveFormat,
    ConfirmArchiveOverwrite,
    SubmitArchive,

    // Conflict modal edits
    ToggleConflictApplyAll,
    ResolveConflict(SftpConflictResolution),
    ForConflict(std::sync::Arc<SftpConflictItem>, Box<SftpAction>),
    ResolveTransferConflict {
        id: String,
        resolution: SftpConflictResolution,
        apply_to_all: bool,
    },

    // Move/Copy modal edits
    SetMoveCopyTarget(String),
    CycleMoveDirectory { reverse: bool },
    CompleteMoveInput,
    DismissMoveSuggestions,
    ChooseMoveDirectory(String),
    ConfirmMoveInput(String),
    SubmitMoveCopy,

    // New Entry & Rename modal edits
    SetEntryNameInput(String),
    SubmitNewEntry,
    ConfirmFileOverwrite,
    CancelFileOverwrite,
    SubmitRename,

    // Transfer queue controls
    SetTransferQueueHeight(f32),
    ToggleTransferQueueCollapsed,
    SetTransferFilter(SftpTransferFilter),
    PauseTransfer(String),
    ResumeTransfer(String),
    PrioritizeTransfer(String),
    CancelTransfer(String),
    CancelTransferBatch(String),
    CancelTransferGroup(Vec<SftpAction>),
    RetryTransfer(String),
    RestartFailedFile(String),
    DismissTransfer(String),
    CopyTransferPath(String),
    RevealTransferFolder { id: String, sidebar: bool },
    ClearCompletedTransfers,
    ClearSidebarCompleted(String),
    ToggleTransferChildren(String),
    SetTransferChildNameWidth(f32),
}

/// Complete state of the dual-pane SFTP workspace.
#[derive(Debug, Clone)]
pub(super) struct PendingTransferConflict {
    pub(super) modal: SftpModalState,
    pub(super) reply: async_channel::Sender<(SftpConflictResolution, bool)>,
    pub(super) inline: bool,
}

impl PendingTransferConflict {
    pub(super) fn inline_item(&self) -> Option<&SftpConflictItem> {
        match &self.modal {
            SftpModalState::Conflict { items, .. } if self.inline && !self.reply.is_closed() => items.first(),
            _ => None,
        }
    }
}


impl SftpWorkspaceState {
    // A directory change keeps the original target. Never delete a matching
    // ID from another tab or a path replaced during sync.
    pub(super) fn confirm_bookmark_removal(&mut self, side: SftpPaneSide, global: bool, id: &str) -> bool {
        let Some(SftpModalState::BookmarkRemoval { side: owner, tab_id, bookmark }) = &self.active_modal else {
            return false;
        };
        if *owner != side || bookmark.global != global || bookmark.id != id {
            return false;
        }
        let pane = self.pane(side);
        let valid = pane.active_tab().is_some_and(|tab| &tab.id == tab_id)
            && pane.bookmarks.iter().any(|b| b.id == id && b.global == global && b.path == bookmark.path);
        self.active_modal = None;
        valid
    }
}


impl BookmarkMenu {
    // A queued change (including an IME commit) must not restart a rename
    // that Enter, Escape, blur or a different row has already finished.
    pub(super) fn update_draft(&mut self, edit: uuid::Uuid, value: String) {
        if let Self::Rename { edit: active, draft, .. } = self {
            if *active == edit {
                *draft = value;
            }
        }
    }
}
