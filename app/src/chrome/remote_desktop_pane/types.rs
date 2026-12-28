use super::*;

/// Live interactive actions emitted by `RemoteDesktopPane` (toolbar, canvas input, TLS prompt).
/// Existing variants are kept source-compatible with `shell.rs` during Wave 0;
/// additional runtime state (typed credentials, quality, AI/snip/shared folders,
/// telemetry, system-client payload) is exposed through the typed stores below.
#[derive(Debug, Clone)]
pub enum RemoteDesktopAction {
    PopOut(String),
    OpenAiChat(String),
    AttachScreenToAi { session_id: String, crop: Option<SnipPixels> },
    OpenSystem,
    SendCtrlAltDel,
    SendXvpAction(u8),
    SyncClipboard,
    OfferClipboardFiles(Option<Vec<PathBuf>>),
    SaveClipboardFile { generation: u64, index: usize },
    SyncClipboardOnFocus,
    VncReadOnly(bool),
    RequestRefresh,
    SetVncQuality(RemoteDesktopQuality),
    ToggleRecording,
    Screenshot { save_title: Option<String> },
    SetLayout(String,Vec<MonitorLayoutSpec>),
    VncAutoResize(String,u16,u16),
    RequestResize { width: u16, height: u16 },
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    ReconnectForFolders,
    Reconnect,
    CloseSession(String),
    Disconnect,
    PointerEvent { x: u16, y: u16, buttons: u8 },
    RdpWheel { x: u16, y: u16, buttons: u8, vertical: bool, units: i16 },
    KeyPress { keysym: u32, pressed: bool },
    LockKeys { caps: bool, num: bool, scroll: bool },
    CertificateDecision(bool),
}

/// Session-only runtime credentials entered in `RemoteDesktopAuthDialog`.
/// Never written back to the saved vault host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRemoteDesktopCredentials {
    pub username: String,
    pub password: String,
    pub domain: String,
}

pub(super) static RUNTIME_CREDENTIALS: OnceLock<RwLock<HashMap<String, RuntimeRemoteDesktopCredentials>>> =
    OnceLock::new();

pub(super) fn runtime_credentials_store() -> &'static RwLock<HashMap<String, RuntimeRemoteDesktopCredentials>>
{
    RUNTIME_CREDENTIALS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Store runtime credentials submitted via `RemoteDesktopAuthDialog` for `session_id`.
pub fn set_runtime_credentials(session_id: &str, creds: RuntimeRemoteDesktopCredentials) {
    runtime_credentials_store()
        .write()
        .insert(session_id.to_string(), creds);
}

/// Read runtime credentials for `session_id` without removing them (used by `shell.rs`
/// `ensure_live_session_for_tab` on reconnect attempts).
pub fn peek_runtime_credentials(session_id: &str) -> Option<RuntimeRemoteDesktopCredentials> {
    runtime_credentials_store().read().get(session_id).cloned()
}

/// Remove runtime credentials when a remote desktop session is closed.
pub fn clear_runtime_credentials(session_id: &str) -> Option<RuntimeRemoteDesktopCredentials> {
    runtime_credentials_store().write().remove(session_id)
}

/// Live per-session configuration overrides published by the toolbar for transport
/// consumers (`shell.rs` / `rdp_vnc_runtime.rs`) to observe without breaking Wave 0 signatures.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteDesktopLiveSettings {
    pub scaling_mode: ScalingMode,
    pub quality: RemoteDesktopQuality,
    pub clipboard_sync: bool,
    pub clipboard_files_enabled: bool,
    pub view_only: bool,
    pub show_remote_cursor: bool,
    pub map_cmd_to_ctrl: bool,
    pub high_dpi: bool,
    pub multi_monitor_mode: RdpMultiMonitorMode,
    pub active_monitor_index: ActiveMonitorSelection,
    pub audio_muted: bool,
    pub audio_volume: f32,
    pub ignore_cert_errors: bool,
}

pub(super) static LIVE_SETTINGS: OnceLock<RwLock<HashMap<String, RemoteDesktopLiveSettings>>> =
    OnceLock::new();

pub(super) fn live_settings_store() -> &'static RwLock<HashMap<String, RemoteDesktopLiveSettings>> {
    LIVE_SETTINGS.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn publish_live_settings(session_id: &str, settings: RemoteDesktopLiveSettings) {
    live_settings_store()
        .write()
        .insert(session_id.to_string(), settings);
}

pub fn get_live_settings(session_id: &str) -> Option<RemoteDesktopLiveSettings> {
    live_settings_store().read().get(session_id).cloned()
}

