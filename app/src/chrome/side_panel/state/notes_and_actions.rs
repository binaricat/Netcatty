use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostNote {
    pub id: String,
    pub title: String,
    pub host_label: String,
    pub updated_at: String,
    pub tags: Vec<String>,
    pub content: String,
}

/// Only the tree navigation belongs to each mounted NotesManager. Note
/// contents, undo history and user editor settings remain in the shared vault.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct NoteTreeNavigation {
    pub selected: String,
    pub group: Option<String>,
    pub expanded: BTreeSet<String>,
    pub search_open: bool,
    pub query: String,
    pub pinned_only: bool,
    pub heading: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotesPanelState {
    pub(crate) navigation: HashMap<String, NoteTreeNavigation>,
    pub(crate) vault_tree: Option<(String, NoteTreeNavigation)>,
    pub return_by_tab: HashMap<String, DomainSidePanelTool>,
    pub open_by_tab: HashMap<String, String>,
    pub drafts: HashMap<String, (u64, String)>,
    pub draft_revision: u64,
    pub notes: Vec<HostNote>,
    pub selected_note_id: String,
    pub edit_mode: bool,
    pub status_notice: Option<String>,
}

impl Default for NotesPanelState {
    fn default() -> Self {
        Self {
            navigation: HashMap::new(),
            vault_tree: None,
            return_by_tab: HashMap::new(),
            open_by_tab: HashMap::new(),
            drafts: HashMap::new(),
            draft_revision: 0,
            notes: Vec::new(),
            selected_note_id: String::new(),
            edit_mode: false,
            status_notice: None,
        }
    }
}

#[cfg(test)]
pub const NOTES_QUICK_INSERTS: &[(&str, &str)] = &[
    (
        "Checklist",
        "\n- [ ] Verify health endpoint\n- [ ] Check service logs",
    ),
    ("Timestamp", "\n[UTC] Verified on host."),
    ("SSH Tunnel", "\nssh -N -L 8080:127.0.0.1:8080 user@host"),
    ("Rollback", "\nRollback: git checkout HEAD~1"),
];

// ---------------------------------------------------------------------------
// Root SidePanelState + SidePanelAction
// ---------------------------------------------------------------------------


