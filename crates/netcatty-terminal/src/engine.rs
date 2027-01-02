//! Core terminal state engine wrapping `alacritty_terminal::Term` and `vte::ansi::Processor`.
//!
//! Includes:
//! - Off-UI-thread byte ingestion with atomic `dirty` flag & 16ms frame-coalesced refresh (#1711)
//! - Priority Ctrl-C interrupt lane (#1711)
//! - Reflow scroll-anchor preservation across resize (#3319)
//! - `WRAPLINE`-joined selection copy (#4609)
//! - Line timestamp ring preserved across `clear` (#4056)
//! - OSC 0/2 Title, OSC 7 CWD, OSC 8 Hyperlink, OSC 52 Clipboard, OSC 9/777/99 Notifications
//! - Regex/case/whole-word scrollback & viewport search
//! - Keyword regex highlighting skipping ANSI-colored cells (#3941)
//! - `screen_snapshot_text(max_rows)` for AI/MCP `read_context`

pub(crate) mod images;
mod clear_viewport;
mod compose;
pub use compose::FilePathOutcome;
mod local_cwd;
mod program_colors;
mod keyboard_negotiation;
mod output_history;
mod output_pressure;
pub use output_pressure::{
    is_terminal_scrollback_saturated, TerminalOutputPressureMode,
    TerminalOutputPressureSnapshot, TerminalOutputPressureState, LARGE_OUTPUT_QUIET_MS,
    LARGE_OUTPUT_RATE_BYTES, LARGE_OUTPUT_RATE_WINDOW_MS, SATURATED_SCROLLBACK_BULK_MIN_BYTES,
    TERMINAL_LONG_LINE_PRESSURE_BYTES, TIMESTAMP_SKIP_RATE_BYTES,
};
mod selection_text;
mod search;
mod search_markers;
mod reading_position;
mod grid_resize;
mod selection_edges;
mod synchronized_output;
mod startup;
mod screen_switch;
mod session_log_seed;
mod replay_selection;
mod word_selection;
mod keyboard_broadcast;
pub(crate) use keyboard_broadcast::KeyRecipients;
mod osc99;
mod osc133;
pub use osc99::{
    resolve_osc_notification_presentation, sanitize_osc_notification_text,
    should_show_osc_desktop_notification, OscNotificationLimiter,
};
mod pointer_motion;
pub use program_colors::ProgramColorQuery;

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as AlacrittyEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Flags as CellFlags, LineLength};
use alacritty_terminal::term::{ClipboardType, Config as AlacrittyConfig, Term, TermMode};
use bytes::Bytes;
use chrono::Local;
use gpui_kit::{Context, Task};
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use vte::ansi::{Color as AnsiColor, NamedColor, Processor};

use crate::backend::{
    BroadcastBus, ChainProgress, FidoPromptKind, ServerStats, SessionStatus,
    TerminalAuthIdentityOption, TerminalAuthKeyOption, TerminalByteEvent, TerminalByteSink,
    TerminalByteStream, TerminalConnectionProgress, TerminalConnectionStage, TerminalPrompt,
};
use crate::themes::{default_dark_theme, parse_hex_hsla, TerminalTheme};


mod config;
mod search_highlight;
mod paste_echo;
mod connection_helpers;
mod compose_state;
mod osc_and_snapshot;
mod osc7_setup;
mod osc7337;
mod osc7337_tmux;
pub use osc7337::{Osc7337Handler,Osc7337Origin,Osc7337Target};
mod core_engine;
mod prompt_tail;
mod engine_snapshot;
pub(crate) mod archive_links;
mod web_links;
mod selection_links;
#[cfg(test)]
mod web_link_tests;
mod frame_wake;
mod session_lifecycle;
mod session_events_input;
mod session_clipboard_compose;

