use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDesktopCanvasKind {
    Framebuffer,
    ConnectingOverlay,
    DisconnectedOverlay,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RemoteDesktopCanvasSpec {
    pub kind: RemoteDesktopCanvasKind,
    pub framebuffer_bg_hex: u32,
    pub has_protocol_hero: bool,
    pub max_overlay_icon_px: f32,
}

pub const fn remote_desktop_canvas_spec(status: SessionStatus) -> RemoteDesktopCanvasSpec {
    match status {
        SessionStatus::Connected => RemoteDesktopCanvasSpec {
            kind: RemoteDesktopCanvasKind::Framebuffer,
            framebuffer_bg_hex: REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX,
            has_protocol_hero: false,
            max_overlay_icon_px: 0.0,
        },
        SessionStatus::Connecting => RemoteDesktopCanvasSpec {
            kind: RemoteDesktopCanvasKind::ConnectingOverlay,
            framebuffer_bg_hex: REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX,
            has_protocol_hero: false,
            max_overlay_icon_px: REMOTE_DESKTOP_OVERLAY_ICON_PX,
        },
        SessionStatus::Disconnected => RemoteDesktopCanvasSpec {
            kind: RemoteDesktopCanvasKind::DisconnectedOverlay,
            framebuffer_bg_hex: REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX,
            has_protocol_hero: false,
            max_overlay_icon_px: REMOTE_DESKTOP_OVERLAY_ICON_PX,
        },
    }
}

/// Official `RemoteDesktopToolbar.tsx:415-421` responsive density tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarBarDensity {
    Wide,
    Compact,
    Narrow,
}

pub fn resolve_bar_density(width: f32) -> ToolbarBarDensity {
    if width < 540.0 {
        ToolbarBarDensity::Narrow
    } else if width < 820.0 {
        ToolbarBarDensity::Compact
    } else {
        ToolbarBarDensity::Wide
    }
}

/// Visual quality / compression tier selectable from the VNC Quality popover (5 official tiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteDesktopQuality {
    #[default]
    Auto,
    High,
    Medium,
    Low,
    Lossless,
}

impl RemoteDesktopQuality {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::High,
        Self::Medium,
        Self::Low,
        Self::Lossless,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low (Bandwidth)",
            Self::Lossless => "Lossless",
        }
    }

    pub const fn badge(self) -> Option<&'static str> {
        match self {
            Self::Auto => Some("Balanced"),
            Self::High => Some("Sharp"),
            Self::Medium => None,
            Self::Low => Some("Fast"),
            Self::Lossless => Some("Raw"),
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Auto => "Use saved host quality and compression",
            Self::High => "Sharp high-detail encoding",
            Self::Medium => "Balanced bandwidth & clarity",
            Self::Low => "Low bandwidth / high compression",
            Self::Lossless => "Lossless / raw pixel fidelity",
        }
    }

    /// RemoteDesktopBridge.buildVncEncodings, preserving the host values for Auto.
    pub const fn vnc_encoding_params(self) -> netcatty_transport::types::VncEncoding {
        use netcatty_transport::types::VncEncoding::{Host, Tight};
        match self {
            Self::Auto => Host,
            Self::High => Tight { jpeg: Some(9), compression: 2 },
            Self::Medium => Tight { jpeg: Some(6), compression: 5 },
            Self::Low => Tight { jpeg: Some(3), compression: 7 },
            Self::Lossless => Tight { jpeg: None, compression: 6 },
        }
    }
}

/// Back-compatible enum kept for existing callers/tests; UI Send Keys popover uses
/// the full 18-chord `vnc_keymap::RemoteDesktopSpecialKeyId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDesktopSpecialKey {
    CtrlAltDel,
    WinKey,
    PrintScreen,
    AltTab,
    AltF4,
    CtrlShiftEsc,
}

