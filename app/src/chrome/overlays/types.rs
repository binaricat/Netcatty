use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopBarPopover {
    QuickControls,
    TransferCenter,
    SyncStatus,
    TabOverflow,
}

impl TopBarPopover {
    /// Toggle a top-bar popover: clicking the active trigger a second time closes it;
    /// clicking a different trigger switches directly to the new popover.
    pub fn toggle(current: Option<Self>, target: Self) -> Option<Self> {
        if current == Some(target) {
            None
        } else {
            Some(target)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SyncPopoverSummary {
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub account_label: Option<String>,
    pub local_version: u64,
    pub remote_version: Option<u64>,
    pub is_syncing: bool,
    pub stop: Option<bool>,
    pub pending_edits: bool,
    pub error_message: Option<String>,
}

impl SyncPopoverSummary {
    pub(crate) fn icon(&self, id: &'static str, fallback: IconName, size: f32, window: &Window) -> AnyElement {
        if !self.is_syncing {
            return Icon::new(fallback).size(px(size)).into_any_element();
        }
        let spinner = Icon::new(IconName::LoaderCircle).size(px(size));
        if !window.is_window_active() {
            return spinner.into_any_element();
        }
        spinner.with_animation(
            id,
            Animation::new(std::time::Duration::from_secs(1)).repeat(),
            |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
        ).into_any_element()
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.provider_name.is_some() && (self.pending_edits || self.remote_version.is_some_and(|v|v!=self.local_version))
    }
    pub(crate) fn indicator(&self)->Option<Hsla>{
        if self.is_syncing {Some(rgb(0x3b82f6).into())}
        else if self.error_message.is_some(){Some(rgb(0xef4444).into())}
        else if self.has_pending(){Some(rgb(0x22c55e).into())}
        else{None}
    }
}

/// Official `SessionTabContextMenuContent.tsx:110-115` reconnect disabled predicate.
pub fn is_session_reconnect_disabled(status: SessionStatus, reconnect_active: bool) -> bool {
    status == SessionStatus::Connecting || reconnect_active
}

/// Discriminates which official top-tab context menu variant to render (`shell-086`, `shell-087`,
/// `shell-114`, `shell-144`, `shell-147`).
#[derive(Debug, Clone, PartialEq)]
pub enum TopTabContextKind {
    Plugin,
    Editor {
        detached: bool,
        busy: bool,
        is_active: bool,
    },
    Session {
        is_active: bool,
    },
    FocusRow { session_id: String },
    Workspace { is_active: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopTabContextMenuState {
    pub focus: netcatty_ui::overlay::MenuFocus,
    pub anchor: Point<Pixels>,
    pub can_rename: bool,
    pub editor_detached: Option<bool>,
    pub kind: TopTabContextKind,
    pub tab_id: String,
    pub tab_index: usize,
    pub total_tabs: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HostMenuSurface {
    Card,
    VaultTree,
    TerminalTree,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HostContextMenuState {
    pub anchor:Point<Pixels>,
    pub pinned:bool,
    pub direct_protocols: Vec<HostProtocol>,
    pub system_protocols: Vec<HostProtocol>,
    pub can_sftp: bool,
    pub enter_connects: bool,
    pub can_copy_address: bool,
    pub surface: HostMenuSurface,
    pub host_id: String,
    pub protocol: String,
}

impl HostContextMenuState {
    pub fn plugin_context(&self) -> serde_json::Value {
        serde_json::json!({
            "netcatty.surface":"host/context",
            "host.id":self.host_id,
            "host.protocol":self.protocol,
        })
    }
}

/// Official `QuickConnectWizard` step (`components/QuickConnectWizard.tsx:68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickConnectStep {
    #[default]
    Protocol,
    Username,
    KnownHost,
    Auth,
}

/// Official `QuickConnectAuthMethod` (`domain/quickConnectHost.ts:12`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickConnectAuthMethod {
    #[default]
    Password,
    Key,
    Certificate,
}

/// Vault SSH key projection for `QuickConnectWizard` auth step (`QuickConnectWizard.tsx:645-698`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectKeyOption {
    pub certificate: bool,
    pub id: String,
    pub label: String,
    pub key_type: String,
}

/// Vault Identity preset projection for `QuickConnectWizard` (`QuickConnectWizard.tsx:145-184`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConnectIdentityOption {
    pub id: String,
    pub label: String,
    pub username: String,
    pub domain: Option<String>,
    pub auth_method: QuickConnectAuthMethod,
    pub key_id: Option<String>,
    pub has_password: bool,
}

/// Official 6 vertical protocols in exact order (`QuickConnectWizard.tsx:51-63`).
pub const QUICK_CONNECT_PROTOCOLS: &[(HostProtocol, &str, &str, u16)] = &[
    (HostProtocol::Ssh, "SSH", "ssh", 22),
    (HostProtocol::Rdp, "RDP", "rdp://", 3389),
    (HostProtocol::Vnc, "VNC", "vnc://", 5900),
    (HostProtocol::Mosh, "Mosh", "mosh", 22),
    (HostProtocol::Et, "Eternal Terminal", "et", 22),
    (HostProtocol::Telnet, "Telnet", "telnet", 23),
];

/// Official `getQuickConnectDefaultPort` (`domain/quickConnectHost.ts:14-21`).
pub const fn quick_connect_default_port(proto: HostProtocol) -> u16 {
    match proto {
        HostProtocol::Telnet => 23,
        HostProtocol::Rdp => 3389,
        HostProtocol::Vnc => 5900,
        _ => 22,
    }
}

/// Official `formatHostPort` (`domain/host.ts`): brackets bare IPv6 hostnames.
pub fn format_host_port(hostname: &str, port: u16) -> String {
    let trimmed = hostname.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

pub use netcatty_domain::remote_desktop::{format_vnc_display_number, parse_vnc_port_or_display};

/// Official `isQuickConnectIdentityUsable` (`domain/quickConnectHost.ts:23-42`).
pub fn is_quick_connect_identity_usable(
    identity: Option<&QuickConnectIdentityOption>,
    keys: &[QuickConnectKeyOption],
    protocol: HostProtocol,
) -> bool {
    let Some(id) = identity else {
        return false;
    };
    if protocol == HostProtocol::Telnet {
        return false;
    }
    if protocol == HostProtocol::Vnc {
        return id.auth_method == QuickConnectAuthMethod::Password && id.has_password;
    }
    if id.username.trim().is_empty() {
        return false;
    }
    if protocol == HostProtocol::Rdp {
        return id.auth_method == QuickConnectAuthMethod::Password && id.has_password;
    }
    if id.auth_method == QuickConnectAuthMethod::Password {
        return id.has_password;
    }
    id.key_id
        .as_deref()
        .is_some_and(|kid| keys.iter().any(|k| k.id == kid))
}

#[derive(Debug, Clone)]
pub struct QuickConnectState {
    pub open: bool,
    pub from_vault_search: bool,
    pub step: QuickConnectStep,
    pub target_hostname: String,
    pub target_username: String,
    pub target_domain: String,
    pub is_jump_server_login: bool,
    pub protocol: HostProtocol,
    pub port: u16,
    pub auth_method: QuickConnectAuthMethod,
    pub show_password: bool,
    pub vnc_username_open: bool,
    pub selected_key_id: Option<String>,
    pub selected_identity_id: Option<String>,
    pub identity_dropdown_open: bool,
    pub identity_search: Option<Entity<InputState>>,
    pub identity_active: isize,
    pub identity_searching: bool,
    pub identity_text: String,
    pub save_menu_open: bool,
    pub known_host_info: Option<(String, String)>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

impl Default for QuickConnectState {
    fn default() -> Self {
        Self {
            open: false,
            from_vault_search: false,
            step: QuickConnectStep::Protocol,
            target_hostname: String::new(),
            target_username: String::new(),
            target_domain: String::new(),
            is_jump_server_login: false,
            protocol: HostProtocol::Ssh,
            port: 22,
            auth_method: QuickConnectAuthMethod::Password,
            show_password: false,
            vnc_username_open: false,
            selected_key_id: None,
            selected_identity_id: None,
            identity_dropdown_open: false,
            identity_search: None,
            identity_active: -1,
            identity_searching: false,
            identity_text: String::new(),
            save_menu_open: false,
            known_host_info: None,
            warnings: Vec::new(),
            error: None,
        }
    }
}

impl QuickConnectState {
    /// Reset all wizard state strictly from an optional parsed target (`QuickConnectWizard.tsx:126-143`).
    pub fn reset_for_target(&mut self, target: Option<&QuickConnectTarget>, warnings: Vec<String>) {
        let proto = target
            .map(crate::chrome::vault::quick_connect_host_protocol)
            .unwrap_or(HostProtocol::Ssh);
        let default_port = quick_connect_default_port(proto);
        let port = target.and_then(|t| t.port).unwrap_or(default_port);
        self.open = true;
        self.from_vault_search = false;
        self.step = QuickConnectStep::Protocol;
        self.target_hostname = target.map(|t| t.hostname.clone()).unwrap_or_default();
        self.target_username = target.and_then(|t| t.username.clone()).unwrap_or_default();
        self.target_domain = target.and_then(|t| t.domain.clone()).unwrap_or_default();
        self.is_jump_server_login = target.is_some_and(|t| t.is_jump_server_login);
        self.protocol = proto;
        self.port = port;
        self.auth_method = QuickConnectAuthMethod::Password;
        self.show_password = false;
        self.vnc_username_open = target
            .and_then(|t| t.username.as_deref())
            .is_some_and(|u| !u.is_empty());
        self.selected_key_id = None;
        self.selected_identity_id = None;
        self.identity_dropdown_open = false;
        self.identity_search = None;
        self.identity_active = -1;
        self.identity_searching = false;
        self.identity_text.clear();
        self.save_menu_open = false;
        self.known_host_info = None;
        self.warnings = warnings;
        self.error = None;
    }

    /// Official `handleProtocolSelect` (`QuickConnectWizard.tsx:187-201`).
    pub fn select_protocol(
        &mut self,
        proto: HostProtocol,
        keys: &[QuickConnectKeyOption],
        identities: &[QuickConnectIdentityOption],
    ) {
        let prev_default = quick_connect_default_port(self.protocol);
        self.protocol = proto;
        if proto == HostProtocol::Telnet {
            // QuickConnectWizard.handleProtocolSelect clears preset credentials
            // but keeps a manually chosen key dormant under password auth.
            if self.selected_identity_id.is_some() {
                self.detach_identity();
            }
            self.auth_method = QuickConnectAuthMethod::Password;
        } else if matches!(proto, HostProtocol::Rdp | HostProtocol::Vnc) {
            self.auth_method = QuickConnectAuthMethod::Password;
            let sel = self
                .selected_identity_id
                .as_deref()
                .and_then(|id| identities.iter().find(|i| i.id == id));
            if sel.is_some() && !is_quick_connect_identity_usable(sel, keys, proto) {
                self.detach_identity();
            }
        }
        if self.port == prev_default {
            self.port = quick_connect_default_port(proto);
        }
        self.error = None;
    }

    pub fn detach_identity(&mut self) {
        self.selected_identity_id = None;
        self.auth_method = QuickConnectAuthMethod::Password;
        self.selected_key_id = None;
    }

    /// Official `canProceed` (`QuickConnectWizard.tsx:292-312`).
    pub fn can_proceed(
        &self,
        hostname_input: &str,
        username: &str,
        password: &str,
        keys: &[QuickConnectKeyOption],
        identities: &[QuickConnectIdentityOption],
    ) -> bool {
        let effective_host = if !hostname_input.trim().is_empty() {
            hostname_input.trim()
        } else {
            self.target_hostname.trim()
        };
        let selected_identity = self
            .selected_identity_id
            .as_deref()
            .and_then(|id| identities.iter().find(|i| i.id == id));
        let usable_identity =
            is_quick_connect_identity_usable(selected_identity, keys, self.protocol);
        match self.step {
            QuickConnectStep::Protocol => !effective_host.is_empty(),
            QuickConnectStep::Username => !username.trim().is_empty(),
            QuickConnectStep::KnownHost => true,
            QuickConnectStep::Auth => {
                if selected_identity.is_some() && self.protocol != HostProtocol::Telnet {
                    return usable_identity;
                }
                if self.protocol == HostProtocol::Vnc {
                    return true;
                }
                if self.protocol == HostProtocol::Rdp
                    || self.auth_method == QuickConnectAuthMethod::Password
                {
                    // Whitespace-only passwords are valid SSH secrets (issue #2036).
                    return !password.is_empty();
                }
                self.selected_key_id
                    .as_deref()
                    .is_some_and(|kid| keys.iter().any(|k| k.id == kid))
            }
        }
    }

    /// Official `handleContinue` (`QuickConnectWizard.tsx:218-243`).
    /// Returns `true` when ready to connect immediately; `false` when advancing step.
    pub fn step_continue(&mut self, usable_identity: bool) -> bool {
        self.save_menu_open = false;
        self.identity_dropdown_open = false;
        match self.step {
            QuickConnectStep::Protocol => {
                if usable_identity {
                    return true;
                }
                if self.protocol == HostProtocol::Vnc {
                    self.step = QuickConnectStep::Auth;
                } else {
                    self.step = QuickConnectStep::Username;
                }
                false
            }
            QuickConnectStep::Username | QuickConnectStep::KnownHost => {
                self.step = QuickConnectStep::Auth;
                false
            }
            QuickConnectStep::Auth => true,
        }
    }

    /// Official `handleBack` (`QuickConnectWizard.tsx:246-258`).
    pub fn step_back(&mut self) {
        self.save_menu_open = false;
        self.identity_dropdown_open = false;
        self.step = match self.step {
            QuickConnectStep::Protocol => QuickConnectStep::Protocol,
            QuickConnectStep::Username => QuickConnectStep::Protocol,
            QuickConnectStep::KnownHost => QuickConnectStep::Username,
            QuickConnectStep::Auth => {
                if self.protocol == HostProtocol::Vnc {
                    QuickConnectStep::Protocol
                } else {
                    QuickConnectStep::Username
                }
            }
        };
    }

    /// Handle Escape inside wizard: closes child dropdowns ONLY, NEVER closes wizard (`shell-238`).
    pub fn handle_escape_child_menus(&mut self) -> bool {
        if self.save_menu_open {
            self.save_menu_open = false;
            return true;
        }
        if self.identity_dropdown_open {
            self.identity_dropdown_open = false;
            return true;
        }
        false
    }
}

#[derive(Debug, Clone)]
pub(crate) struct QuickControlFocus {
    pub opacity: FocusHandle,
    pub slider: FocusHandle,
    pub presets: [FocusHandle; 3],
    pub themes: [FocusHandle; 3],
    pub mcp: FocusHandle,
}

impl QuickControlFocus {
    pub fn advance(&self, expanded: bool, mcp: bool, backwards: bool, w: &mut Window, cx: &mut App) {
        let mut order = vec![&self.opacity];
        if expanded {
            order.push(&self.slider);
            order.extend(&self.presets);
        }
        order.extend(&self.themes);
        if mcp {
            order.push(&self.mcp);
        }
        if backwards {
            order.reverse();
        }
        let next = order.iter().position(|h| h.is_focused(w)).map_or(0, |i| (i + 1) % order.len());
        order[next].focus(w, cx);
    }
}

#[derive(Debug, Clone)]
pub struct QuickControlsState {
    pub(crate) trigger_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pub(crate) focus: std::cell::OnceCell<QuickControlFocus>,
    pub(crate) previous_focus: Option<FocusHandle>,
    pub opacity_expanded: bool,
    pub external_mcp_enabled: bool,
    pub show_external_mcp_toggle: bool,
    pub opacity_dragging: bool,
    pub opacity_slider_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
}

impl Default for QuickControlsState {
    fn default() -> Self {
        Self {
            focus: Default::default(),
            previous_focus: None,
            trigger_bounds: Default::default(),
            opacity_expanded: false,
            external_mcp_enabled: false,
            show_external_mcp_toggle: true,
            opacity_dragging: false,
            opacity_slider_bounds: Arc::new(Mutex::new(None)),
        }
    }
}

impl QuickControlsState {
    pub(crate) fn handles(&self, cx: &mut App) -> &QuickControlFocus {
        self.focus.get_or_init(|| QuickControlFocus {
            opacity: cx.focus_handle().tab_stop(true),
            slider: cx.focus_handle().tab_stop(true),
            presets: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            themes: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            mcp: cx.focus_handle().tab_stop(true),
        })
    }

    pub fn open(&mut self, w: &mut Window, cx: &mut App) {
        self.previous_focus = w.focused(cx);
        self.handles(cx).opacity.focus(w, cx);
    }

    pub fn dismiss(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(previous) = self.previous_focus.take() {
            previous.focus(w, cx);
        }
        self.on_close();
    }

    /// Collapse the opacity accordion and clear active drag when popover closes
    /// (`TopTabsQuickControls.tsx:66-67`).
    pub fn on_close(&mut self) {
        self.focus.take();
        self.previous_focus = None;
        self.opacity_expanded = false;
        self.opacity_dragging = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusRowCommand {
    Copy, CopyToWindow, Duplicate, Detach, Rename, Reconnect, Close,
}

#[derive(Debug, Clone)]
pub enum OverlayAction {
    FocusRow { workspace_id: String, session_id: String, command: FocusRowCommand },
    CloseAll,
    DismissTabOverflow,
    QuickSwitcherPointerDown,
    // Quick Switcher
    OpenQuickSwitcher,
    NewWorkspace,
    QuickSwitcherSelectHost(String),
    QuickSwitcherPaneMagnify,
    QuickSwitcherPlugin(super::quick_switcher::PluginPaletteItem, bool),
    QuickSwitcherSelectTab(String),
    QuickSwitcherDirectConnect(String),
    QuickSwitcherOpenLocal,
    QuickSwitcherShell(netcatty_transport::LocalShellInfo),
    QuickSwitcherPointerMove(f32, f32),
    QuickSwitcherMoveSelection(isize),
    QuickSwitcherActivateSelected,
    QuickSwitcherActivateAlternate,
    // Quick Connect Wizard
    QuickConnectClose,
    QuickConnectDismissMenus,
    QuickConnectSetProtocol(HostProtocol),
    QuickConnectSetAuthMethod(QuickConnectAuthMethod),
    QuickConnectSelectKey(String),
    QuickConnectSetIdentityDropdown(bool),
    QuickConnectHighlightIdentity(isize),
    QuickConnectSelectIdentity(Option<String>),
    QuickConnectDetachIdentity,
    QuickConnectToggleShowPassword,
    QuickConnectToggleVncUsername,
    QuickConnectToggleSaveMenu,
    QuickConnectBack,
    QuickConnectContinue,
    QuickConnectConnect { save: bool },
    QuickConnectAddKey,
    // App Lock
    UnlockApp,
    SystemUnlockApp,
    AppLockUsePassword,
    AppLockPointerDown,
    AppLockLogoClick,
    AppLockCancelReset,
    AppLockConfirmReset,
    // Quit unfinished-transfers guard
    QuitTransfersConfirm,
    QuitTransfersCancel,
    // Quick Controls popover
    ToggleOpacityExpanded,
    SetOpacityPreset(f32),
    SetOpacityDragging(bool),
    ToggleExternalMcp,
    ExternalMcpApproveOnce(String),
    ExternalMcpAlwaysAllow(String),
    ExternalMcpDeny(String),
    SetThemeMode(ThemeModePreference),
    // Toast notifications
    DismissToast(String),
    ClickToast(String),
    // Transfer Center popover
    TransferBucket(super::super::sftp::global_center::Bucket),
    ToggleTransferChildren(String),
    ToggleBackgroundTransfers,
    CopyTransferPath(String),
    DismissTransfer(String),
    OpenTransferTarget(String),
    TransferCommand(super::super::sftp::global_center::Command, Option<String>),
    TransferConflict(super::super::sftp::state::SftpAction),
    ClearTransferHistory,
    OpenSftpView,
    // Cloud Sync popover (`SyncStatusButton.tsx`)
    SyncNow,
    StopSync,
    OpenSyncSettings,
    // TopTab context menu / overflow menu
    TabRename(String),
    TabCopy(String),
    TabCopyToNewWindow(String),
    TabConvertToWorkspace(String),
    TabMoveToNewWindow(String),
    TabDuplicateSession(String),
    TabEditHost(String),
    TabReconnect(String),
    TabAddSessionToWorkspace(String),
    TabDetachSession {
        tab_id: String,
        session_id: String,
    },
    EditorWindow(String),
    ReloadEditor(String),
    TabClose(String),
    TabCloseOthers(String),
    TabCloseLeft(String),
    TabCloseRight(String),
    TabCloseAll(String),
    // Host context menu
    HostConnect(String),
    HostCopyAddress(String),
    HostRename(String),
    HostCopyCredentials(String),
    HostEdit(String),
    HostDuplicate(String),
    HostTogglePin(String),
    HostOpenSftp(String),
    HostOpenBrowser(String),
    HostDesktop(String,HostProtocol),
    HostSystemDesktop(String,HostProtocol),
    HostPluginCommand {
        id: String,
        protocol: String,
        command: Box<netcatty_transport::plugin_host::HostCommandContribution>,
        alternate: bool,
    },
    HostDelete(String),
}

