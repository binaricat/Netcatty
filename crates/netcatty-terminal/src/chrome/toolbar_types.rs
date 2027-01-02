use super::*;

/// Encoding choices shared by the host/group form (`TerminalEncodingSelect`).
pub const TERMINAL_ENCODING_CHOICES: [(&str, &str); 2] = [("utf-8", "UTF-8"), ("gb18030", "GB18030")];

/// Expanded encoding choices exposed in the terminal overflow menu (`11b4-081`, `04b-152`).
pub const TERMINAL_TOOLBAR_ENCODING_CHOICES: &[(&str, &str)] =
    netcatty_domain::terminal_encoding::COMMON_TERMINAL_ENCODINGS;

pub fn resolve_toolbar_encoding_label(encoding: &str) -> String {
    let trimmed = encoding.trim();
    if trimmed.is_empty() {
        return "UTF-8".to_owned();
    }
    let normalized = netcatty_domain::terminal_encoding::normalize_terminal_encoding(Some(trimmed));
    let is_supported = netcatty_domain::terminal_encoding::is_supported_terminal_encoding(trimmed);
    if let Some((_, label)) = TERMINAL_TOOLBAR_ENCODING_CHOICES.iter().find(|(code, label)| {
        code.eq_ignore_ascii_case(trimmed)
            || label.eq_ignore_ascii_case(trimmed)
            || (is_supported && code.eq_ignore_ascii_case(normalized))
    }) {
        return (*label).to_owned();
    }
    if is_supported {
        normalized.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn toolbar_encoding_options(current_encoding: &str) -> Vec<(String, String)> {
    let trimmed = current_encoding.trim();
    let normalized = netcatty_domain::terminal_encoding::normalize_terminal_encoding(Some(trimmed));
    let is_supported = !trimmed.is_empty()
        && netcatty_domain::terminal_encoding::is_supported_terminal_encoding(trimmed);
    let mut options = Vec::with_capacity(TERMINAL_TOOLBAR_ENCODING_CHOICES.len() + 1);
    if !trimmed.is_empty()
        && !TERMINAL_TOOLBAR_ENCODING_CHOICES.iter().any(|(code, label)| {
            code.eq_ignore_ascii_case(trimmed)
                || label.eq_ignore_ascii_case(trimmed)
                || (is_supported && code.eq_ignore_ascii_case(normalized))
        })
    {
        let custom = if is_supported { normalized } else { trimmed };
        options.push((custom.to_owned(), custom.to_owned()));
    }
    for (code, label) in TERMINAL_TOOLBAR_ENCODING_CHOICES {
        options.push(((*code).to_owned(), (*label).to_owned()));
    }
    options
}

/// Preset ANSI-safe color swatches for `HostKeywordHighlightPopover`.
pub const HIGHLIGHT_COLOR_SWATCHES: &[&str] = &[
    "#F87171",
    "#FBBF24",
    "#34D399",
    "#38BDF8",
    "#A78BFA",
    "#F472B6",
];

/// Host-info bar: h-6 controls and py-0.5 padding (TerminalView.tsx).
pub const TERMINAL_TOPBAR_HEIGHT: f32 = 28.0;

/// Exact height of the compact floating speed-dial pill (`h-7` = `28px`).
pub const TERMINAL_COMPACT_PILL_HEIGHT: f32 = 28.0;

/// Container width threshold below which inline `TerminalServerStats` hides (`@container (max-width: 760px)`).
pub const SERVER_STATS_HIDE_WIDTH: f32 = 760.0;

/// Height of `TerminalDisconnectedNotice` (`h-7` = `28px`).
pub const DISCONNECTED_NOTICE_HEIGHT: f32 = 28.0;

/// Customizable toolbar action IDs matching official `TerminalToolbar.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerminalToolbarItem {
    Highlight,
    Sftp,
    Browser,
    YmodemSend,
    YmodemReceive,
    Compose,
    Search,
    SessionLog,
    OpenSessionLog,
    ConfigureOsc7,
    Recording,
    Scripts,
    History,
    Theme,
    Encoding,
    SystemManager,
    SidePanel,
    SplitHorizontal,
    SplitVertical,
    Reconnect,
    Disconnect,
    ClosePane,
}

pub use super::toolbar_layout::TerminalToolbarLayout;

/// Which deferred popover inside `TerminalComposeBar` is currently open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposePopoverKind {
    DirectoryPicker,
    GitBranchPicker,
    ManageSnippets,
    BroadcastMenu,
}

/// Which collapsible submenu inside the toolbar `⋮` overflow popover is currently open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowSubmenuKind {
    Encoding,
    OpenSessionLog,
}