impl RemoteDesktopSpecialKey {
    pub const ALL: [Self; 6] = [
        Self::CtrlAltDel,
        Self::WinKey,
        Self::PrintScreen,
        Self::AltTab,
        Self::AltF4,
        Self::CtrlShiftEsc,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::CtrlAltDel => "Ctrl+Alt+Del",
            Self::WinKey => "Win / Super",
            Self::PrintScreen => "PrintScreen",
            Self::AltTab => "Alt+Tab",
            Self::AltF4 => "Alt+F4",
            Self::CtrlShiftEsc => "Ctrl+Shift+Esc",
        }
    }

    pub const fn shortcut_hint(self) -> &'static str {
        match self {
            Self::CtrlAltDel => "SAS",
            Self::WinKey => "Super_L",
            Self::PrintScreen => "Print",
            Self::AltTab => "Switch",
            Self::AltF4 => "Close",
            Self::CtrlShiftEsc => "Task Mgr",
        }
    }
}

/// Return the ordered `(keysym, pressed)` X11 event sequence for a special key combo.
pub fn special_key_sequence(key: RemoteDesktopSpecialKey) -> Vec<(u32, bool)> {
    use vnc_keymap::RemoteDesktopSpecialKeyId as Id;
    match key {
        RemoteDesktopSpecialKey::CtrlAltDel => Vec::new(),
        RemoteDesktopSpecialKey::WinKey => vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(Id::Win)),
        RemoteDesktopSpecialKey::PrintScreen => vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(Id::PrintScreen)),
        RemoteDesktopSpecialKey::AltTab => vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(Id::AltTab)),
        RemoteDesktopSpecialKey::AltF4 => vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(Id::AltF4)),
        RemoteDesktopSpecialKey::CtrlShiftEsc => vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(Id::CtrlShiftEsc)),
    }
}

pub fn scaling_mode_label(mode: ScalingMode) -> &'static str {
    match mode {
        ScalingMode::Fit => "Fit to Pane",
        ScalingMode::ActualSize => "1:1 Actual",
        ScalingMode::Stretch => "Stretch",
        ScalingMode::DynamicResize => "Dynamic Resize",
    }
}

pub fn scaling_mode_description(mode: ScalingMode) -> &'static str {
    match mode {
        ScalingMode::Fit => "Preserve aspect ratio inside pane",
        ScalingMode::ActualSize => "Native 1:1 framebuffer pixels",
        ScalingMode::Stretch => "Fill entire pane viewport",
        ScalingMode::DynamicResize => "Resize remote desktop to pane",
    }
}