/// HostKeywordHighlightPopover uses ECMAScript trim for readiness and storage.
pub(crate) fn trim_highlight_field(value: &str) -> &str {
    value.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

pub use config::*;
pub use search_highlight::*;
pub use connection_helpers::*;
pub use compose_state::*;
pub use osc_and_snapshot::*;
pub use engine_snapshot::TerminalContextSlice;
pub use session_clipboard_compose::{
    resolve_auth_prompt_dismiss, resolve_auth_prompt_submit, validate_and_build_keyword_rule,
};
#[allow(unused_imports)]
use self::engine_snapshot::{extract_line_trimmed, extract_text_row};
#[allow(unused_imports)]


pub(crate) mod history_preview;
mod prompt_line_break;

struct EngineInner {
    paste_echo: Option<paste_echo::Echo>,
    images: images::Cache,
    screen_switch:screen_switch::State,
    event_proxy:TermEventProxy,
    base_palette:Option<crate::themes::TerminalPalette>,
    typing_at_prompt: Option<(i64, String)>,
    prompt_line_break: Option<prompt_line_break::State>,
    word_drag: Option<word_selection::Anchor>,
    selection_edges: Option<selection_edges::Edges>,
    // Search may move its own selection after a redraw, never a pointer selection.
    search_selection: bool,
    pending_completion_redraw:Option<String>,
    term: Term<TermEventProxy>,
    emulation_options:AlacrittyConfig,
    user_cursor:(CursorShape,bool),
    parser: Processor<synchronized_output::FrameDeadline>,
    keyboard: keyboard_negotiation::Negotiation,
    title_signals: crate::session_title::output::Signals,
    osc_scanner: OscPreScanner,
    /// Stale-output drain gate armed on urgent SSH Ctrl+C interrupts (`04d4-053`, `04d4-054`).
    interrupt_gate: crate::interrupt_parsing::InterruptDisplayGate,
    /// Streaming prompt-security fold state tracking CUP/HVP redraws (`#4107`) and bash PS2 heredocs (`#3796`).
    prompt_security: crate::prompt_security::PromptSecurityFoldState,
    /// Last confirmed hostname extracted from a shell prompt (`04d4-076`).
    prompt_hostname: Option<String>,
    /// Source of the active sensitive-input latch (`Heuristic` vs `Explicit`).
    sensitive_source: crate::prompt_security::SensitiveLatchSource,
    /// True when `sensitive_input` was latched solely by the tentative untrusted-colon heuristic
    /// (not an explicit sensitive challenge), so moving past that line releases the latch.
    heuristic_untrusted_only: bool,
    /// Explicit sensitive-input flag (e.g. plugin pipeline metadata).
    explicit_sensitive_input: bool,
    /// Allow host-style `router>` prompts (network devices).
    allow_host_style_greater_than: bool,
    /// Cumulative lines scrolled off the top of the primary grid so timestamps stay pinned
    /// to their exact lines across scrollback (`04b-318`).
    total_scrolled_lines: i64,
    // Sub-row offset retained between successive window or split resize frames.
    reading_remainder: usize,
    scroll_on_output: bool,
    pending_output_scroll: bool,
    /// Per-line timestamps keyed by monotonic absolute line index (`total_scrolled_lines + line_i`),
    /// preserved across `clear` (#4056) and multi-line chunks (`04b-318`).
    line_timestamps: LineTimestamps,
    /// Output flood / long-line pressure tracker for highlight & timestamp shedding (`04d3-063`).
    output_pressure: output_pressure::TerminalOutputPressureState,
    pressure_epoch: Instant,
}

/// Thread-safe terminal emulation engine.
///
/// Safe to feed from background Tokio tasks while GPUI reads snapshots on the UI thread.
pub struct TerminalEngine {
    tmux: Mutex<osc7337_tmux::Scanner>,
    image_input: Mutex<images::Input>,
    inner: Arc<Mutex<EngineInner>>,
    side_events: Arc<Mutex<VecDeque<TerminalSideEvent>>>,
    pub(crate) sensitive_input: Arc<AtomicBool>,
    output_revision: Arc<AtomicU64>,
    grid_layout_revision: AtomicU64,
    synchronized_frame: AtomicBool,
    dirty: Arc<frame_wake::FrameWake>,
}


#[derive(Clone)]
pub struct FileUpload {
    pub downloading: bool,
    pub name: String,
    pub sent: u64,
    pub total: u64,
    pub position: usize,
    pub count: usize,
    pub bytes_per_second: u64,
    pub finalizing: bool,
    pub cancel: std::rc::Rc<dyn Fn()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZmodemOverwriteAction {
    Overwrite,
    Skip,
    Cancel,
}

#[derive(Clone)]
pub struct ZmodemOverwritePrompt {
    pub filename: String,
    pub respond: std::rc::Rc<dyn Fn(ZmodemOverwriteAction, bool)>,
}

#[derive(Clone, Copy)]
enum PacedLines {
    Paste { sensitive: bool },
    Snippet { broadcast: bool },
}

impl PacedLines {
    fn is_sensitive(self, session: &TerminalSessionEntity) -> bool {
        match self {
            Self::Paste { .. } => session.paste_is_sensitive(),
            Self::Snippet { .. } => session.snippet_input_is_sensitive(),
        }
    }
}

/// GPUI Entity owning a live terminal session, engine, theme, chrome state, and backend sink.
pub struct TerminalSessionEntity {
    weak_self:gpui_kit::WeakEntity<Self>,
    _keyboard_preferences:gpui_kit::Subscription,
    _search_preference: gpui_kit::Subscription,
    _compose_preference: gpui_kit::Subscription,
    _broadcast_password:gpui_kit::Subscription,
    _mouse_preferences:gpui_kit::Subscription,
    _paste_preferences:gpui_kit::Subscription,
    _scroll_preferences: gpui_kit::Subscription,
    _prompt_line_preference: gpui_kit::Subscription,
    _title_mode: gpui_kit::Subscription,
    presentation: crate::session_title::Presentation,
    pub custom_name: Option<String>,
    pub launch_agent: Option<&'static str>,
    pub session_id: String,
    pub host_id: Option<String>,
    pub host_theme_override: Option<bool>,
    pub host_theme_id: Option<String>,
    pub is_ephemeral: bool,
    pub host_font_family: Option<String>,
    pub host_font_size: Option<f32>,
    pub host_font_weight: Option<u16>,
    pub session_font_size: Option<f32>,
    pub pending_initial_cwd: Option<String>,
    pub archive_links_eligible: bool,
    pub distro: Option<String>,
    pub manual_distro: Option<String>,
    pub os_override: Option<String>,
    pub avatar_override: Option<crate::distro_avatar::HostAvatarOverride>,
    pub label: String,
    pub address: String,
    pub connection_address: String,
    pub network_target: Option<netcatty_domain::models::settings::SessionNetworkTarget>,
    pub ssh_transport: Option<netcatty_domain::models::settings::SessionSshTransport>,
    pub require_fresh_connection: bool,
    /// Explicitly temporary launch target. Appearance also treats missing saved profiles as ephemeral.
    pub ephemeral_host: bool,
    pub protocol: String,
    pub completion_os: &'static str,
    file_path_shell: Option<crate::file_path::Dialect>,
    // Session-only, bounded input at a confirmed prompt. Never copied into ComposeState.
    pending_path_draft: Option<String>,
    pub completion_group: Option<String>,
    pub completion_block_rewrites: bool,
    pub encoding: String,
    pub session_logging: bool,
    pub can_open_session_log: bool,
    pub status: SessionStatus,
    pub connection_stage: Option<TerminalConnectionStage>,
    pub connection_attempt: u64,
    pub has_ever_connected: bool,
    pub connection_progress_pct: u8,
    pub connection_detail: Option<String>,
    pub auto_reconnect_notice: Option<String>,
    pub reconnect_message: Option<String>,
    pub chain_progress: Option<ChainProgress>,
    pub connection_clock:crate::connection_clock::ConnectionClock,
    pub is_awaiting_user_input: bool,
    pub restore_disconnected: bool,
    pub last_error: Option<String>,
    pub exit_code: Option<i32>,
    pub title: Option<String>,
    pub cwd: Option<String>,
    local_cwd_probe: local_cwd::LocalCwdProbe,
    win32_prompt: Option<(String, crate::compose_context::CurrentPrompt)>,
    pub stats: Option<ServerStats>,
    pub active_prompt: Option<TerminalPrompt>,
    paste_sequence:u64,
    paste_echo_timer: Option<gpui_kit::Task<()>>,
    pub auth_username: String,
    pub auth_retry_message: Option<String>,
    pub auth_keys: Vec<TerminalAuthKeyOption>,
    pub auth_identities: Vec<TerminalAuthIdentityOption>,
    pub connection_logs: Vec<String>,
    pub is_network_device: bool,
    pub system_sidebar_eligible: bool,
    pub network_tip_eligible: bool,
    /// None before the first connected render, then the per-session visibility latch.
    pub network_tip_visible: Option<bool>,
    pub ctrl_h_backspace: bool,
    pub file_drop_policy: netcatty_domain::protocol::TerminalDropPolicy,
    pub file_upload: Option<FileUpload>,
    pub zmodem_overwrite: Option<ZmodemOverwritePrompt>,
    pub osc52_read_prompt: Option<Osc52ReadPrompt>,
    pending_osc52_reads: VecDeque<Osc52ReadPrompt>,
    pub osc8_link_confirm: Option<String>,
    pub osc7_setup_open: bool,
    pub osc7_setup_running: bool,
    pub osc7337_confirm: Option<Osc7337ExternalEditorRequest>,
    pub telnet_local_echo: bool,
    pub pane_focused_in_active_window: bool,
    /// Configured SSH companion RDP/VNC desktop protocols (`04c-057`).
    pub companion_rdp: bool,
    pub companion_vnc: bool,
    /// Active interactive terminal script recording state (`04b-118`, `10e2-153`).
    pub script_recording: crate::chrome::ScriptRecordingBarState,
    pub script_banner: Option<gpui_kit::AnyView>,
    pub notifications: Vec<OscNotification>,
    pub search: SearchState,
    pub compose: ComposeState,
    pub config: TerminalConfig,
    pub theme: TerminalTheme,
    pub highlight_enabled: bool,
    pub highlight_rules: Vec<KeywordHighlightRule>,
    pub compiled_highlights: Vec<CompiledHighlightRule>,
    pub engine: Arc<TerminalEngine>,
    pub sink: Arc<dyn TerminalByteSink>,
    history_prompt: Option<String>,
    /// Re-read saved local commands at PTY attachment after Vault edits during launch.
    pub resolve_local_startup: Option<std::rc::Rc<dyn Fn(&gpui_kit::App) -> Option<(String, bool)>>>,
    pub on_history_command: Option<Arc<dyn Fn(&str, &str, Option<&str>, &str) + Send + Sync>>,
    pub on_bell: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    pub on_osc7337: Option<Osc7337Handler>,
    pub on_osc_notification:
        Option<std::rc::Rc<dyn Fn(&str, OscNotification, OscNotificationMode, bool, &mut gpui_kit::App)>>,
    pub broadcast: Option<Arc<BroadcastBus>>,
    broadcast_suffix: Option<keyboard_broadcast::BroadcastSuffix>,
    compose_group: Option<Arc<BroadcastBus>>,
    pub(crate) workspace_compose: bool,
    external_mcp_owned: bool,
    // A moved tab attaches to an existing session. Only its owner can retry.
    pub(crate) attached_popup: bool,
    _pump_task: Option<Task<()>>,
    startup_task: Option<Task<()>>,
    pending_startup: Option<(String, bool, u32)>,
    /// A Vault command snippet takes the host command's place for this connection only.
    pub snippet_replaces_startup: bool,
    pub startup_line_delay: bool,
    _frame_task: Option<Task<()>>,
    _sensitive_reader_guard: crate::broadcast_policy::SensitiveInputReaderGuard,
}


#[cfg(test)]
#[path = "engine/engine_tests.rs"]
mod engine_tests;

#[cfg(test)]
#[path = "engine/osc7337_tmux_tests.rs"]
mod osc7337_tmux_tests;