/// Callback actions dispatched from terminal chrome controls and context menus.
#[derive(Debug, Clone)]
pub enum TerminalChromeAction {
    ToggleSearch,
    CloseSearch,
    SearchNext,
    SearchPrev,
    ToggleSearchCase,
    ToggleSearchRegex,
    ToggleSearchWholeWord,
    ToggleCompose,
    CloseCompose,
    SubmitCompose,
    ToggleComposeSendTarget,
    ToggleAllowBroadcastDuringPassword,
    OpenComposeContext(ComposeMenuAnchor),
    EditCompose(ComposeEdit),
    ToggleComposePopover(ComposePopoverKind),
    CloseComposePopover,
    DismissComposeOutside,
    StepComposeBranch(bool),
    HoverComposeBranch(usize),
    ChooseActiveComposeBranch,
    StepComposeDirectory(bool),
    HoverComposeDirectory(usize),
    ChooseActiveComposeDirectory,
    SelectComposeDirectory(String),
    NavigateComposeParentDirectory,
    ToggleComposeShowHidden,
    RefreshComposeDirectories,
    SwitchGitBranch(String),
    StageDeleteGitBranch(String),
    InsertComposeSnippet { id: String, send_now: bool },
    ReorderQuickSnippet(String,String,bool),
    QuickSnippetDrag(String,Option<(String,bool)>),
    TogglePinComposeSnippet(String),
    UnpinComposeSnippet(String),
    StartComposeResize(Pixels),
    CycleBroadcast,
    ToggleCompactActions,
    ToggleOverflowMenu,
    CloseOverflowMenu,
    ToggleOverflowSubmenu(OverflowSubmenuKind),
    SetEncoding(String),
    SessionLog(SessionLogAction),
    ConfigureOsc7,
    DismissOsc7Setup,
    ConfirmOsc7Setup,
    RespondOsc7337(crate::engine::Osc7337Decision),
    StartRecording,
    CopyAddress,
    CopySelection,
    PasteClipboard,
    UploadClipboardImage,
    PasteSelection,
    SelectAll,
    ClearBuffer,
    ToggleLineTimestamps,
    ToggleHostInfoBar,
    ToggleServerStats,
    HoverServerStats(Option<ServerStatsHoverCard>),
    StatsChipHidden(ServerStatsHoverCard),
    ToggleToolbarItem(TerminalToolbarItem),
    SetToolbarPlacement(TerminalToolbarItem, &'static str),
    ToolbarSubmenu(Option<TerminalToolbarItem>),
    OpenHostInfoMenu(Point<Pixels>),
    SwapToolbarItems(TerminalToolbarItem, TerminalToolbarItem),
    ResetToolbarLayout,
    OpenTopbarContextMenu(Point<Pixels>),
    CloseContextMenu,
    TriggerToolbar(TerminalToolbarItem),
    SetPaneMagnified(bool),
    TogglePaneFocusMode,
    DetachPane,
    /// Pointer went down on the pane drag handle (grip / title cluster) of a workspace pane.
    BeginPaneDrag(Point<Pixels>),
    FocusDisconnectedPane,
    Reconnect,
    Disconnect,
    ClosePane,
    CancelConnection,
    HostKeyDecision(HostKeyDecision),
    ConfirmMultilinePaste(String),
    ConfirmMultilinePasteEdited,
    ConfirmMultilinePasteLineByLine,
    SelectAuthMethod(TerminalAuthMethod),
    ToggleAuthKeyDropdown,
    SelectAuthKey(String),
    ToggleAuthIdentityDropdown,
    SelectAuthIdentity(String),
    ToggleAuthSubmitMenu,
    SubmitAuth { save_to_host: bool },
    SubmitFidoResponse(String),
    SubmitPrompt,
    TogglePromptRemember,
    TogglePromptMask(usize),
    ApplyTotpSuggestion(String),
    ApplyTotpSuggestionAt { index: usize, code: String },
    DismissPrompt,
    ToggleConnectionLogs,
    DismissConnectionDialog,
    AskAiSelection,
    SaveScreen,
    ToggleHighlightPopover,
    ToggleHighlightEnabled,
    ToggleHighlightRule(String),
    DeleteHighlightRule(String),
    SelectHighlightColor(String),
    ChangeHighlightColor(String, String),
    AddHighlightRule,
    ResetHighlightRules,
    RespondOsc52Read(bool),
    RespondOsc8Link(bool),
}

/// Pure protocol capability check matching `TerminalToolbar.tsx` & `TerminalToolbar.test.ts`:
/// encoding switching is supported for SSH, Telnet, and Serial only (not local, Mosh, ET, plugins).
pub fn toolbar_supports_encoding(protocol: &str) -> bool {
    let p = protocol.trim().to_ascii_lowercase();
    matches!(p.as_str(), "" | "ssh" | "telnet" | "serial")
}

/// Pure protocol gating matching `TerminalToolbar.tsx` & `TerminalToolbar.test.ts`:
/// returns whether a toolbar item should be rendered at all for `protocol`.
pub fn toolbar_is_item_available(item: TerminalToolbarItem, protocol: &str) -> bool {
    let p = protocol.trim().to_ascii_lowercase();
    let is_serial = p == "serial";
    let is_local = p == "local";
    let is_telnet = p == "telnet";
    let is_plugin = p.starts_with("plugin:");
    match item {
        TerminalToolbarItem::Sftp => !is_serial && !is_plugin,
        TerminalToolbarItem::ConfigureOsc7 => !is_serial && !is_plugin && !is_local && !is_telnet,
        TerminalToolbarItem::Browser => matches!(p.as_str(), "" | "ssh" | "mosh" | "local"),
        TerminalToolbarItem::YmodemSend | TerminalToolbarItem::YmodemReceive => is_serial,
        TerminalToolbarItem::History => !is_local && !is_serial && !is_telnet && !is_plugin,
        TerminalToolbarItem::Encoding => toolbar_supports_encoding(protocol),
        _ => true,
    }
}

/// SFTP also excludes legacy serial hosts whose protocol field is missing.
pub fn toolbar_item_available_for_host(item: TerminalToolbarItem, protocol: &str, host_id: Option<&str>) -> bool {
    if host_id.is_some_and(|id| id.starts_with("serial-")) {
        match item {
            TerminalToolbarItem::Sftp | TerminalToolbarItem::ConfigureOsc7 | TerminalToolbarItem::History => return false,
            TerminalToolbarItem::YmodemSend | TerminalToolbarItem::YmodemReceive => return true,
            _ => {}
        }
    }
    if host_id.is_some_and(|id| id.starts_with("local-"))
        && matches!(item, TerminalToolbarItem::History | TerminalToolbarItem::Encoding | TerminalToolbarItem::ConfigureOsc7) {
        return false;
    }
    toolbar_is_item_available(item, protocol)
}

/// Pure disabled-state rule matching `TerminalToolbar.tsx` & `TerminalToolbar.test.ts`:
/// SFTP, YMODEM, and History require `status == Connected`; Highlight is disabled on `local`/`serial`
/// (`HostKeywordHighlightPopover.tsx:121-151`, `04b-258`); Browser stays enabled when disconnected.
pub fn toolbar_is_item_disabled(
    item: TerminalToolbarItem,
    status: SessionStatus,
    protocol: &str,
) -> bool {
    let connected = status == SessionStatus::Connected;
    let p = protocol.trim().to_ascii_lowercase();
    match item {
        TerminalToolbarItem::Reconnect => matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting),
        TerminalToolbarItem::Disconnect => matches!(status, SessionStatus::Disconnected | SessionStatus::Error),
        TerminalToolbarItem::Highlight => p == "local" || p == "serial",
        TerminalToolbarItem::Sftp
        | TerminalToolbarItem::YmodemSend
        | TerminalToolbarItem::YmodemReceive
        | TerminalToolbarItem::ConfigureOsc7 | TerminalToolbarItem::Recording | TerminalToolbarItem::History => !connected,
        _ => false,
    }
}