// ============================================================================
// Session UI State
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum RemoteDesktopToolbarPopover {
    Options,
    SpecialKeys,
    Display,
    Clipboard,
    SharedFolders,
    Audio,
    Telemetry,
    Screenshot,
    AskAi,
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionIntent {
    Active,
    Idle,
}

mod keyboard;
pub(crate) use keyboard::*;
#[derive(Clone)]
pub(super) struct RemoteDesktopSessionUi {
    pub(super) overflow: overflow::OverflowState,
    pub(super) triggers: Rc<std::cell::RefCell<HashMap<RemoteDesktopToolbarPopover, Bounds<Pixels>>>>,
    pub(super) scaling_mode: ScalingMode,
    pub(super) quality: RemoteDesktopQuality,
    pub(super) grab: KeyboardGrab,
    pub(super) last_pointer: Option<(u16, u16)>,
    pub(super) owner: Option<gpui_kit::WindowId>,
    is_rdp: bool,
    pub(super) view_only: bool,
    pub(super) map_cmd_to_ctrl: bool,
    pub(super) high_dpi: bool,
    pub(super) remote_cursor: Option<Arc<crate::runtime::rdp_vnc_runtime::DesktopCursor>>,
    pub(super) show_remote_cursor: bool,
    pub(super) clipboard_sync: bool,
    pub(super) clipboard_files_enabled: bool,
    pub(super) audio_enabled: bool,
    pub(super) audio_muted: bool,
    pub(super) audio_volume: f32,
    pub(super) multi_monitor_mode: RdpMultiMonitorMode,
    pub(super) monitor_count: usize,
    pub(super) monitors: Vec<MonitorLayoutSpec>,
    pub(super) layout_selected: bool,
    pub(super) requested_monitors: Rc<std::cell::RefCell<Vec<MonitorLayoutSpec>>>,
    pub(super) active_monitor_index: ActiveMonitorSelection,
    pub(super) fixed_resolution: Option<(u16, u16)>,
    pub(super) in_popup: bool,
    pub(super) is_fullscreen: bool,
    pub(super) fullscreen_pinned: bool,
    pub(super) reveal: fullscreen::Reveal,
    pub(super) fullscreen_hover_reveal: bool,
    pub(super) tunneled: bool,
    pub(super) encrypted: bool,
    pub(super) rdp_security: Option<&'static str>,
    pub(super) supports_dynamic_resize: bool,
    pub(super) supports_xvp: bool,
    pub(super) show_remote_app_notice: bool,
    pub(super) stage_message: String,
    pub(super) open_popover: Option<RemoteDesktopToolbarPopover>,
    // Auth dialog
    pub(super) auth_dialog_open: bool,
    pub(super) auth_username: String,
    pub(super) auth_domain: String,
    pub(super) auth_error: Option<String>,
    pub(super) show_vnc_username: bool,
    pub(super) connection_intent: ConnectionIntent,
    pub(super) last_submitted_user: Option<String>,
    // Cert dialog feedback & auto-accept dedup (`rdplug-017`)
    pub(super) cert_copied: bool,
    pub(super) last_auto_accepted_cert_fp: Option<String>,
    pub(super) ignore_cert_errors: bool,
    // Recording elapsed
    pub(super) recording_started_at: Option<Instant>,
    // Clipboard files & transfer pill
    pub(super) remote_clipboard_files: Vec<RemoteDesktopClipboardFileOffer>,
    pub(super) clipboard_transfer: Option<RemoteDesktopClipboardTransferState>,
    pub(super) clipboard_guard: netcatty_transport::remote_desktop::RdpClipboardGuardState,
    // AI / Snip / Audit
    pub(super) snip_open: bool,
    pub(super) snip_drag_start: Option<(f32, f32)>,
    pub(super) snip_drag_current: Option<(f32, f32)>,
    pub(super) audit_dialog_open: bool,
    pub(super) audit_scope_all: bool,
    pub(super) audit_outcome_filter: AuditOutcomeFilter,
    pub(super) audit_copied: Option<std::time::Instant>,
    // GPUI focus handles (`rdplug-032`/`049`/`061`/`081`/`092`/`094`/`096`)
    pub(super) pane_focus: Option<FocusHandle>,
    pub(super) canvas_focus: Option<FocusHandle>,
    pub(super) dialog_focus: Option<FocusHandle>,
    // Input tracking
    pub(super) pressed_keys: HashSet<u32>,
    pub(super) synced_locks: Option<(bool, bool, bool)>,
    vnc_keydowns: HashMap<String, u32>,
    pub(super) buttons_mask: Rc<Cell<u8>>,
    pub(super) wheel_accum_y: Rc<Cell<f32>>,
    pub(super) wheel_accum_x: Rc<Cell<f32>>,
    pub(super) last_alt_right_tap: Option<Instant>,
    pub(super) initial_display: Rc<Cell<Option<async_channel::Sender<(u16, u16, u32)>>>>,
    pub(super) canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) last_layout_request: Rc<Cell<Option<(u16,u16)>>>,
    pub(super) pending_vnc_resize: Rc<Cell<Option<Instant>>>,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(super) folder_history: Option<Rc<folder_history::History>>,
    pub(super) endpoint: Option<(String,u16)>,
}