/// Optional rich TLS certificate metadata (`issuer`, `valid_from`, `valid_to`, `sans`)
/// published alongside `PendingCertificatePrompt` for full `RemoteDesktopCertDialog` display
/// (`rdplug-065` / `rdplug-093`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteDesktopCertDetails {
    pub issuer: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub sans: Vec<String>,
}

pub(super) static PENDING_CERT_DETAILS: OnceLock<RwLock<HashMap<String, RemoteDesktopCertDetails>>> =
    OnceLock::new();

pub fn publish_pending_cert_details(session_id: &str, details: RemoteDesktopCertDetails) {
    PENDING_CERT_DETAILS
        .get_or_init(|| RwLock::new(HashMap::new()))
        .write()
        .insert(session_id.to_string(), details);
}

pub fn get_pending_cert_details(session_id: &str) -> Option<RemoteDesktopCertDetails> {
    PENDING_CERT_DETAILS
        .get_or_init(|| RwLock::new(HashMap::new()))
        .read()
        .get(session_id)
        .cloned()
}

pub fn clear_pending_cert_details(session_id: &str) {
    if let Some(store) = PENDING_CERT_DETAILS.get() {
        store.write().remove(session_id);
    }
}

/// Per-session `ignoreCertErrors` override (`rdplug-017`).
pub(super) static IGNORE_CERT_ERRORS_STORE: OnceLock<RwLock<HashMap<String, bool>>> = OnceLock::new();

pub fn set_ignore_cert_errors(session_id: &str, ignore: bool) {
    IGNORE_CERT_ERRORS_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .write()
        .insert(session_id.to_string(), ignore);
}

pub fn get_ignore_cert_errors(session_id: &str) -> bool {
    IGNORE_CERT_ERRORS_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .read()
        .get(session_id)
        .copied()
        .unwrap_or(false)
}

/// Decide whether a pending TLS certificate should be auto-accepted without prompting
/// (either already trusted via TOFU or host explicitly enables `ignore_cert_errors`) (`rdplug-017`).
pub fn should_auto_accept_cert(
    verification: &known_certs::RemoteDesktopCertVerificationResult,
    ignore_cert_errors: bool,
) -> bool {
    ignore_cert_errors
        || matches!(
            verification,
            known_certs::RemoteDesktopCertVerificationResult::Trusted { .. }
        )
}

/// Electron permits blank passwords. Only RDP requires a username.
pub fn is_auth_submit_disabled(protocol: HostProtocol, username: &str) -> bool {
    protocol == HostProtocol::Rdp && username.trim().is_empty()
}

/// VNC XVP remote power command (`rdplug-087`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XvpPowerAction {
    Shutdown,
    Reboot,
    Reset,
}

impl XvpPowerAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Reboot => "Reboot",
            Self::Shutdown => "Shutdown",
            Self::Reset => "Hard Reset",
        }
    }

    /// Official RFB XVP message code (2 = Shutdown, 3 = Reboot, 4 = Reset).
    pub const fn rfb_code(self) -> u8 {
        match self {
            Self::Shutdown => 2,
            Self::Reboot => 3,
            Self::Reset => 4,
        }
    }
}

pub(super) static PENDING_XVP_ACTIONS: OnceLock<RwLock<VecDeque<(String, XvpPowerAction)>>> = OnceLock::new();

pub fn push_xvp_power_action(session_id: &str, action: XvpPowerAction) {
    PENDING_XVP_ACTIONS
        .get_or_init(|| RwLock::new(VecDeque::new()))
        .write()
        .push_back((session_id.to_string(), action));
}

pub fn take_xvp_power_actions(session_id: &str) -> Vec<XvpPowerAction> {
    let store = PENDING_XVP_ACTIONS.get_or_init(|| RwLock::new(VecDeque::new()));
    let mut queue = store.write();
    let mut matched = Vec::new();
    let mut remaining = VecDeque::new();
    while let Some((sid, act)) = queue.pop_front() {
        if sid == session_id {
            matched.push(act);
        } else {
            remaining.push_back((sid, act));
        }
    }
    *queue = remaining;
    matched
}