/// Pure layout helper: should inline server stats render at this pane width?
pub fn should_show_inline_server_stats(pane_width_px: f32, enabled: bool) -> bool {
    enabled && pane_width_px >= SERVER_STATS_HIDE_WIDTH
}

/// Resolve the primary title and optional muted subtitle for the host info bar
/// based on `HostInfoBarTitleMode` (`TerminalView.tsx:378-393`).
pub fn resolve_host_info_bar_labels(
    label: &str,
    address: &str,
    protocol: &str,
    mode: HostInfoBarTitleMode,
) -> (String, Option<String>) {
    let name = label.trim();
    let addr = address.trim();
    if protocol.eq_ignore_ascii_case("local") {
        return (if !name.is_empty() { name } else { addr }.to_owned(), None);
    }
    match mode {
        HostInfoBarTitleMode::Address => {
            let primary = if !addr.is_empty() { addr } else { name };
            let subtitle = (!name.is_empty() && !name.eq_ignore_ascii_case(primary))
                .then(|| name.to_owned());
            (primary.to_owned(), subtitle)
        }
        HostInfoBarTitleMode::Label => {
            let primary = if !name.is_empty() { name } else { addr };
            let subtitle = (!addr.is_empty() && !addr.eq_ignore_ascii_case(primary))
                .then(|| addr.to_owned());
            (primary.to_owned(), subtitle)
        }
    }
}