impl RemoteDesktopSessionUi {
    pub(super) fn for_protocol(
        protocol: HostProtocol,
        default_username: &str,
        default_domain: Option<&str>,
    ) -> Self {
        let is_rdp = protocol == HostProtocol::Rdp;
        let (user, dom) = if is_rdp {
            split_windows_user_domain(default_username, default_domain)
        } else {
            (default_username.trim().to_string(), String::new())
        };
        Self {
            triggers: Default::default(),
            overflow: Default::default(),
            scaling_mode: if is_rdp {
                ScalingMode::DynamicResize
            } else {
                ScalingMode::Fit
            },
            quality: RemoteDesktopQuality::Auto,
            grab: KeyboardGrab::Local,
            last_pointer: None,
            owner: None,
            is_rdp,
            view_only: false,
            map_cmd_to_ctrl: cfg!(target_os = "macos"),
            high_dpi: true,
            remote_cursor: None,
            show_remote_cursor: true,
            clipboard_sync: true,
            clipboard_files_enabled: is_rdp,
            audio_enabled: is_rdp,
            audio_muted: false,
            audio_volume: 1.0,
            multi_monitor_mode: RdpMultiMonitorMode::Single,
            monitor_count: 1,
            monitors: Vec::new(),
            layout_selected: false,
            requested_monitors: Default::default(),
            active_monitor_index: ActiveMonitorSelection::All,
            fixed_resolution: None,
            in_popup: false,
            is_fullscreen: false,
            fullscreen_pinned: false,
            reveal: Default::default(),
            fullscreen_hover_reveal: false,
            tunneled: false,
            encrypted: false,
            rdp_security: None,
            supports_dynamic_resize: false,
            supports_xvp: false,
            show_remote_app_notice: false,
            stage_message: "Initializing connection...".to_string(),
            open_popover: None,
            auth_dialog_open: false,
            auth_username: user.clone(),
            auth_domain: dom,
            auth_error: None,
            show_vnc_username: !is_rdp && !user.is_empty(),
            connection_intent: ConnectionIntent::Active,
            last_submitted_user: None,
            cert_copied: false,
            last_auto_accepted_cert_fp: None,
            ignore_cert_errors: false,
            recording_started_at: None,
            remote_clipboard_files: Vec::new(),
            clipboard_transfer: None,
            clipboard_guard: Default::default(),
            snip_open: false,
            snip_drag_start: None,
            snip_drag_current: None,
            audit_dialog_open: false,
            audit_scope_all: false,
            audit_outcome_filter: AuditOutcomeFilter::All,
            audit_copied: None,
            pane_focus: None,
            canvas_focus: None,
            dialog_focus: None,
            pressed_keys: HashSet::new(),
            synced_locks: None,
            vnc_keydowns: HashMap::new(),
            buttons_mask: Rc::new(Cell::new(0)),
            wheel_accum_y: Rc::new(Cell::new(0.0)),
            wheel_accum_x: Rc::new(Cell::new(0.0)),
            last_alt_right_tap: None,
            initial_display: Default::default(),
            canvas_bounds: Rc::new(Cell::new(Bounds::default())),
            pending_vnc_resize: Default::default(),
            last_layout_request: Rc::new(Cell::new(None)),
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            folder_history: None,
            endpoint: None,
        }
    }

    pub(super) fn toggle_popover(&mut self, target: RemoteDesktopToolbarPopover) {
        if matches!(target, RemoteDesktopToolbarPopover::SharedFolders | RemoteDesktopToolbarPopover::Overflow | RemoteDesktopToolbarPopover::SpecialKeys | RemoteDesktopToolbarPopover::Display) {
            self.overflow.scroll = ScrollHandle::new();
        }
        self.open_popover = if self.open_popover == Some(target) {
            None
        } else {
            Some(target)
        };
    }

    fn publish_settings(&self, session_id: &str) {
        publish_live_settings(
            session_id,
            RemoteDesktopLiveSettings {
                scaling_mode: self.scaling_mode,
                quality: self.quality,
                clipboard_sync: self.clipboard_sync,
                clipboard_files_enabled: self.clipboard_files_enabled,
                view_only: self.view_only,
                show_remote_cursor: self.show_remote_cursor,
                map_cmd_to_ctrl: self.map_cmd_to_ctrl,
                high_dpi: self.high_dpi,
                multi_monitor_mode: self.multi_monitor_mode,
                active_monitor_index: self.active_monitor_index,
                audio_muted: self.audio_muted,
                audio_volume: self.audio_volume,
                ignore_cert_errors: self.ignore_cert_errors,
            },
        );
    }

    /// Release keyboard grab whenever session is disconnected, hidden, or view-only (`RemoteDesktopPane.test.ts`).
    pub(super) fn should_release_keyboard_grab(&self, status: SessionStatus, is_visible: bool, is_focused: bool) -> bool {
        self.grab.desired() && (!is_visible || !is_focused || status != SessionStatus::Connected || self.view_only)
    }

    /// Number of staged/in-flight local upload files whose CLIPRDR offer must not be
    /// overwritten by automatic local clipboard pushes (`10e2-045`).
    pub(super) fn staged_local_file_count(&self) -> usize {
        self.clipboard_transfer
            .as_ref()
            .filter(|t| {
                t.direction_upload
                    && matches!(
                        t.phase,
                        ClipboardTransferPhase::Staged | ClipboardTransferPhase::Transferring
                    )
            })
            .map(|t| t.file_count.max(1))
            .unwrap_or(0)
    }