/// Encode a BGRA8888 pixel buffer (GPUI `RenderImage` layout) into PNG bytes, optionally
/// cropped to a 0..1000 normalized `RemoteDesktopSnipRect` (`rdplug-040` / `rdplug-041`).
pub fn encode_bgra_to_png(
    width: u32,
    height: u32,
    bgra: &[u8],
    crop_permille: Option<RemoteDesktopSnipRect>,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if bgra.len() < expected {
        return None;
    }

    let (crop_x, crop_y, crop_w, crop_h) = if let Some(c) = crop_permille {
        let x = ((u64::from(c.x) * u64::from(width)) / 1000).min(u64::from(width.saturating_sub(1))) as u32;
        let y = ((u64::from(c.y) * u64::from(height)) / 1000).min(u64::from(height.saturating_sub(1))) as u32;
        let w = ((u64::from(c.width) * u64::from(width)) / 1000).max(1).min(u64::from(width - x)) as u32;
        let h = ((u64::from(c.height) * u64::from(height)) / 1000).max(1).min(u64::from(height - y)) as u32;
        (x, y, w, h)
    } else {
        (0, 0, width, height)
    };

    let mut rgba = Vec::with_capacity((crop_w as usize) * (crop_h as usize) * 4);
    let stride = (width as usize) * 4;
    for row in crop_y..(crop_y + crop_h) {
        let row_start = (row as usize) * stride + (crop_x as usize) * 4;
        let row_end = row_start + (crop_w as usize) * 4;
        for px_bgra in bgra[row_start..row_end].chunks_exact(4) {
            // GPUI RenderImage stores BGRA -> PNG expects RGBA
            rgba.push(px_bgra[2]);
            rgba.push(px_bgra[1]);
            rgba.push(px_bgra[0]);
            rgba.push(px_bgra[3]);
        }
    }

    let mut out = Vec::new();
    let encoder = PngEncoder::new(&mut out);
    encoder
        .write_image(&rgba, crop_w, crop_h, ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

/// Encode a live GPUI `RenderImage` framebuffer into PNG bytes (`rdplug-040` / `rdplug-041`).
pub fn encode_render_image_to_png(
    image: &RenderImage,
    crop_permille: Option<RemoteDesktopSnipRect>,
) -> Option<Vec<u8>> {
    let bytes = image.as_bytes(0)?;
    let size = image.size(0);
    let w = size.width.0.max(0) as u32;
    let h = size.height.0.max(0) as u32;
    encode_bgra_to_png(w, h, bytes, crop_permille)
}

/// Convert a 0..1000 normalized AI cursor coordinate into canvas-local CSS pixels (`rdplug-079`/`095`).
pub fn permille_point_to_canvas_px(
    x_permille: u16,
    y_permille: u16,
    canvas_w: f32,
    canvas_h: f32,
) -> (f32, f32) {
    let x = (f32::from(x_permille.min(1000)) / 1000.0) * canvas_w.max(0.0);
    let y = (f32::from(y_permille.min(1000)) / 1000.0) * canvas_h.max(0.0);
    (x, y)
}

/// Convert a 0..1000 normalized AI crop rectangle into canvas-local CSS pixels (`rdplug-097`).
pub fn permille_rect_to_canvas_px(
    rect: RemoteDesktopSnipRect,
    canvas_w: f32,
    canvas_h: f32,
) -> (f32, f32, f32, f32) {
    let cw = canvas_w.max(0.0);
    let ch = canvas_h.max(0.0);
    let left = (f32::from(rect.x.min(1000)) / 1000.0) * cw;
    let top = (f32::from(rect.y.min(1000)) / 1000.0) * ch;
    let width = ((f32::from(rect.width.min(1000)) / 1000.0) * cw).max(4.0);
    let height = ((f32::from(rect.height.min(1000)) / 1000.0) * ch).max(4.0);
    (left, top, width, height)
}

/// Official `RdpCanvasView` / `VncCanvasView` framebuffer container fill (`bg-black`).
pub const REMOTE_DESKTOP_FRAMEBUFFER_BG_HEX: u32 = 0x000000;
/// Official `RemoteDesktopPane.tsx` root background (`bg-[#0a0a0c]`).
pub const REMOTE_DESKTOP_PANE_BG_HEX: u32 = 0x0a0a0c;
/// Official step/protocol icon size inside Connecting/Disconnected overlays (`13px`).
pub const REMOTE_DESKTOP_OVERLAY_ICON_PX: f32 = 13.0;
/// Official `RemoteDesktopToolbar.tsx:788` status indicator dot (`h-1.5 w-1.5 rounded-full`).
pub const REMOTE_DESKTOP_TOOLBAR_STATUS_DOT_SIZE: f32 = 6.0;
/// Trackpad smooth-scroll accumulator threshold matching `RdpCanvasView` / `VncCanvasView`.
pub const REMOTE_DESKTOP_WHEEL_THRESHOLD_PX: f32 = 40.0;
/// Double-tap Right Alt grab-release window (ms).
pub const REMOTE_DESKTOP_ALT_RIGHT_RELEASE_WINDOW_MS: u128 = 350;

// ============================================================================
// Pure Domain Module: `rdp_scancode` (`rdpScancodeMap.ts`)
// ============================================================================