#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum SidePanelAction {
    OpenVaultSection(crate::model::VaultNavSection),
    OpenVaultSnippet(String),
    OpenVaultNote(String),
    OpenVaultHost(String),
    // Panel chrome & split layout
    OpenTool(SidePanelTool),
    OpenDomainTool(DomainSidePanelTool),
    ToggleTool(SidePanelTool),
    /// External trigger (e.g. terminal topbar button): toggles closed on 2nd click when active.
    ToggleExternalTool(SidePanelTool),
    /// Cmd/Ctrl+\ shortcut: closes if open, else reopens remembered lastTab or fallback.
    ToggleSidePanel {
        fallback_tool: SidePanelTool,
    },
    SwitchActiveTab(String),
    #[allow(dead_code)]
    SelectToolInPane {
        pane_id: String,
        tool: SidePanelTool,
    },
    CyclePaneTool(String),
    SetDock(SidePanelDock),
    #[allow(dead_code)]
    SetPanelSize(f32),
    SetPanelSizeWithGuard {
        size: f32,
        commit_persist: bool,
    },
    SetSurfaceMetrics {
        terminal_layer_width: f32,
        available_surface_width: f32,
        available_surface_height: f32,
    },
    SplitPane(SplitDirection),
    SplitPaneWithTool {
        direction: SplitDirection,
        tool: SidePanelTool,
    },
    SplitPaneWithDomainTool {
        direction: SplitDirection,
        tool: DomainSidePanelTool,
        /// Only menu picks require a still-focused, measured source pane.
        menu_pane_id: Option<String>,
    },
    ResizeSplit {
        split_id: String,
        sizes: Vec<f32>,
    },
    StepResizeSplit {
        split_id: String,
        divider_index: usize,
        delta: f32,
    },
    MagnifyPane(String),
    RestoreMagnifiedPane,
    SaveLayoutAsDefault,
    ClearDefaultLayout,
    WithdrawPluginPane {
        tab_id: String,
        pane_id: String,
        tool: DomainSidePanelTool,
    },
    SetTabPlacement {
        tool_id: String,
        placement: ToolbarItemPlacement,
    },
    MoveTab {
        tool_id: String,
        delta: isize,
    },
    ReorderTab {
        dragged_id: String,
        target_id: String,
        after: bool,
    },
    ResetTabLayout,
    ToggleToolbarPopover(SidePanelToolbarPopover),
    StepToolbarPopover(isize),
    #[allow(dead_code)]
    CloseToolbarPopover,
    FocusPane(String),
    ClosePane(String),
    ClosePanel,

    // Tool 1: SFTP
    SftpSelectEntry(String),
    SftpNavigateParent,
    SftpNavigateHome,
    SftpGoToTerminalDirectory,
    SftpToggleTerminalDirectoryFollow,
    SftpOpenEntry(String),
    SftpRefresh,
    SftpUpload,
    SftpDownload(Option<String>),
    SftpToggleHostPicker,
    SftpSetHostPickerQuery(String),
    SftpSwitchHost(Option<String>),
    SftpToggleQueueCollapsed,

    // Tool 2: Host Browser
    BrowserNewTab,
    BrowserFocusAddress,
    BrowserReorderTab{tab:String,before:String},
    BrowserSelectTab(String),
    BrowserCloseTab(String),
    BrowserBack,
    BrowserForward,
    BrowserReload,
    BrowserStop,
    BrowserDismissError,
    BrowserChooseCertificate,
    BrowserNavigateUrl(String),
    BrowserOpenBookmark(String),
    BrowserSiteMenu(Option<(String, gpui_kit::Point<Pixels>)>),
    BrowserEditSiteIcon(String),
    BrowserResetSiteIcon(String),
    BrowserSaveSiteIcon,
    BrowserCancelSiteIcon,
    BrowserToggleBookmarks,
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    BrowserImportBookmarksFile,
    BrowserNewBookmark,
    BrowserCancelBookmark,
    BrowserEditBookmark(String),
    BrowserSetBookmarkScope(bool),
    BrowserBookmarkIconMode(BookmarkIconChoice),
    BrowserBookmarkColor(String),
    BrowserChooseBookmarkImage,
    BrowserDropBookmarkImage(std::path::PathBuf),
    BrowserRemoveBookmarkImage,
    BrowserRemoveBookmark(String),
    BrowserAddBookmark {
        title: String,
        url: String,
    },
    BrowserToggleDownloads,
    BrowserDownloadMenu(String,bool),
    BrowserDownloadCommand(&'static str, String),
    BrowserToggleSocks5,

    // Tool 3: Scripts / Snippets
    ScriptsSetTab(ScriptsTab),
    ScriptsToggleRecord,
    ScriptsToggleSearch,
    #[allow(dead_code)]
    ScriptsSetSearch(String),
    ScriptsTogglePackage(String),
    ScriptsExpandAllPackages,
    ScriptsCollapseAllPackages,
    ScriptsToggleMultiSelect,
    ScriptsToggleSelectSnippet(String),
    ScriptsClearSelection,
    ScriptsDeleteSelected,
    ScriptsOpenNewItem(ScriptsNewItemMode),
    ScriptsCloseNewItem,
    ScriptsClearPackageError,
    ScriptsCreateSnippet {
        name: String,
        package_path: String,
        command: String,
        is_script: bool,
    },
    ScriptsCreatePackage(String),
    ScriptsRunSnippet(String),
    ScriptsRowMenu(String, gpui_kit::Point<gpui_kit::Pixels>),
    ScriptsStopRun(String),
    ScriptsTogglePauseRun(String),
    ScriptsViewRunLogs(String),
    ScriptsCloseRunLogs,

    // Tool 4: Command History
    HistorySetScope(HistoryScope),
    HistoryRefresh,
    HistorySetSearch(String),
    HistorySelectEntry(String),
    HistoryInsertEntry(String),
    HistoryRunEntry(String),
    HistorySaveSnippet(String),
    HistoryDelete(String),
    HistoryConfirmClear(bool),
    HistoryClear,

    // Tool 5: Theme & Font
    ThemeSelect(String),
    ThemeSelectFont(String),
    ThemeFontSizeDelta(f32),
    ThemeSetFontWeight(u16),
    ThemeResetFontWeight,
    ThemeResetSelection,
    ThemeResetFontFamily,
    ThemeResetFontSize,
    ThemeToggleFollowApp,

    // Tool 6: AI / Catty Chat
    AiSelectAgent(AiAgentKind),
    #[allow(dead_code)]
    AiSelectModel(String),
    #[allow(dead_code)]
    AiCycleModel,
    AiSetThinkingLevel(String),
    AiSetPermissionMode(AiPermissionMode),
    AiToggleAgentMenu,
    AiToggleModelMenu,
    AiToggleThinkingMenu,
    AiTogglePermissionMenu,
    AiToggleAttachMenu,
    AiToggleMentionMenu,
    AiToggleSlashMenu,
    AiCloseAllMenus,
    AiToggleThinking(String),
    AiToggleToolExpand(String),
    AiToggleActivitiesExpand(String),
    AiApproveToolCall(String),
    AiAlwaysAllowToolCall(String),
    AiDenyToolCall(String),
    AiStopStreaming,
    AiUndoLastTurn,
    AiExportSession,
    AiForkFromMessage(String),
    AiAddAttachment(String),
    AiRemoveAttachment(usize),
    AiToggleHistoryDrawer,
    AiHistoryFile { import:bool },
    AiManageChat(super::super::ai_chat::global_manager::Action),
    AiSetHistoryScopeGlobal(bool),
    #[allow(dead_code)]
    AiSetHistorySearch(String),
    AiSelectSession(String),
    AiDeleteSession(String),
    #[allow(dead_code)]
    AiRenameSession {
        session_id: String,
        title: String,
    },
    AiNewSession,
    AiSendPromptChip(String),
    AiSelectProviderModel {
        provider_id: String,
        model_id: String,
    },
    AiToggleModelPickerProvidersView,
    AiOpenSettings,
    AiCompactContext,
    AiRenameActiveChat(String),

    // Tool 7: System Manager
    SystemSelectTab(SystemManagerTab),
    SystemSetTabLayout(serde_json::Value),
    SystemCustomizeTabs(Option<(gpui_kit::Point<Pixels>, Option<usize>)>),
    SystemToggleTabOverflow,
    SystemCloseTabOverflow,
    #[allow(dead_code)]
    SystemSetFilter(String),
    SystemSetProcessFilter(ProcessFilter),
    SystemSetProcessSort(ProcessSortField),
    SystemSelectProcess(u32),
    SystemSignalProcess {
        pid: u32,
        signal: &'static str,
    },
    SystemSetPortsFilter(PortsFilter),
    SystemSetServicesFilter(ServicesFilter),
    SystemToggleExpandTmux(String),
    SystemCreateTmuxSession(String),
    SystemTmuxPrompt(TmuxPrompt),
    SystemTmuxSnippetMode(bool),
    SystemTmuxSelectSnippet(String),
    SystemTmuxSubmit,
    SystemTmuxCancel,
    SystemSetDockerSubTab(DockerSubTab),
    SystemSetDockerFilter(DockerFilter),
    SystemSetDockerRuntime(DockerRuntimeKind),
    SystemToggleExpandContainer(String),
    SystemRemoveDockerImage(String),
    SystemSelectImage(ImageKey),
    SystemImageRaw(ImageKey),
    SystemTagImage(ImageKey),
    SystemTagSubmit(ImageKey),
    SystemTagCancel,
    SystemDockerAuthorize(uuid::Uuid, gpui_kit::Entity<gpui_kit::component::input::InputState>),
    SystemRefresh,
    SystemRetryFullRefresh(uuid::Uuid),
    SystemKillProcess(u32),
    SystemAttachTmux(String),
    SystemAttachTmuxWindow(String, u32),
    SystemKillTmux(String),
    SystemToggleDockerContainer(String),
    SystemRestartDockerContainer(String),
    SystemTogglePortForward(u16),
    SystemForwardListener {
        attempt: Option<uuid::Uuid>,
        row: ListeningPortRow,
        stop: Option<String>,
    },
    SystemForwardSubmit(uuid::Uuid),
    SystemForwardCancel(uuid::Uuid),
    SystemForwardEdited(uuid::Uuid),
    SystemToggleService(String),
    SystemRestartService(String),
    SystemRestartKubePod(String),
    SystemRequestConfirm(SystemConfirmAction),
    SystemConfirmSubmit,
    SystemConfirmCancel,
    SystemOpenRenicePrompt(u32),
    SystemReniceSubmit,
    SystemReniceCancel,
    SystemDockerAction {
        container_id: String,
        action: SystemDockerContainerOp,
    },
    SystemOpenContainerShell(String),
    SystemOpenContainerLogs(String),
    SystemSelectKubeContext(String),
    SystemSelectKubeNamespace(String),
    SystemKubePodCommand {
        pod_name: String,
        action: SystemKubePodOp,
        container: Option<String>,
    },
    SystemKubeContainerPickerCancel,
    SystemDeleteKubePod(String),

    // Tool 8: Notes
    NotesSelect(String),
    NotesToggleEditMode,
    NotesDraftChanged { note_id: String, content: String },
    NotesFlushDraft,
    NotesUpdateContent {
        note_id: String,
        content: String,
    },
    NotesQuickInsert(&'static str),
    NotesCreate,
}