    /// Gate local clipboard push against `view_only`, `clipboard_sync`, and staged local files (`10e2-045`).
    pub(super) fn should_push_local_clipboard(&self, force: bool) -> bool {
        netcatty_transport::remote_desktop::should_push_local_clipboard_to_rdp(
            self.clipboard_sync,
            self.view_only,
            force,
            self.staged_local_file_count(),
        )
    }

    /// Gate and select local clipboard data with FNV-1a PNG + text echo suppression (`10e2-044`, `10e2-046`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn select_clipboard_push<'a>(
        &mut self,
        text: Option<&str>,
        png_bytes: Option<&'a [u8]>,
        force: bool,
    ) -> Option<netcatty_transport::remote_desktop::SelectedRdpClipboardData<'a>> {
        if !self.should_push_local_clipboard(force) {
            return None;
        }
        let selected = netcatty_transport::remote_desktop::select_rdp_clipboard_data(
            text,
            png_bytes,
            &self.clipboard_guard,
            force,
        );
        if selected.is_empty() {
            return None;
        }
        self.clipboard_guard = netcatty_transport::remote_desktop::RdpClipboardGuardState {
            last_text: selected.text.clone().unwrap_or_default(),
            last_png_fingerprint: selected.png_fingerprint.clone(),
        };
        Some(selected)
    }
}

#[derive(Default)]
pub(super) struct RemoteDesktopUiGlobal {
    pub(super) sessions: HashMap<String, RemoteDesktopSessionUi>,
}

impl Global for RemoteDesktopUiGlobal {}

pub fn close_session_state(session_id: &str, owner: WindowId, cx: &mut App) {
    clear_runtime_credentials(session_id);
    clear_pending_cert_details(session_id);
    clear_remote_desktop_telemetry(session_id);
    live_settings_store().write().remove(session_id);
    if let Some(store) = shared_and_ai::AI_CONTROL_STORE.get() {
        store.write().remove(session_id);
    }
    if let Some(store) = types::IGNORE_CERT_ERRORS_STORE.get() {
        store.write().remove(session_id);
    }
    if let Some(queue) = types::PENDING_XVP_ACTIONS.get() {
        queue.write().retain(|(id, _)| id != session_id);
    }
    if cx.has_global::<RemoteDesktopUiGlobal>()
        && cx.global_mut::<RemoteDesktopUiGlobal>().sessions.remove(session_id).is_some()
    {
        UiInputRegistry::remove_inputs(owner, [
            format!("rd.auth.{session_id}.username"),
            format!("rd.auth.{session_id}.domain"),
            format!("rd.auth.{session_id}.password"),
            format!("rd.custom_w.{session_id}"),
            format!("rd.custom_h.{session_id}"),
            format!("rd.audit.search.{session_id}"),
        ], cx);
    }
}

pub(crate) fn prompt_credentials(id: &str, error: Option<String>, cx: &mut App) {
    mutate_session_ui(id, cx, |s| {
        s.auth_error = error;
        s.connection_intent = ConnectionIntent::Idle;
        s.auth_dialog_open = true;
        s.show_vnc_username = !s.auth_username.is_empty();
    });
}

/// Only an explicit reconnect may resume a cancelled sign-in.
pub(crate) fn prepare_reconnect(id: &str, cx: &mut App) {
    mutate_session_ui(id, cx, |s| {
        s.grab = KeyboardGrab::Local;
        s.synced_locks = None;
        s.connection_intent = ConnectionIntent::Active;
        s.auth_error = None;
    });
}

