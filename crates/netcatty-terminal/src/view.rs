//! Interactive GPUI `TerminalView` composing `TerminalElement`, `EntityInputHandler` (CJK/voice IME),
//! mouse selection / SGR mouse forwarding / URL Cmd+Click / context menu hook, and pane chrome overlays.

mod links;
mod snippets;
mod compose_changes;
mod compose_panel;
mod scroll;
mod scrollbar;
mod selection_drag;
mod history_preview;
mod pointer;
mod file_drop;
mod password_assist;
pub use password_assist::{PasswordAssistMode, PasswordCredential};
mod clipboard;
mod autocomplete;
use std::ops::Range;
use std::sync::Arc;

use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use gpui_kit::{prelude::FluentBuilder, StatefulInteractiveElement};
use alacritty_terminal::term::TermMode;
use bytes::Bytes;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{
    div, px, AppContext, Bounds, ClipboardItem, Context, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, ScrollDelta, ScrollEvent, ScrollHandle, Styled, Subscription, UTF16Selection, Window,
};
use parking_lot::Mutex;

use crate::backend::{
    BroadcastScope, FidoPromptKind, SessionStatus, TerminalAuthMethod, TerminalPrompt,
};
use crate::chrome::{
    render_compose_bar_localized, render_compose_popover_localized, render_connection_dialog,
    render_disconnected_notice, render_keyword_highlight_popover, render_osc52_read_prompt_modal,
    render_osc8_link_confirm_modal, render_prompt_modal, render_search_bar,
    render_selection_ai_overlay, render_terminal_context_menu, render_terminal_topbar,
    render_toolbar_overflow_popover, render_topbar_context_menu, AuthDialogUiProps,
    ComposePopoverKind, OverflowSubmenuKind, SessionLogAction, TerminalChromeAction,
    TerminalToolbarItem, TerminalToolbarLayout, HIGHLIGHT_COLOR_SWATCHES,
};
use crate::element::{TerminalElement, TerminalLayoutMetrics};
use crate::engine::{
    can_navigate_compose_bar_history, clamp_compose_bar_height, should_show_connection_dialog,
    visible_totp_fill_placements, ComposeBarHistoryDirection, HoverSpan, LinkModifier,
    TerminalSessionEntity, TotpFillPlacement,
};
use crate::input::{
    MouseEncoding, EncodedKeyAction, ImeState, KeyEncodingMode,
    TermMouseButton,
};

gpui_kit::actions!(terminal_canvas,[NativeTerminalTab,NativeTerminalBackTab,NativeTerminalEscape, NativeTerminalFind, NativeSearchClose]);
struct CanvasBindings;
impl gpui_kit::Global for CanvasBindings{}

pub struct SelectionAiAction(pub bool);
impl gpui_kit::Global for SelectionAiAction {}

/// The values entered in the SSH login dialog. The host resolves vault references.
pub struct TerminalLoginSelection {
    pub session_id:String,
    pub hostname:String,
    pub previous_username:String,
    pub port:u16,
    pub username:String,
    pub method:TerminalAuthMethod,
    pub key_id:Option<String>,
    pub identity_id:Option<String>,
    pub secret:String,
    pub remember:bool,
}

/// External hooks wired by the host application (`app/`).
mod network_tip;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NetworkTipAction { Show, Enable, Dismiss }

/// Individual edits are applied to the latest host record, never the
/// effective list that also includes the user's global highlight rules.
pub enum HostHighlightEdit {
    ToggleEnabled,
    Toggle(String),
    Delete(String),
    Color(String, String),
    Add(netcatty_domain::models::KeywordHighlightRule),
    Clear,
}

