use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RdpResolutionPreset {
    pub label: &'static str,
    pub width: u16,
    pub height: u16,
}

/// Official `RDP_RESOLUTION_PRESETS` (`domain/remoteDesktop.ts:902-910`).
pub const RDP_RESOLUTION_PRESETS: [RdpResolutionPreset; 7] = [
    RdpResolutionPreset { label: "2560×1440", width: 2560, height: 1440 },
    RdpResolutionPreset { label: "1920×1080", width: 1920, height: 1080 },
    RdpResolutionPreset { label: "1600×900", width: 1600, height: 900 },
    RdpResolutionPreset { label: "1440×900", width: 1440, height: 900 },
    RdpResolutionPreset { label: "1366×768", width: 1366, height: 768 },
    RdpResolutionPreset { label: "1280×800", width: 1280, height: 800 },
    RdpResolutionPreset { label: "1280×720", width: 1280, height: 720 },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RdpMultiMonitorMode {
    #[default]
    Single,
    Dual,
    AllLocal,
}

impl RdpMultiMonitorMode {
    pub const ALL: [Self; 3] = [Self::Single, Self::Dual, Self::AllLocal];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Single => "Single",
            Self::Dual => "Dual",
            Self::AllLocal => "All Local",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveMonitorSelection {
    #[default]
    All,
    Index(usize),
}

pub use netcatty_transport::types::DesktopMonitor as MonitorLayoutSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorVirtualRect {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorVirtualBounds {
    pub min_left: i32,
    pub min_top: i32,
    pub width: u32,
    pub height: u32,
    pub monitor_rects: Vec<MonitorVirtualRect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkQualityTier {
    Excellent,
    Good,
    Fair,
    Poor,
    Unknown,
}

impl NetworkQualityTier {
    pub const fn bars(self) -> u8 {
        match self {
            Self::Excellent => 4,
            Self::Good => 3,
            Self::Fair => 2,
            Self::Poor => 1,
            Self::Unknown => 0,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Excellent => "Excellent",
            Self::Good => "Good",
            Self::Fair => "Fair",
            Self::Poor => "Poor",
            Self::Unknown => "Measuring",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Excellent => "excellent",
            Self::Good => "good",
            Self::Fair => "fair",
            Self::Poor => "poor",
            Self::Unknown => "unknown",
        }
    }
}

/// Official `classifyNetworkQualityTier` (`domain/remoteDesktop.ts:1121-1129`).
pub fn classify_network_quality_tier(rtt_ms: Option<f64>) -> NetworkQualityTier {
    let Some(rtt) = rtt_ms else {
        return NetworkQualityTier::Unknown;
    };
    if !rtt.is_finite() || rtt < 0.0 {
        return NetworkQualityTier::Unknown;
    }
    if rtt < 40.0 {
        NetworkQualityTier::Excellent
    } else if rtt < 100.0 {
        NetworkQualityTier::Good
    } else if rtt < 200.0 {
        NetworkQualityTier::Fair
    } else {
        NetworkQualityTier::Poor
    }
}

/// Official `formatBandwidthBps` (`domain/remoteDesktop.ts:1134-1143`).
pub fn format_bandwidth_bps(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    if bytes_per_sec < 1024.0 {
        return format!("{} B/s", bytes_per_sec.round() as u64);
    }
    let kb = bytes_per_sec / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.1} KB/s");
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{mb:.1} MB/s");
    }
    let gb = mb / 1024.0;
    format!("{gb:.1} GB/s")
}

/// Official `formatTransferBytes` (`remoteDesktopHelpers.ts:119-131`).
pub fn format_transfer_bytes(bytes: f64) -> String {
    if !bytes.is_finite() || bytes <= 0.0 {
        return "0 B".to_string();
    }
    if bytes < 1024.0 {
        return format!("{} B", bytes.round() as u64);
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes / 1024.0;
    let mut unit_idx = 0usize;
    while value >= 1024.0 && unit_idx < UNITS.len() - 1 {
        value /= 1024.0;
        unit_idx += 1;
    }
    let formatted = if value >= 100.0 {
        format!("{:.0}", value)
    } else if value >= 10.0 {
        trim_trailing_zeros(&format!("{:.1}", value))
    } else {
        trim_trailing_zeros(&format!("{:.2}", value))
    };
    format!("{formatted} {}", UNITS[unit_idx])
}

pub(super) fn trim_trailing_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

/// Official `formatRecordingDuration` (`remoteDesktopHelpers.ts:178-185`).
pub fn format_recording_duration(duration_ms: i64) -> String {
    let total_seconds = if duration_ms <= 0 {
        0u64
    } else {
        (duration_ms / 1000) as u64
    };
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Official `computeClipboardUploadProgress` (`remoteDesktopHelpers.ts:137-158`).
pub fn compute_clipboard_upload_progress(
    file_sizes: &[u64],
    high_water_by_index: &HashMap<usize, u64>,
) -> (u64, u64, u8) {
    let mut total_bytes = 0u64;
    let mut transferred_bytes = 0u64;
    for (idx, &size) in file_sizes.iter().enumerate() {
        total_bytes = total_bytes.saturating_add(size);
        let hw = high_water_by_index.get(&idx).copied().unwrap_or(0);
        transferred_bytes = transferred_bytes.saturating_add(hw.min(size));
    }
    if total_bytes == 0 {
        let pct = if !file_sizes.is_empty() && high_water_by_index.len() >= file_sizes.len() {
            100
        } else {
            0
        };
        return (0, 0, pct);
    }
    let pct = (((transferred_bytes as f64) / (total_bytes as f64)) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    (transferred_bytes, total_bytes, pct)
}

/// Official `splitWindowsUserDomain` (`domain/remoteDesktop.ts:512-533`).
/// Splits ONLY on backslash (`\`), preserving `user|token` and UPN `user@domain` verbatim.
pub fn split_windows_user_domain(
    username: &str,
    explicit_domain: Option<&str>,
) -> (String, String) {
    let raw_user = username.trim();
    let clean_explicit = explicit_domain.map(str::trim).unwrap_or("");
    if let Some(idx) = raw_user.find('\\') {
        let parsed_domain = raw_user[..idx].trim();
        let parsed_user = raw_user[idx + 1..].trim();
        let domain = if clean_explicit.is_empty() {
            parsed_domain.to_string()
        } else {
            clean_explicit.to_string()
        };
        (parsed_user.to_string(), domain)
    } else {
        (raw_user.to_string(), clean_explicit.to_string())
    }
}

#[cfg(test)]
pub use netcatty_domain::remote_desktop::{format_vnc_display_number, parse_vnc_port_or_display};

/// Official `parseRdpDimensionDraft` (`domain/remoteDesktop.ts:30-36`).
pub fn parse_rdp_dimension_draft(value: &str) -> Option<u16> {
    let trimmed = value.trim();
    // Electron accepts text that JavaScript Number() resolves to an integral size.
    let number = match trimmed.as_bytes() {
        [b'0', prefix @ (b'x' | b'X' | b'o' | b'O' | b'b' | b'B'), ..] => {
            let radix = match prefix {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                _ => 2,
            };
            let digits = &trimmed[2..];
            if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) { return None; }
            f64::from(u16::from_str_radix(digits, radix).ok()?)
        }
        _ => trimmed.parse::<f64>().ok()?,
    };
    ((200.0..=8192.0).contains(&number) && number.fract() == 0.).then_some(number as u16)
}

/// Official `resolveProgressStepIndex` (`RemoteDesktopPane.tsx:141-156`).
pub fn resolve_progress_step_index(stage: &str, ws_ready: bool, tunneled: bool) -> usize {
    let normalized = stage.to_ascii_lowercase();
    if normalized.contains("connected") || normalized.contains("ready") {
        return 3;
    }
    if normalized.contains("auth")
        || normalized.contains("negotiat")
        || normalized.contains("nla")
        || normalized.contains("rfb")
        || ws_ready
    {
        return 2;
    }
    if normalized.contains("tls") || normalized.contains("cert") {
        return 1;
    }
    if normalized.contains("tunnel") || normalized.contains("bastion") || tunneled {
        return 0;
    }
    0
}

pub(crate) fn desktop_error_hint(raw: String, messages: &netcatty_ui::i18n::Messages) -> String {
    // Schannel's localized description varies, but native-tls includes the OS code.
    let key = if raw.starts_with("protocol error: RDP Windows TLS: ") {
        if raw.ends_with("(os error -2146762487)") {
            "remoteDesktop.error.untrustedRoot"
        } else if raw.ends_with("(os error -2146762481)") {
            "remoteDesktop.error.nameMismatch"
        } else {
            return raw;
        }
    } else if raw == "authentication failed: RDP logon failed" {
        "remoteDesktop.error.logonFailed"
    } else {
        return raw;
    };
    format!("{}\n{raw}", messages.text(key))
}

/// Official `sanitizeRemoteDesktopError` (`RemoteDesktopPane.tsx:158-169`).
/// Strips local loopback proxy URLs (`ws://127.0.0.1:PORT/rd?...`) and `?token=...` secrets.
pub fn sanitize_remote_desktop_error(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut cleaned = String::with_capacity(raw.len());
    let mut rest = raw;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let ws_pos = lower
            .find("ws://127.0.0.1:")
            .into_iter()
            .chain(lower.find("wss://127.0.0.1:"))
            .min();
        if let Some(pos) = ws_pos {
            let after_scheme = &rest[pos..];
            if let Some(rd_idx) = after_scheme.to_ascii_lowercase().find("/rd?") {
                cleaned.push_str(&rest[..pos]);
                cleaned.push_str("local remote-desktop proxy");
                let after_rd = &after_scheme[rd_idx..];
                let end = after_rd
                    .find(|c: char| c.is_whitespace() || c == ')')
                    .unwrap_or(after_rd.len());
                rest = &after_rd[end..];
                continue;
            }
        }
        cleaned.push_str(rest);
        break;
    }

    // Scrub any remaining `?token=...` or `&token=...`
    let mut scrubbed = String::with_capacity(cleaned.len());
    let mut s = cleaned.as_str();
    while !s.is_empty() {
        let lower = s.to_ascii_lowercase();
        let tok_pos = lower
            .find("?token=")
            .into_iter()
            .chain(lower.find("&token="))
            .min();
        if let Some(pos) = tok_pos {
            scrubbed.push_str(&s[..pos + 7]);
            scrubbed.push_str("***");
            let after = &s[pos + 7..];
            let end = after
                .find(|c: char| c == '&' || c.is_whitespace() || c == ')')
                .unwrap_or(after.len());
            s = &after[end..];
        } else {
            scrubbed.push_str(s);
            break;
        }
    }

    let trimmed = scrubbed.trim().to_string();
    if trimmed
        .to_ascii_lowercase()
        .contains("failed to connect to local remote-desktop proxy")
    {
        return Some(
            "Failed to establish local remote-desktop proxy channel. Please retry.".to_string(),
        );
    }
    Some(trimmed)
}

/// Official `isRemoteDesktopGrabReleaseChord` (`remoteDesktopHelpers.ts:211-227`).
pub fn is_remote_desktop_grab_release_chord(
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    key: &str,
) -> bool {
    if meta || !ctrl || !alt || !shift {
        return false;
    }
    matches!(
        key.to_ascii_lowercase().as_str(),
        "shift"
            | "shiftleft"
            | "shiftright"
            | "control"
            | "ctrl"
            | "controlleft"
            | "controlright"
            | "alt"
            | "option"
            | "altleft"
            | "altright"
    )
}

/// Official `mapViewportToVirtualDesktopCoords` (`domain/remoteDesktop.ts:1150-1183`).
pub fn map_viewport_to_virtual_desktop_coords(
    client_x: f32,
    client_y: f32,
    rect_left: f32,
    rect_top: f32,
    rect_w: f32,
    rect_h: f32,
    virtual_w: u16,
    virtual_h: u16,
    active_monitor_rect: Option<MonitorVirtualRect>,
) -> (u16, u16) {
    if rect_w <= 0.0 || rect_h <= 0.0 || virtual_w == 0 || virtual_h == 0 {
        return (0, 0);
    }
    let nx = ((client_x - rect_left) / rect_w).clamp(0.0, 1.0);
    let ny = ((client_y - rect_top) / rect_h).clamp(0.0, 1.0);
    let (target_left, target_top, target_w, target_h) = match active_monitor_rect {
        Some(m) if m.width > 0 && m.height > 0 => {
            (m.left as f32, m.top as f32, m.width as f32, m.height as f32)
        }
        _ => (0.0, 0.0, f32::from(virtual_w), f32::from(virtual_h)),
    };
    let raw_x = (target_left + nx * target_w).round();
    let raw_y = (target_top + ny * target_h).round();
    let x = raw_x.clamp(0.0, f32::from(virtual_w.saturating_sub(1))) as u16;
    let y = raw_y.clamp(0.0, f32::from(virtual_h.saturating_sub(1))) as u16;
    (x, y)
}

/// Official `computeMonitorVirtualBounds` (`domain/remoteDesktop.ts:1091-1114`).
pub fn compute_monitor_virtual_bounds(monitors: &[MonitorLayoutSpec]) -> Option<MonitorVirtualBounds> {
    if monitors.is_empty() {
        return None;
    }
    let mut min_left = i32::MAX;
    let mut min_top = i32::MAX;
    let mut max_right = i32::MIN;
    let mut max_bottom = i32::MIN;
    for m in monitors {
        min_left = min_left.min(m.left);
        min_top = min_top.min(m.top);
        max_right = max_right.max(m.left + m.width as i32);
        max_bottom = max_bottom.max(m.top + m.height as i32);
    }
    let width = (max_right - min_left).max(1) as u32;
    let height = (max_bottom - min_top).max(1) as u32;
    let monitor_rects = monitors
        .iter()
        .map(|m| MonitorVirtualRect {
            left: (m.left - min_left) as u32,
            top: (m.top - min_top) as u32,
            width: m.width,
            height: m.height,
        })
        .collect();
    Some(MonitorVirtualBounds {
        min_left,
        min_top,
        width,
        height,
        monitor_rects,
    })
}

/// Official `computeSnipSelectionRect` (`RemoteDesktopSnipOverlay.tsx:38-112`).
pub const MIN_SNIP_DRAG_PX: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnipClientRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteDesktopSnipRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub pixel_width: u32,
    pub pixel_height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnipPixels {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComputedSnipSelection {
    pub display_rect: SnipClientRect,
    pub normalized_rect: RemoteDesktopSnipRect,
    pub pixels: SnipPixels,
}

pub fn compute_snip_selection_rect(
    start: (f32, f32),
    current: (f32, f32),
    overlay_rect: SnipClientRect,
    canvas_rect: SnipClientRect,
    natural_width: u32,
    natural_height: u32,
) -> Option<ComputedSnipSelection> {
    if canvas_rect.width <= 0.0
        || canvas_rect.height <= 0.0
        || natural_width == 0
        || natural_height == 0
    {
        return None;
    }
    let visible_left = overlay_rect.left.max(canvas_rect.left);
    let visible_top = overlay_rect.top.max(canvas_rect.top);
    let visible_right = (overlay_rect.left + overlay_rect.width)
        .min(canvas_rect.left + canvas_rect.width);
    let visible_bottom = (overlay_rect.top + overlay_rect.height)
        .min(canvas_rect.top + canvas_rect.height);

    if visible_right <= visible_left || visible_bottom <= visible_top {
        return None;
    }
    let x1 = start.0.clamp(visible_left, visible_right);
    let y1 = start.1.clamp(visible_top, visible_bottom);
    let x2 = current.0.clamp(visible_left, visible_right);
    let y2 = current.1.clamp(visible_top, visible_bottom);

    let left_client = x1.min(x2);
    let top_client = y1.min(y2);
    let css_w = (x2 - x1).abs();
    let css_h = (y2 - y1).abs();
    // Each logical endpoint can round inward by half a float step at fractional DPI.
    let too_short = |lo: f32, hi: f32| {
        let deficit = f64::from(MIN_SNIP_DRAG_PX) - (f64::from(hi) - f64::from(lo));
        let rounding = (f64::from(lo - lo.next_down()) + f64::from(hi.next_up() - hi)) * 0.5;
        deficit > 0.0 && deficit >= rounding
    };
    if too_short(left_client, x1.max(x2)) || too_short(top_client, y1.max(y2)) {
        return None;
    }
    let rel_x = (left_client - canvas_rect.left) / canvas_rect.width;
    let rel_y = (top_client - canvas_rect.top) / canvas_rect.height;
    let rel_w = css_w / canvas_rect.width;
    let rel_h = css_h / canvas_rect.height;

    let norm_x = (rel_x * 1000.0).round().clamp(0.0, 999.0) as u16;
    let norm_y = (rel_y * 1000.0).round().clamp(0.0, 999.0) as u16;
    let norm_w = (rel_w * 1000.0)
        .round()
        .clamp(1.0, f32::from(1000u16.saturating_sub(norm_x))) as u16;
    let norm_h = (rel_h * 1000.0)
        .round()
        .clamp(1.0, f32::from(1000u16.saturating_sub(norm_y))) as u16;

    // Quantize the two edges once. The permille badge loses precision on large frames.
    let span = |start: f32, end: f32, origin: f32, extent: f32, pixels: u32| {
        let edge = |p: f32| ((p - origin) * pixels as f32 / extent).round() as u32;
        let first = edge(start).min(pixels - 1);
        (first, edge(end).clamp(first + 1, pixels) - first)
    };
    let (x, pixel_width) = span(left_client, x1.max(x2), canvas_rect.left, canvas_rect.width, natural_width);
    let (y, pixel_height) = span(top_client, y1.max(y2), canvas_rect.top, canvas_rect.height, natural_height);

    Some(ComputedSnipSelection {
        pixels: SnipPixels { x, y, width: pixel_width, height: pixel_height },
        display_rect: SnipClientRect {
            left: left_client - overlay_rect.left,
            top: top_client - overlay_rect.top,
            width: css_w,
            height: css_h,
        },
        normalized_rect: RemoteDesktopSnipRect {
            x: norm_x,
            y: norm_y,
            width: norm_w,
            height: norm_h,
            pixel_width,
            pixel_height,
        },
    })
}

// ============================================================================
// Pure Domain Module: Telemetry, Shared Folders, Clipboard Files, AI Control & Audit Log
// ============================================================================

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteDesktopTelemetry {
    pub tls: bool,
    pub ssh_tunnel: bool,
    pub rtt_ms: Option<f64>,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub fps: f32,
}

pub(super) static TELEMETRY_STORE: OnceLock<RwLock<HashMap<String, RemoteDesktopTelemetry>>> =
    OnceLock::new();

pub fn publish_remote_desktop_telemetry(session_id: &str, telemetry: RemoteDesktopTelemetry) {
    TELEMETRY_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .write()
        .insert(session_id.to_string(), telemetry);
}

pub fn get_remote_desktop_telemetry(session_id: &str) -> RemoteDesktopTelemetry {
    TELEMETRY_STORE
        .get_or_init(|| RwLock::new(HashMap::new()))
        .read()
        .get(session_id)
        .cloned()
        .unwrap_or_default()
}

pub fn clear_remote_desktop_telemetry(session_id: &str) {
    if let Some(store) = TELEMETRY_STORE.get() {
        store.write().remove(session_id);
    }
}