pub fn initialize_host_settings(
    session_id: &str, protocol: HostProtocol, user: &str, domain: Option<&str>,
    host: Option<&netcatty_domain::models::Host>, endpoint:(&str,u16), tunnel: bool, needs_credentials:bool, cx: &mut App,
) {
    if let Some(existing) = cx.try_global::<RemoteDesktopUiGlobal>().and_then(|g| g.sessions.get(session_id)) {
        // Preserve scaling and other session overrides when retrying without credentials.
        if needs_credentials && existing.connection_intent == ConnectionIntent::Active {
            prompt_credentials(session_id, None, cx);
        }
        return;
    }
    ensure_session_ui(session_id,protocol,user,domain,cx);
    use netcatty_domain::models::{RdpResolutionMode as R, VncScalingMode as V};
    mutate_session_ui(session_id,cx,|s|{
        s.tunneled=tunnel;
        s.endpoint=Some((endpoint.0.to_owned(),endpoint.1));
        if needs_credentials {s.auth_dialog_open=true;s.connection_intent=ConnectionIntent::Idle;}
        if protocol==HostProtocol::Rdp {
            if let Some(r)=host.and_then(|h|h.rdp_config.as_ref()){
                s.scaling_mode=match r.resolution_mode.unwrap_or(R::Dynamic){R::Dynamic=>ScalingMode::DynamicResize,R::Fit=>ScalingMode::Fit,R::Fixed=>ScalingMode::ActualSize};
                s.fixed_resolution=r.width.zip(r.height).map(|(w,h)|(w.clamp(200,8192) as u16,h.clamp(200,8192) as u16));
                s.ignore_cert_errors=r.ignore_cert_errors.unwrap_or(false);
                s.show_remote_app_notice = r.remote_application_mode == Some(true);
                use netcatty_domain::models::RdpMultiMonitorMode as Saved;
                s.multi_monitor_mode = match r.multi_monitor_mode {
                    Some(Saved::Dual) => RdpMultiMonitorMode::Dual,
                    Some(Saved::AllLocal) => RdpMultiMonitorMode::AllLocal,
                    _ => RdpMultiMonitorMode::Single,
                };
                s.layout_selected = s.multi_monitor_mode != RdpMultiMonitorMode::Single;
                s.clipboard_sync=r.clipboard_sync.unwrap_or(true);
                s.clipboard_files_enabled=r.clipboard_files_enabled.unwrap_or(true);
                s.audio_enabled=r.audio_enabled.unwrap_or(true);
            }
        } else if let Some(v)=host.and_then(|h|h.vnc_config.as_ref()){
            s.scaling_mode=match v.scaling_mode.unwrap_or(V::Fit){V::Dynamic=>ScalingMode::DynamicResize,V::Fit=>ScalingMode::Fit,V::Actual=>ScalingMode::ActualSize,V::Stretch=>ScalingMode::Stretch};
            s.view_only=v.view_only.unwrap_or(false);
            s.clipboard_sync=v.clipboard_sync.unwrap_or(true);
            s.show_remote_cursor=v.show_remote_cursor.unwrap_or(true);
        }
    });
}

// Register before spawning the connection so the very first canvas layout
// can supply the window's actual DPR, including in detached windows.
pub(crate) fn initial_rdp_display(id: &str, cx: &App) -> async_channel::Receiver<(u16, u16, u32)> {
    let (tx, rx) = async_channel::bounded(1);
    if let Some(session) = cx.try_global::<RemoteDesktopUiGlobal>().and_then(|g| g.sessions.get(id)) {
        session.initial_display.set(Some(tx));
    }
    rx
}

pub(super) fn ensure_session_ui(
    session_id: &str,
    protocol: HostProtocol,
    default_username: &str,
    default_domain: Option<&str>,
    cx: &mut App,
) -> RemoteDesktopSessionUi {
    if cx.try_global::<RemoteDesktopUiGlobal>().is_none() {
        cx.set_global(RemoteDesktopUiGlobal::default());
    }
    let needs_handles = cx
        .global::<RemoteDesktopUiGlobal>()
        .sessions
        .get(session_id)
        .is_none_or(|s| s.pane_focus.is_none() || s.canvas_focus.is_none() || s.dialog_focus.is_none());
    let created_handles = if needs_handles {
        Some((cx.focus_handle(), cx.focus_handle(), cx.focus_handle()))
    } else {
        None
    };
    let global = cx.global_mut::<RemoteDesktopUiGlobal>();
    let entry = global
        .sessions
        .entry(session_id.to_string())
        .or_insert_with(|| {
            RemoteDesktopSessionUi::for_protocol(protocol, default_username, default_domain)
        });
    if let Some((pf, cf, df)) = created_handles {
        if entry.pane_focus.is_none() {
            entry.pane_focus = Some(pf);
        }
        if entry.canvas_focus.is_none() {
            entry.canvas_focus = Some(cf);
        }
        if entry.dialog_focus.is_none() {
            entry.dialog_focus = Some(df);
        }
    }
    entry.clone()
}