#[derive(Default, Clone)]
pub struct TerminalViewCallbacks {
    pub host_highlights: Option<std::rc::Rc<dyn Fn(&str, &gpui_kit::App)
        -> Option<(bool, Vec<crate::KeywordHighlightRule>)>>>,
    pub edit_host_highlights: Option<std::rc::Rc<dyn Fn(&str, HostHighlightEdit, &mut gpui_kit::App)
        -> Result<(), String>>>,
    pub hostname_copied: Option<std::rc::Rc<dyn Fn(&str, &gpui_kit::App)>>,
    pub network_tip: Option<std::rc::Rc<dyn Fn(Entity<TerminalSessionEntity>, NetworkTipAction, &mut gpui_kit::App)>>,
    pub render_toolbar_extras: Option<std::rc::Rc<dyn Fn(&str, f32, &gpui_kit::App) -> Option<gpui_kit::AnyElement>>>,
    pub canvas_menu_extras: Option<std::rc::Rc<dyn Fn(
        &str, crate::chrome::CanvasMenuState, gpui_kit::Hsla, &gpui_kit::App,
    ) -> Vec<crate::chrome::CanvasMenuAction>>>,
    pub on_font_zoom: Option<std::rc::Rc<dyn Fn(&str, crate::input::font_zoom::Zoom, &mut gpui_kit::App)>>,
    pub on_line_timestamps: Option<std::rc::Rc<dyn Fn(String, bool, &mut gpui_kit::App)>>,
    pub on_clipboard_image: Option<std::rc::Rc<dyn Fn(&str, Option<gpui_kit::Image>, &mut gpui_kit::App)>>,
    pub on_paste_confirmation:Option<std::rc::Rc<dyn Fn(gpui_kit::WeakEntity<TerminalView>,Option<u64>,&mut gpui_kit::App)>>,
    pub on_broadcast_scope:Option<std::rc::Rc<dyn Fn(&str,BroadcastScope,&mut gpui_kit::App)>>,
    pub on_file_drop: Option<std::rc::Rc<dyn Fn(&str, &[std::path::PathBuf], Option<&'static str>, &mut Window, &mut gpui_kit::App)>>,
    pub prompt_credentials: Option<std::rc::Rc<dyn Fn(&str,bool,&gpui_kit::App)->Vec<PasswordCredential>>>,
    pub saved_retry_password: Option<std::rc::Rc<dyn Fn(&str, &str, u16, &str, &gpui_kit::App) -> Option<String>>>,
    pub resolve_login:Option<std::rc::Rc<dyn Fn(TerminalLoginSelection,&mut gpui_kit::App)->Result<Option<netcatty_domain::ssh_login::SshLogin>,String>>>,
    pub completion_history: std::rc::Rc<std::cell::RefCell<Vec<netcatty_domain::completion_history::Entry>>>,
    /// Optional third-party plugin completion provider gated by `should_use_plugin_completion_provider_for_session` (`04e-003`).
    pub plugin_completion_provider: Option<Arc<dyn crate::autocomplete::PluginCompletionProvider>>,
    pub run_automation: Option<std::rc::Rc<dyn Fn(&str, &str, &mut gpui_kit::App) -> Result<(), String>>>,
    pub on_open_url: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Session-aware URL opener receiving `(session_id, url, open_internal, cx)` (`link_browser_internal`).
    pub on_open_url_for_session: Option<std::rc::Rc<dyn Fn(&str, String, bool, &mut gpui_kit::App)>>,
    pub on_toolbar_action: Option<Arc<dyn Fn(String, TerminalToolbarItem) + Send + Sync>>,
    pub on_session_log: Option<std::rc::Rc<dyn Fn(&str, SessionLogAction, &mut Window, &mut gpui_kit::App)>>,
    pub on_reconnect: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_enter_reconnect: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_disconnect: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Resolve the canvas action against the session's current owner when the menu opens.
    pub workspace_pane_close: Option<std::rc::Rc<dyn Fn(&str, &gpui_kit::App) -> Option<crate::chrome::WorkspacePaneClose>>>,
    pub on_close_pane: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_context_menu: Option<Arc<dyn Fn(String, Point<Pixels>) + Send + Sync>>,
    pub on_save_screen:Option<std::rc::Rc<dyn Fn(String,String,String,&mut Window,&mut gpui_kit::App)>>,
    /// Invoked when the user clicks the floating `"Ask AI"` selection overlay or
    /// context menu `"Add to Conversation"` with `(session_id, selected_text)`.
    pub on_ask_ai: Option<Arc<dyn Fn(String, String) + Send + Sync>>,
    /// Invoked when the user confirms the OSC 7 directory-tracking setup modal.
    pub on_osc7_setup: Option<std::rc::Rc<dyn Fn(&str, &mut Window, &mut gpui_kit::App)>>,
    /// Invoked when the user responds to an OSC 7337 external-editor confirmation modal.
    pub on_osc7337_decision: Option<
        std::rc::Rc<
            dyn Fn(
                &str,
                crate::engine::Osc7337ExternalEditorRequest,
                crate::engine::Osc7337Decision,
                &mut Window,
                &mut gpui_kit::App,
            ),
        >,
    >,
    /// Invoked when the user clicks a floating SSH companion RDP/VNC action button (`04c-057`).
    pub on_open_companion_desktop: Option<
        std::rc::Rc<
            dyn Fn(&str, crate::chrome::CompanionDesktopProtocol, &mut Window, &mut gpui_kit::App),
        >,
    >,
    /// Invoked when the user clicks Pause/Resume or Stop in the script recording indicator (`04b-118`, `10e2-153`).
    pub on_script_recording_action: Option<
        std::rc::Rc<
            dyn Fn(&str, crate::chrome::ScriptRecordingBarAction, &mut Window, &mut gpui_kit::App),
        >,
    >,
}

/// Which floating right-click context menu is currently open inside a `TerminalView`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalContextMenuKind {
    /// Right-click on the terminal canvas (`TerminalContextMenu.tsx`).
    Canvas,
    /// Right-click on the 32px topbar or floating speed-dial pill (`ToolbarCustomizeContextMenu`).
    Topbar,
    HostInfo,
}

