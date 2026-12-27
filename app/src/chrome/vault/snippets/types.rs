use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetKind {
    Snippet,
    ScriptJs,
    /// Legacy compatibility variant for `vault_runtime.rs` / `shell.rs`.
    /// Official Netcatty (`ScriptEditorPanel.tsx:57`, `domain/scriptApiReference.ts:11`)
    /// executes JavaScript only and exposes no Python UI.
    #[doc(hidden)]
    ScriptPy,
}

impl SnippetKind {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Snippet => "Snippet",
            Self::ScriptJs | Self::ScriptPy => "Automation Script",
        }
    }

    #[allow(dead_code)]
    pub const fn language_label(self) -> &'static str {
        match self {
            Self::Snippet => "Shell",
            Self::ScriptJs | Self::ScriptPy => "JavaScript",
        }
    }

    pub const fn is_automation_script(self) -> bool {
        matches!(self, Self::ScriptJs | Self::ScriptPy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptTrigger {
    Manual,
    OnConnect,
    OnOutput,
}

impl ScriptTrigger {
    #[allow(dead_code)]
    pub const ALL: &[Self] = &[Self::Manual, Self::OnConnect, Self::OnOutput];

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::OnConnect => "onConnect",
            Self::OnOutput => "onOutput",
        }
    }

    pub(super) fn from_label(s: &str) -> Self {
        match s {
            "onConnect" => Self::OnConnect,
            "onOutput" => Self::OnOutput,
            _ => Self::Manual,
        }
    }

    #[allow(dead_code)]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Manual => "Manual run",
            Self::OnConnect => "Run on connect",
            Self::OnOutput => "Run on output match",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnippetsViewMode {
    #[default]
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnippetsSortMode {
    #[default]
    Manual,
    Az,
    Za,
    Newest,
    Oldest,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryMenu {
    View,
    Sort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnippetsKindFilter {
    #[default]
    All,
    SnippetsOnly,
    ScriptsOnly,
}

impl SnippetsKindFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::SnippetsOnly,
            Self::SnippetsOnly => Self::ScriptsOnly,
            Self::ScriptsOnly => Self::All,
        }
    }

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::SnippetsOnly => "Snippets",
            Self::ScriptsOnly => "Scripts",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SnippetItemOptions {
    pub order: Option<i64>,
    pub target_ids:Vec<String>,
    pub target_ids_explicit: bool,
    pub target_groups:Option<Vec<String>>,
    pub no_auto_run: bool,
    pub line_by_line: bool,
    pub targets_all_hosts: bool,
    pub trigger_pattern: String,
    pub shortkey: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ShellHistoryPreviewItem {
    pub id: String,
    pub command: String,
    pub host_label: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SnippetItem {
    pub id: String,
    pub package_path: String,
    pub name: String,
    pub kind: SnippetKind,
    pub trigger: ScriptTrigger,
    pub code: String,
    pub variables: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SnippetsState {
    pub target_picker: Option<TargetPicker>,
    pub target_original: Option<(String,SnippetItemOptions)>,
    pub target_picker_revision: u64,
    pub packages: Vec<String>,
    pub selected_package: Option<String>,
    pub items: Vec<SnippetItem>,
    pub editing_id: Option<String>,
    pub draft: Option<SnippetDraft>,
    pub command_height: f32,
    pub command_resize_start: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    pub command_expanded: bool,
    pub recording_shortkey: bool,
    pub shortkey_error: Option<String>,
    pub(crate) shortkey_draft: ShortkeyDraft,
    pub run_modal_item_id: Option<String>,
    pub last_run_notice: Option<String>,
    pub view_mode: SnippetsViewMode,
    pub sort_mode: SnippetsSortMode,
    pub library_menu: Option<LibraryMenu>,
    pub kind_filter: SnippetsKindFilter,
    pub search_query: String,
    pub new_menu_open: bool,
    pub show_history_panel: bool,
    pub multi_select_mode: bool,
    pub selected_item_ids: BTreeSet<String>,
    pub is_recording_script: bool,
    pub item_options: BTreeMap<String, SnippetItemOptions>,
    pub shell_history: Vec<ShellHistoryPreviewItem>,
    pub history_limit: usize,
    pub history_loading: Option<std::time::Instant>,
    pub history_labels: HashSet<String>,
    pub history_scroll: ScrollHandle,
    pub history_copied: Option<(String, std::time::Instant)>,
    pub search_rev: u64,
    pub editor_rev: u64,
    pub run_modal_rev: u64,
    pub run_var_values: BTreeMap<String, String>,
    pub new_package_dialog_open: bool,
    pub new_package_rev: u64,
    pub import_dialog_open: bool,
    pub pending_import: Option<PendingSnippetImport>,
    pub rename_package_path: Option<String>,
    pub rename_package_name: String,
    pub rename_package_error: Option<RenamePackageError>,
    pub rename_package_rev: u64,
    pub delete_target: Option<SnippetDeleteTarget>,
    pub delete_focus: Option<([FocusHandle; 3], Option<FocusHandle>)>,
    pub context_menu: Option<SnippetsContextMenuState>,
    pub body_scroll: ListState,
    pub(crate) motion: motion::Motion,
    pub body_list_layout: std::cell::Cell<(usize, u16, bool, u64)>,
}

impl Default for SnippetsState {
    fn default() -> Self {
        Self {
            target_picker: None,
            target_original: None,
            target_picker_revision: 0,
            packages: Vec::new(),
            selected_package: None,
            items: Vec::new(),
            editing_id: None,
            draft: None,
            command_height: 120.0,
            command_resize_start: Default::default(),
            command_expanded: false,
            recording_shortkey: false,
            shortkey_error: None,
            shortkey_draft: ShortkeyDraft::default(),
            run_modal_item_id: None,
            last_run_notice: None,
            view_mode: SnippetsViewMode::Grid,
            sort_mode: SnippetsSortMode::Manual,
            library_menu: None,
            kind_filter: SnippetsKindFilter::All,
            search_query: String::new(),
            new_menu_open: false,
            show_history_panel: false,
            multi_select_mode: false,
            selected_item_ids: BTreeSet::new(),
            is_recording_script: false,
            item_options: BTreeMap::new(),
            shell_history: Vec::new(),
            history_limit: 30,
            history_loading: None,
            history_labels: Default::default(),
            history_scroll: Default::default(),
            history_copied: None,
            search_rev: 0,
            editor_rev: 0,
            run_modal_rev: 0,
            run_var_values: BTreeMap::new(),
            new_package_dialog_open: false,
            new_package_rev: 0,
            import_dialog_open: false,
            pending_import: None,
            rename_package_path: None,
            rename_package_name: String::new(),
            rename_package_error: None,
            rename_package_rev: 0,
            delete_target: None,
            delete_focus: None,
            context_menu: None,
            body_scroll: ListState::new(0, ListAlignment::Top, px(384.0)),
            motion: Default::default(),
            body_list_layout: std::cell::Cell::new((0, 0, false, 0)),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) enum ShortkeyDraft {
    #[default]
    Unchanged,
    Assign(String),
    Clear,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum SnippetsAction {
    Target(TargetAction),
    SelectPackage(Option<String>),
    OpenEditor(String),
    CloseEditor,
    SetCommandExpanded(bool),
    SaveEditor,
    SaveAndRun,
    RunScriptDraft,
    ResizeCommand(f32),
    FinishResize,
    CreateNew(SnippetKind),
    #[allow(dead_code)]
    CycleItemTrigger(String),
    OpenRunModal(String),
    CloseRunModal,
    SetRunVarValue {
        name: String,
        value: String,
    },
    ConfirmMultiHostRun(String),
    DeleteItem(String),
    ToggleNewMenu,
    ClosePopovers,
    OpenNewPackageDialog,
    CloseNewPackageDialog,
    CreatePackage,
    CreatePackageWithName(String),
    TriggerImport,
    CloseImportDialog,
    ChooseImportFiles,
    DownloadImportExamples,
    ConfirmImport {
        overwrite: bool,
    },
    OpenRenamePackageDialog(String),
    SetRenamePackageName(String),
    ConfirmRenamePackage(String),
    CloseRenamePackageDialog,
    OpenContextMenu(SnippetsContextTarget, Point<Pixels>),
    CloseContextMenu,
    ExportSnippet(String),
    ExportPackage(String),
    ExportSelected,
    CopyItemCommand(String),
    RunItem(String),
    RequestDeleteItem(String),
    RequestDeletePackage(String),
    RequestDeleteSelected,
    ConfirmDelete,
    CancelDelete,
    ExpandScriptEditor(String),
    ToggleHistoryPanel,
    SaveHistoryAsSnippet(String),
    LabelHistory(String, bool),
    CopyHistory(String),
    MoreHistory,
    ToggleViewMode,
    MoveEntry(LibraryMove),
    OpenLibraryMenu(LibraryMenu),
    SelectView(SnippetsViewMode),
    SelectSort(SnippetsSortMode),
    CycleKindFilter,
    SetSearchQuery(String),
    ClearSearch,
    ToggleMultiSelect,
    ToggleSelectItem(String),
    SelectAllVisible,
    ClearSelection,
    DeleteSelected,
    SetItemName(String, String),
    SetItemDescription(String, String),
    SetItemCode(String, String),
    SetItemKind(String, SnippetKind),
    TriggerMenu(bool),
    SetItemTrigger(String, ScriptTrigger),
    SetItemPackage(String, String),
    SetItemTriggerPattern(String, String),
    RecordShortkey,
    ClearShortkey,
    ToggleNoAutoRun(String),
    ToggleMultiLineDelay(String),
    ToggleTargetsAllHosts(String),
    ToggleRecordScript,
    DismissNotice,
}