pub(crate) fn leave_canvas_for_chat(session_id:&str,cx:&mut App)->Vec<RemoteDesktopAction>{
    let mut pressed=Vec::new();
    mutate_session_ui(session_id,cx,|s|{
        pressed=s.release_inputs(false).actions();
        s.grab=KeyboardGrab::Local;s.is_fullscreen=false;s.open_popover=None;
    });
    pressed
}

pub(super) fn mutate_session_ui(
    session_id: &str,
    cx: &mut App,
    f: impl FnOnce(&mut RemoteDesktopSessionUi),
) {
    if cx.has_global::<RemoteDesktopUiGlobal>() {
        if let Some(state) = cx
            .global_mut::<RemoteDesktopUiGlobal>()
            .sessions
            .get_mut(session_id)
        {
            f(state);
            state.publish_settings(session_id);
        }
    }
}

pub(crate) fn keyboard_grab_active(session_id: &str, cx: &App) -> bool {
    cx.try_global::<RemoteDesktopUiGlobal>()
        .and_then(|g| g.sessions.get(session_id))
        .is_some_and(|s| s.grab.active())
}

pub(crate) fn toolbar_popover_open(session_id: &str, cx: &App) -> bool {
    cx.try_global::<RemoteDesktopUiGlobal>()
        .and_then(|g| g.sessions.get(session_id))
        .is_some_and(|s| s.open_popover.is_some())
}

pub(crate) fn remote_key_held(session_id: &str, keysym: u32, cx: &App) -> bool {
    cx.try_global::<RemoteDesktopUiGlobal>()
        .and_then(|g| g.sessions.get(session_id))
        .is_some_and(|s| s.pressed_keys.contains(&keysym))
}

pub(crate) fn desktop_canvas_focus(id:&str,cx:&App)->Option<FocusHandle> {
    cx.try_global::<RemoteDesktopUiGlobal>()?.sessions.get(id)?.canvas_focus.clone()
}

pub(crate) fn remote_pane_has_focus(session_id: &str, window: &Window, cx: &App) -> bool {
    cx.try_global::<RemoteDesktopUiGlobal>()
        .and_then(|g| g.sessions.get(session_id))
        .is_some_and(|s| {
            s.pane_focus.as_ref().is_some_and(|f| f.is_focused(window))
                || s.canvas_focus.as_ref().is_some_and(|f| f.is_focused(window))
        })
}

/// Release every held key and mouse button for `session_id` (e.g. blur, disconnect, view-only, preemption).
pub fn release_all_inputs<V: 'static>(
    session_id: &str,
    view: &mut V,
    window: &mut Window,
    cx: &mut Context<V>,
    on_action: &impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>),
) {
    let Some(state) = cx.try_global::<RemoteDesktopUiGlobal>()
        .and_then(|g| g.sessions.get(session_id)) else { return };
    if state.pressed_keys.is_empty() && state.buttons_mask.get() == 0 { return; }
    let releases = cx.global_mut::<RemoteDesktopUiGlobal>().sessions
        .get_mut(session_id).unwrap().drain_inputs();
    for action in releases.actions() {
        on_action(view, action, window, cx);
    }
}

/// Pure coordinate helper converting a GPUI window pointer position and painted canvas
/// bounds into exact VNC/RDP framebuffer pixel coordinates via `map_viewport_to_framebuffer`.
pub fn map_pointer_to_remote_framebuffer(
    pointer_x: f32,
    pointer_y: f32,
    bounds_origin_x: f32,
    bounds_origin_y: f32,
    bounds_width: f32,
    bounds_height: f32,
    fb_w: u16,
    fb_h: u16,
    mode: ScalingMode,
) -> Option<(u16, u16)> {
    let local_x = pointer_x - bounds_origin_x;
    let local_y = pointer_y - bounds_origin_y;
    map_viewport_to_framebuffer(
        bounds_width,
        bounds_height,
        fb_w,
        fb_h,
        mode,
        local_x,
        local_y,
    )
}