/// Interactive GPUI View for a single terminal session pane.
pub struct TerminalView {
    /// A non-terminal workspace surface owns its own input and transport.
    pub embedded: Option<(gpui_kit::AnyView, Box<netcatty_domain::models::settings::SessionRestoreTab>)>,
    painted_images: Vec<Arc<gpui_kit::RenderImage>>,
    pub session: Entity<TerminalSessionEntity>,
    pub focus_handle: FocusHandle,
    pub toolbar_layout: TerminalToolbarLayout,
    /// Native popups already provide a title and do not expose workspace actions.
    pub standalone_popup: bool,
    pub show_close_button: bool,
    pub(crate) remeasure_after_split: bool,
    pub(crate) pane_workspace: Option<gpui_kit::WeakEntity<crate::workspace::SplitWorkspaceView>>,
    pub(crate) pane_magnified: Option<bool>,
    pub dimmed: bool,
    pub callbacks: TerminalViewCallbacks,
    completion: autocomplete::Completion,
    ime: ImeState,
    deferred_key: Option<Box<ime::DeferredKey>>,
    kitty_held: Vec<(gpui_kit::Keystroke,crate::engine::KeyRecipients)>,
    keyboard_focus_subscriptions:Vec<Subscription>,
    pub(crate) hidden_release: Option<gpui_kit::Task<()>>,
    changes_poll: Option<compose_changes::Poll>,
    wheel_scroll: scroll::WheelScroll,
    history_preview: Option<history_preview::Preview>,
    password_assist:password_assist::State,
    scrollbar: scrollbar::ScrollBar,
    last_changes: Option<compose_changes::Completed>,
    refresh_changes_on_show: bool,
    metrics: Arc<Mutex<TerminalLayoutMetrics>>,
    selecting: bool,
    selection_before_extension: Option<[(i32, usize); 2]>,
    selection_scroll: Option<selection_drag::DragScroll>,
    selection_hover: Option<(usize,usize)>,
    pending_auto_copy: Option<gpui_kit::Task<()>>,
    right_press: Option<pointer::RightPress>,
    middle_pressed: bool,
    reported_paste: Option<u64>,
    left_reported: bool,
    last_mouse_motion: Option<(MouseEncoding, usize, usize, Option<MouseButton>, gpui_kit::Modifiers)>,
    hovered_link: Option<HoverSpan>,
    pending_archive: Option<(Point<Pixels>, usize, crate::engine::archive_links::ArchiveLink)>,
    pending_link_click: Option<crate::engine::LinkActivation>,
    select_started:Option<std::time::Instant>,
    compact_actions_open: bool,
    overflow_menu_open: bool,
    overflow_submenu: Option<OverflowSubmenuKind>,
    compose_popover: Option<ComposePopoverKind>,
    compose_menu_anchor: Option<crate::chrome::ComposeMenuAnchor>,
    compose_popover_filter: Option<Entity<InputState>>,
    compose_popover_query: String,
    compose_pickers:crate::chrome::compose_picker::Pickers,
    compose_resize_drag: Option<(f32, f32)>,
    snippet_form: Option<snippets::ParameterForm>,
    quick_drag: Option<(String,Option<(String,bool)>)>,
    snippet_seed_pending: bool,
    toolbar_submenu: Option<(TerminalToolbarItem, netcatty_ui::overlay::MenuFocus)>,
    context_menu: Option<(TerminalContextMenuKind, Point<Pixels>)>,
    menu_focus: Option<(netcatty_ui::overlay::MenuFocus, ScrollHandle)>,
    // Real editable inputs lazily initialized with `Window` during first render when needed.
    search_input: Option<Entity<InputState>>,
    cursor_blink_timer:Option<gpui_kit::Task<()>>,
    connection_display: Option<crate::connection_clock::DisplayProgress>,
    connection_tick:Option<(std::time::Instant,gpui_kit::Task<()>)>,
    cursor_blink_position:Option<(usize,usize)>,
    cursor_blink_visible:bool,
    search_subscription: Option<Subscription>,
    focus_search_pending: bool,
    search_focus_token: u64,
    compose_input: Option<Entity<TextareaState>>,
    compose_input_generation: u64,
    compose_input_subscription: Option<Subscription>,
    compose_history_clear_version: u64,
    branch_enter_held: bool,
    staged_compose_selection: Option<std::ops::Range<usize>>,
    prompt_inputs: Vec<Entity<InputState>>,
    prompt_textarea: Option<Entity<TextareaState>>,
    prompt_revealed: Vec<bool>,
    prompt_signature: Option<String>,
    keyboard_challenge: Option<async_channel::Sender<Option<Vec<String>>>>,
    prompt_remember: bool,
    auth_method: TerminalAuthMethod,
    auth_selected_key_id: Option<String>,
    auth_selected_identity_id: Option<String>,
    auth_key_dropdown_open: bool,
    auth_identity_dropdown_open: bool,
    auth_submit_menu_open: bool,
    show_connection_logs: bool,
    connection_dialog_dismissed: bool,
    last_seen_status: SessionStatus,
    last_connection_attempt: u64,
    last_auto_notice: Option<String>,
    highlight_popover_open: bool,
    hl_label_input: Option<Entity<InputState>>,
    hl_pattern_input: Option<Entity<InputState>>,
    hl_selected_color: String,
    hl_error: Option<String>,
    overwrite_apply_to_rest: bool,
    overwrite_focus: FocusHandle,
    osc7_setup_focus: Option<[FocusHandle; 3]>,
    focus_overwrite_pending: bool,
    last_overwrite_respond: Option<std::rc::Weak<dyn Fn(crate::engine::ZmodemOverwriteAction, bool)>>,
    active_stats_hover: Option<crate::chrome::ServerStatsHoverCard>,
    stats_hover_task: Option<gpui_kit::Task<()>>,
    _input_subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DisconnectedNoticeMode { dialog: bool }
impl gpui_kit::Global for DisconnectedNoticeMode {}
impl DisconnectedNoticeMode {
    pub fn publish(value: &str, cx: &mut gpui_kit::App) {
        let next = Self { dialog: value == "dialog" };
        if cx.try_global::<Self>() != Some(&next) { cx.set_global(next); }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct HiddenTabs {
    enabled: bool,
    delay: std::time::Duration,
    skip_alt_screen: bool,
}
impl gpui_kit::Global for HiddenTabs {}
impl HiddenTabs {
    pub fn publish(settings: &netcatty_domain::models::TerminalSettings, cx: &mut gpui_kit::App) {
        let policy = Self {
            enabled: settings.hibernate_hidden_tabs,
            delay: std::time::Duration::from_secs(settings.hibernate_hidden_tabs_delay_sec.clamp(5, 600).into()),
            skip_alt_screen: settings.hibernate_skip_alt_screen,
        };
        let keep = settings.hibernate_keep_renderer_count.min(12) as usize;
        let changed = cx.try_global::<Self>() != Some(&policy);
        if changed {
            cx.set_global(policy);
        }
        if changed || cx.global::<WarmViews>().keep != keep {
            cx.default_global::<WarmViews>().keep = keep;
            cx.defer(WarmViews::trim);
        }
    }
}

#[derive(Default)]
struct WarmViews {
    keep: usize,
    // Most recently hidden first. The workspace alone owns each pane.
    entries: Vec<(gpui_kit::WeakEntity<TerminalView>, gpui_kit::WeakEntity<crate::workspace::SplitWorkspaceView>)>,
}
impl gpui_kit::Global for WarmViews {}

impl WarmViews {
    fn trim(cx: &mut gpui_kit::App) {
        let policy = *cx.global::<HiddenTabs>();
        let warm = cx.global_mut::<Self>();
        let mut slots = warm.keep;
        let mut entries = std::mem::take(&mut warm.entries);
        if !policy.enabled { return; }
        let mut parked_any = false;
        entries.retain(|(weak, owner)| {
            let (Some(pane), Some(ws)) = (weak.upgrade(), owner.upgrade()) else { return false };
            let view = pane.read(cx);
            let session = view.session.read(cx);
            if !view.can_release_window(cx) || session.pane_focused_in_active_window { return false; }
            if session.status == SessionStatus::Connected && slots > 0 {
                slots -= 1;
                return true;
            }
            ws.update(cx, |ws, cx| {
                let view = pane.read(cx);
                ws.park(view.session.read(cx).session_id.clone(), pane.entity_id(), view);
            });
            parked_any = true;
            false
        });
        cx.global_mut::<Self>().entries = entries;
        if parked_any {
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            unsafe {
                extern "C" {
                    fn malloc_trim(pad: usize) -> std::ffi::c_int;
                }
                let _ = malloc_trim(0);
            }
        }
    }
}

fn eligible_remote(protocol: &str, searching: bool, transferring: bool) -> bool {
    matches!(protocol, "ssh" | "telnet" | "mosh" | "et" | "local") && !searching && !transferring
}


mod lifecycle;
mod input_handlers;
mod chrome_actions;
mod chrome_overlays;
mod render_view;
mod ime;

#[cfg(test)]
#[path = "view/view_tests.rs"]
mod view_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod image_hibernate_tests;