/// Decide if a macOS `Cmd+<key>` chord should stay local to Netcatty rather than be
/// remapped to `Ctrl+<key>` when Keyboard Grab is inactive (`RdpCanvasView.tsx` / `VncCanvasView.tsx`).
pub fn is_local_macos_app_shortcut(key: &str, keys_grabbed: bool) -> bool {
    if keys_grabbed {
        return false;
    }
    matches!(
        key.to_ascii_lowercase().as_str(),
        "w" | "q" | "t" | "n" | "," | "k"
    )
}

/// Resolve an incoming GPUI keystroke to the wire code (`u32`) for RDP (PS/2 Set 1 scancode
/// or Unicode char) or VNC (X11 keysym), respecting `map_cmd_to_ctrl`.
pub fn resolve_keystroke_wire_code(
    protocol: HostProtocol,
    key: &str,
    key_char: Option<&str>,
    shift: bool,
    platform_cmd: bool,
    map_cmd_to_ctrl: bool,
    keys_grabbed: bool,
) -> Option<u32> {
    if platform_cmd && is_local_macos_app_shortcut(key, keys_grabbed) {
        return None;
    }
    let remapped_key = if map_cmd_to_ctrl
        && matches!(
            key.to_ascii_lowercase().as_str(),
            "meta" | "super" | "cmd" | "command"
        ) {
        "control"
    } else {
        key
    };
    if protocol == HostProtocol::Rdp {
        if let Some(sc) = rdp_scancode::gpui_key_to_rdp_scancode(remapped_key) {
            return Some(u32::from(sc));
        }
        if let Some(kc) = key_char {
            if let Some(ch) = kc.chars().next() {
                return Some(0x0100_0000 | u32::from(ch));
            }
        }
        None
    } else {
        vnc_keymap::gpui_keystroke_to_vnc_keysym(remapped_key, key_char, shift)
    }
}

/// Emit `Type Clipboard as Keystrokes` sequence for either VNC (X11 keysyms) or RDP.
pub(super) fn emit_type_text_as_keystrokes<V: 'static>(
    protocol: HostProtocol,
    text: &str,
    view: &mut V,
    window: &mut Window,
    cx: &mut Context<V>,
    on_action: &impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>),
) {
    if protocol == HostProtocol::Rdp {
        for ch in text.replace("\r\n", "\n").chars() {
            let code = 0x0100_0000 | u32::from(ch);
            on_action(
                view,
                RemoteDesktopAction::KeyPress {
                    keysym: code,
                    pressed: true,
                },
                window,
                cx,
            );
            on_action(
                view,
                RemoteDesktopAction::KeyPress {
                    keysym: code,
                    pressed: false,
                },
                window,
                cx,
            );
        }
    } else {
        for sym in vnc_keymap::text_to_vnc_keysym_sequence(text) {
            on_action(
                view,
                RemoteDesktopAction::KeyPress {
                    keysym: sym,
                    pressed: true,
                },
                window,
                cx,
            );
            on_action(
                view,
                RemoteDesktopAction::KeyPress {
                    keysym: sym,
                    pressed: false,
                },
                window,
                cx,
            );
        }
    }
}

/// Emit any of the 18 official special key chords.
pub(super) fn emit_special_key_id<V: 'static>(
    protocol: HostProtocol,
    id: vnc_keymap::RemoteDesktopSpecialKeyId,
    view: &mut V,
    window: &mut Window,
    cx: &mut Context<V>,
    on_action: &impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>),
) {
    if id == vnc_keymap::RemoteDesktopSpecialKeyId::CtrlAltDel {
        on_action(view, RemoteDesktopAction::SendCtrlAltDel, window, cx);
        return;
    }
    if protocol == HostProtocol::Rdp {
        let chord: Vec<u32> = rdp_scancode::rdp_special_chord(id)
            .iter()
            .map(|&s| u32::from(s))
            .collect();
        for (keysym, pressed) in vnc_keymap::chord_to_key_events(&chord) {
            on_action(
                view,
                RemoteDesktopAction::KeyPress { keysym, pressed },
                window,
                cx,
            );
        }
    } else {
        for (keysym, pressed) in
            vnc_keymap::chord_to_key_events(vnc_keymap::vnc_special_chord(id))
        {
            on_action(
                view,
                RemoteDesktopAction::KeyPress { keysym, pressed },
                window,
                cx,
            );
        }
    }
}

// ============================================================================
// Main Pane Renderer (`RemoteDesktopPane.tsx`)
// ============================================================================
