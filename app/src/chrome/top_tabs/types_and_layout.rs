use super::*;

pub(crate) struct TabAvatar {
    pub endpoint: Option<String>,
    pub protocol:Option<crate::model::HostProtocol>,
    pub appearance:Option<HostAvatarOverride>,
    pub shell:Option<ShellIcon>,
    pub agent:Option<(&'static str, netcatty_terminal::session_title::Activity)>,
    pub pane_count: usize,
    pub is_workspace: bool,
    pub has_activity: bool,
    pub inline_rename_field: Option<Entity<gpui_kit::component::input::InputState>>,
}

/// Match TopTabItems.formatSessionTopTabTooltip. Never derive an endpoint from
/// a mutable tab title or from a saved host edited after this connection opened.
pub(crate) fn session_tab_endpoint(
    protocol: &str,
    transport: Option<&netcatty_domain::models::settings::SessionSshTransport>,
    target: &netcatty_domain::models::settings::SessionNetworkTarget,
) -> Option<String> {
    if !matches!(protocol, "ssh" | "telnet") || target.hostname.is_empty()
        || transport.is_some_and(|t| t.mosh_enabled == Some(true) || t.et_enabled == Some(true))
    {
        return None;
    }
    let mut text = String::new();
    if !target.username.is_empty() {
        text.push_str(&target.username);
        text.push('@');
    }
    text.push_str(&target.hostname);
    if let Some(port) = target.port.filter(|port| *port != 0) {
        text.push(':');
        text.push_str(&port.to_string());
    }
    Some(text)
}

pub(super) struct SessionEndpointTooltip {
    pub address: SharedString,
    pub tokens: netcatty_ui::prelude::UiTokens,
}

impl Render for SessionEndpointTooltip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens;
        div()
            .debug_selector(|| "session-tab-endpoint-tooltip".into())
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(384.)))
            .whitespace_normal()
            .rounded(px(6.)).border_1().border_color(t.border.alpha(0.60))
            .bg(t.popover.alpha(0.95)).text_color(t.foreground)
            .shadow(t.popover_shadow()).px(px(10.)).py(px(6.))
            .font_family(crate::theme::MONO_FONT_FAMILY)
            .font_weight(FontWeight::MEDIUM).text_size(px(11.)).line_height(px(11.))
            .child(self.address.clone())
    }
}


/// Prefix for editor top-tab IDs (`active_tab_id = format!("{EDITOR_TAB_ID_PREFIX}{id}")`).
pub const EDITOR_TAB_ID_PREFIX: &str = "editor:";

/// Tab cycling includes the entire strip; only the first nine targets have numbers.
pub fn tab_navigation_targets<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    shell_only: bool,
    show_sftp: bool,
) -> impl Iterator<Item = &'a str> {
    let mut seen = std::collections::HashSet::new();
    (!shell_only).then_some(VAULT_TAB_ID).into_iter()
        .chain((!shell_only && show_sftp).then_some(SFTP_TAB_ID))
        .chain(ids)
        .filter(move |id| seen.insert(*id))
}

pub fn shortcut_tabs<'a>(ids: impl IntoIterator<Item=&'a str>, shell_only: bool, show_sftp: bool) -> Vec<String> {
    tab_navigation_targets(ids, shell_only, show_sftp).take(9).map(str::to_owned).collect()
}

pub(super) fn tab_icon(icon: impl IntoElement, number: Option<usize>, tokens: &NetcattyTokens) -> AnyElement {
    let Some(number) = number else { return icon.into_any_element(); };
    div().relative().flex_none().flex().items_center().justify_center()
        .child(div().invisible().flex().child(icon))
        .child(div().absolute().inset_0().flex().items_center().justify_center()
            .child(div()
                .debug_selector(move || format!("tab-shortcut-{number}"))
                .size(px(14.)).flex_none().flex().items_center().justify_center()
                .rounded(px(4.)).bg(tokens.top_tabs_fg.alpha(0.12)).text_color(tokens.top_tabs_muted)
                .font_family(crate::theme::MONO_FONT_FAMILY).text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD).child(number.to_string())))
        .into_any_element()
}

pub(crate) fn local_os_distro(os: &str) -> &'static str {
    match os {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

/// Priority #4 (`TopTabItems.tsx:136-145`, `shell-120`): session tab renders the
/// custom host icon or custom icon color override when not superseded by Log,
/// coding-agent activity, Serial USB badge, or Local shell icon.
pub(crate) fn session_tab_uses_custom_host_icon(tab: &WorkTabItem, avatar: &TabAvatar) -> bool {
    if tab.kind == WorkTabKind::Log
        || avatar.agent.is_some()
        || avatar.protocol == Some(crate::model::HostProtocol::Serial)
        || tab.kind == WorkTabKind::Local
        || avatar.protocol == Some(crate::model::HostProtocol::Local)
    {
        return false;
    }
    avatar
        .appearance
        .is_some_and(|a| a.custom_icon.is_some() || a.custom_color_hex.is_some())
}

pub(super) fn render_session_tab_icon(
    tab: &WorkTabItem,
    avatar: &TabAvatar,
    is_active: bool,
    tokens: &NetcattyTokens,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
) -> AnyElement {
    use crate::chrome::distro_avatar::lookup_distro;
    use crate::chrome::protocol_visuals::AMBER_500;
    use crate::model::HostProtocol;

    let icon_px = sizing.top_tab_icon_size();
    let avatar_px = sizing.top_tab_avatar_size();
    let badge_icon_px = (icon_px - 4.0).max(10.0);

    if tab.kind == WorkTabKind::Log {
        return Icon::new(IconName::FileText)
            .size(px(icon_px))
            .text_color(if is_active {
                tokens.primary
            } else {
                tokens.top_tabs_muted
            })
            .into_any_element();
    }
    if let Some((agent, phase)) = avatar.agent {
        return coding_agent_icon(&tab.id, agent, phase, tokens, avatar_px);
    }
    if avatar.protocol == Some(HostProtocol::Serial) {
        let id = tab.id.clone();
        return div()
            .debug_selector(move || format!("tab-serial-icon-{id}"))
            .size(px(avatar_px))
            .flex_shrink_0()
            .rounded(px(4.0))
            .bg(Hsla::from(rgb(AMBER_500)).alpha(0.15))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::Usb)
                    .size(px(badge_icon_px))
                    .text_color(rgb(AMBER_500)),
            )
            .into_any_element();
    }
    if tab.kind == WorkTabKind::Local || avatar.protocol == Some(HostProtocol::Local) {
        if let Some(icon) = avatar.shell {
            let id = tab.id.clone();
            return div()
                .debug_selector(move || format!("tab-local-shell-svg-{id}"))
                .size(px(avatar_px))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(icon.render_sized(tokens.resolved_mode.as_gpui_mode(), avatar_px))
                .into_any_element();
        }
        let local_os = local_os_distro(std::env::consts::OS);
        if lookup_distro(local_os).is_some_and(|spec| spec.logo_path.is_some()) {
            return render_host_distro_badge_with_override(
                Some(local_os),
                Some("local"),
                None,
                AvatarSize::Custom(avatar_px.round() as u16),
            )
            .into_any_element();
        }
        let id = tab.id.clone();
        return div()
            .debug_selector(move || format!("tab-local-fallback-{id}"))
            .size(px(avatar_px))
            .flex_shrink_0()
            .rounded(px(4.0))
            .bg(tokens.primary.alpha(0.15))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::SquareTerminal)
                    .size(px(badge_icon_px))
                    .text_color(tokens.primary),
            )
            .into_any_element();
    }

    let fallback_distro = match tab.kind {
        WorkTabKind::Rdp => Some("windows"),
        WorkTabKind::Vnc => Some("linux"),
        _ => None,
    };
    let resolved_distro = tab
        .distro
        .as_deref()
        .filter(|d| !d.is_empty())
        .or(fallback_distro);
    let has_custom_appearance = session_tab_uses_custom_host_icon(tab, avatar);
    let has_distro_logo = resolved_distro
        .and_then(lookup_distro)
        .is_some_and(|spec| spec.logo_path.is_some());
    if has_custom_appearance || has_distro_logo {
        return render_host_distro_badge_with_override(
            resolved_distro,
            avatar.protocol.map(|p| p.as_str()),
            avatar.appearance,
            AvatarSize::Custom(avatar_px.round() as u16),
        )
        .into_any_element();
    }
    if tab.host_id.is_some() || avatar.protocol.is_some() {
        let id = tab.id.clone();
        return div()
            .debug_selector(move || format!("tab-remote-fallback-{id}"))
            .size(px(avatar_px))
            .flex_shrink_0()
            .rounded(px(4.0))
            .bg(tokens.primary.alpha(0.15))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::Server)
                    .size(px(badge_icon_px))
                    .text_color(tokens.primary),
            )
            .into_any_element();
    }
    Icon::new(IconName::Terminal)
        .size(px(badge_icon_px))
        .text_color(if is_active {
            tokens.primary
        } else {
            tokens.top_tabs_muted
        })
        .into_any_element()
}

/// Window-space bounds of the session tab tiles, rebuilt on every top tab bar layout.
/// Used to resolve the insertion target of a pane dragged up from the terminal
/// (Electron `getTopTabInsertionTarget`).
#[derive(Default)]
pub(crate) struct TopTabBounds {
    pub(super) window_width: Cell<Pixels>,
    pub(super) tiles: std::cell::RefCell<Vec<(String, Bounds<Pixels>)>>,
}
impl Global for TopTabBounds {}

impl TopTabBounds {
    pub(super) fn record(&self, tab_id: &str, bounds: Bounds<Pixels>) {
        let mut tiles = self.tiles.borrow_mut();
        if let Some(slot) = tiles.iter_mut().find(|(id, _)| id == tab_id) {
            slot.1 = bounds;
        } else {
            tiles.push((tab_id.to_owned(), bounds));
        }
    }

    /// Drop tiles that are no longer rendered.
    pub(super) fn retain(&self, live: &[String]) {
        self.tiles.borrow_mut().retain(|(id, _)| live.iter().any(|other| other == id));
    }

    /// Electron `getTopTabInsertionTarget`: first tile whose midpoint is at or right of the
    /// pointer inserts before it, otherwise after it while the pointer is still inside the
    /// tile; past the last tile inserts after the last one.
    pub(crate) fn insertion_target(&self, position: Point<Pixels>, height: f32) -> Option<(String, bool)> {
        // X11 keeps delivering captured pointer events beyond the source window.
        if !(px(0.)..=self.window_width.get()).contains(&position.x)
            || !(px(0.)..=px(height)).contains(&position.y)
        {
            return None;
        }
        let mut tiles = self.tiles.borrow().clone();
        tiles.sort_by(|a, b| {
            f32::from(a.1.origin.x)
                .partial_cmp(&f32::from(b.1.origin.x))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let x = f32::from(position.x);
        for (id, bounds) in tiles.iter() {
            let left = f32::from(bounds.origin.x);
            let width = f32::from(bounds.size.width);
            if x <= left + width / 2.0 {
                return Some((id.clone(), false));
            }
            if x <= left + width {
                return Some((id.clone(), true));
            }
        }
        tiles.last().map(|(id, _)| (id.clone(), true))
    }
}

/// Insertion target of a pane drag released over the top tab bar.
pub(crate) fn pane_insertion_target(cx: &App, position: Point<Pixels>) -> Option<(String, bool)> {
    cx.try_global::<TopTabBounds>()?.insertion_target(position, titlebar_height(cx))
}

#[derive(Default, Clone)]
pub(super) struct TopTabDragHover {
    pub(super) dragged_id: Option<String>,
    pub(super) hover: Option<(String, bool)>,
}
impl Global for TopTabDragHover {}

impl TopTabDragHover {
    /// TopTabs.tsx tabShiftStyles. Resolve against the live order once per
    /// frame so closing a tab mid-drag cannot shift an unrelated sibling.
    pub(super) fn sibling_shift(&self, order: &[String]) -> Option<(std::ops::Range<usize>, Pixels)> {
        let source = self.dragged_id.as_ref()?;
        let (target, after) = self.hover.as_ref()?;
        let from = order.iter().position(|id| id == source)?;
        let slot = order.iter().position(|id| id == target)? + usize::from(*after);
        Some(if from < slot {
            (from + 1..slot, px(-8.))
        } else {
            (slot..from, px(8.))
        })
    }
}

pub(crate) fn dragging_tab(cx: &App) -> bool {
    cx.has_active_drag() && cx.try_global::<TopTabDragHover>().is_some_and(|h| h.dragged_id.is_some())
}

pub(crate) fn cancel_tab_drag(window: &mut Window, cx: &mut App) {
    if dragging_tab(cx) {
        cx.set_global(TopTabDragHover::default());
        cx.stop_active_drag(window);
    }
}

/// Official `EditorTopTab` model (`components/top-tabs/TopTabItems.tsx:648-795`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorTopTabItem {
    pub id: String,
    pub file_name: String,
    pub tooltip: String,
    pub path: String,
    pub detached: bool,
    pub dirty: bool,
}

/// Official `CODE_EXTENSIONS_RE` from `TopTabItems.tsx:55`.
pub fn is_code_file_extension(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower == "dockerfile" || lower == "makefile" {
        return true;
    }
    let Some((_, ext)) = lower.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext,
        "js" | "jsx"
            | "ts"
            | "tsx"
            | "py"
            | "rb"
            | "go"
            | "rs"
            | "c"
            | "cpp"
            | "cs"
            | "java"
            | "php"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "lua"
            | "r"
            | "scala"
            | "swift"
            | "kt"
            | "html"
            | "css"
            | "scss"
            | "less"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "sql"
            | "graphql"
            | "gql"
            | "md"
            | "mdx"
            | "conf"
            | "ini"
            | "env"
            | "tf"
            | "hcl"
            | "dockerfile"
    )
}

/// Official `sessionStatusDot` geometry & ring (`TopTabItems.tsx:208-226`):
/// `h-2 w-2 rounded-full ring-2` + `0 0 0 2px color-mix(in srgb, var(--top-tabs-active-bg) 60%, transparent)`.
pub const SESSION_STATUS_DOT_SIZE: f32 = 8.0;
pub const SESSION_STATUS_DOT_RADIUS: f32 = SESSION_STATUS_DOT_SIZE / 2.0;
pub const SESSION_STATUS_DOT_RING_PX: f32 = 2.0;
pub const SESSION_STATUS_DOT_RING_ALPHA: f32 = 0.60;

/// Official Tailwind color hex for each session status (`TopTabItems.tsx:209-213`):
/// connected `bg-emerald-400`, connecting `bg-amber-400`, disconnected `bg-rose-500`.
pub const fn session_status_dot_hex(status: SessionStatus) -> u32 {
    match status {
        SessionStatus::Connected => EMERALD_400,
        SessionStatus::Connecting => AMBER_400,
        SessionStatus::Disconnected => ROSE_500,
    }
}

pub fn session_status_dot_color(status: SessionStatus) -> Hsla {
    rgb(session_status_dot_hex(status)).into()
}

pub fn session_status_dot_ring_shadow(tokens: &NetcattyTokens) -> BoxShadow {
    BoxShadow::new(
        px(0.0),
        px(0.0),
        tokens.top_tabs_active_bg.alpha(SESSION_STATUS_DOT_RING_ALPHA),
    )
    .spread_radius(px(SESSION_STATUS_DOT_RING_PX))
}

pub(super) fn render_session_status_dot(
    tab_id: &str,
    status: SessionStatus,
    has_activity: bool,
    tokens: &NetcattyTokens,
) -> impl IntoElement {
    let dot = div()
        .w(px(SESSION_STATUS_DOT_SIZE))
        .h(px(SESSION_STATUS_DOT_SIZE))
        .flex_shrink_0()
        .rounded(px(SESSION_STATUS_DOT_RADIUS))
        .bg(session_status_dot_color(status))
        .shadow(vec![session_status_dot_ring_shadow(tokens)]);
    if !has_activity {
        return dot.into_any_element();
    }
    let selector_id = tab_id.to_owned();
    let pulse = dot
        .with_animation(
            SharedString::from(format!("session-activity-breathe-{tab_id}")),
            Animation::new(Duration::from_millis(1400)).repeat(),
            |el, delta| {
                let pulse = (1.0 - (delta * std::f32::consts::TAU).cos()) * 0.5;
                let size = SESSION_STATUS_DOT_SIZE * (1.0 + 0.1 * pulse);
                el.w(px(size))
                    .h(px(size))
                    .rounded(px(size * 0.5))
                    .opacity(1.0 - 0.82 * pulse)
            },
        );
    // The CSS transform scales only the inner dot. Keep the same 8px slot
    // throughout the pulse so the workspace title and badge never shift.
    div()
        .debug_selector(move || format!("tab-activity-dot-{selector_id}"))
        .size(px(SESSION_STATUS_DOT_SIZE))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(pulse)
        .into_any_element()
}

/// Width of each compact root tab (`Vaults`, `SFTP`) when on a work/terminal tab.
pub(super) const COMPACT_ROOT_TAB_WIDTH: f32 = 30.0;
/// Approximate width of expanded root tabs (`Vaults` + `SFTP`) when on Vault/SFTP root tab.
pub(super) const EXPANDED_ROOT_TABS_WIDTH: f32 = 166.0;
/// Official `top-tab-root-label` max-width (`4.5rem` = 72px) and transition duration (`220ms`).
#[allow(dead_code)]
pub(super) const ROOT_TAB_LABEL_MAX_W: f32 = 72.0;
pub(super) const ROOT_TAB_COMPACT_ANIM_MS: u64 = 220;
pub(super) const UTILITY_BUTTON_SIZE: f32 = 28.0;
/// Official permanent drag-handle spacer (`min-w-[20px]` in `TopTabs.tsx:1294`) separating
/// the tab scroll viewport from the overflow menu and right utility controls.
pub const TOP_TABS_MIN_DRAG_SPACER_PX: f32 = 20.0;
/// Official edge fade width (`--tab-fade-left/right: min(2.25rem, 25%)` = 36px in `index.css:738-743`).
pub const TOP_TABS_FADE_WIDTH_PX: f32 = 36.0;
/// Official macOS trailing right drag shim (`w-2` = 8px in `TopTabs.tsx:1379`).
pub const TOP_TABS_MAC_RIGHT_SHIM_PX: f32 = 8.0;
/// Width of the `TopTabOverflowMenu` trigger (`w-5` = 20px in `TopTabOverflowMenu.tsx:51`).
pub(super) const OVERFLOW_TRIGGER_WIDTH_PX: f32 = 20.0;
/// Right utility cluster width at default sizing: 6 buttons × 28px + 5 × 2px gaps = 178px.
#[allow(dead_code)]
pub(super) const RIGHT_UTILITY_CLUSTER_WIDTH_PX: f32 = 178.0;
/// Width of each Linux/Windows window caption button (`2.5rem` = 40px in `index.css`).
pub(super) const WINDOW_CONTROL_WIDTH: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopTabsOverflowLayout {
    pub has_overflow: bool,
    pub can_scroll_left: bool,
    pub can_scroll_right: bool,
    pub available_tab_width: f32,
}

/// Pure layout computation determining whether open work tabs overflow the scroll viewport,
/// always preserving the permanent `>= 20px` drag-handle gap before `#top-tabs-transfers`.
#[allow(dead_code, clippy::too_many_arguments)]
pub fn compute_top_tabs_overflow(
    viewport_width: f32,
    left_padding: f32,
    root_tabs_compact: bool,
    show_sftp_tab: bool,
    show_host_tree_chrome: bool,
    gutter_w: f32,
    show_window_controls: bool,
    tab_count: usize,
    scroll_offset_x: f32,
    scroll_max_x: f32,
) -> TopTabsOverflowLayout {
    compute_top_tabs_overflow_for(
        viewport_width,
        left_padding,
        root_tabs_compact,
        show_sftp_tab,
        show_host_tree_chrome,
        gutter_w,
        show_window_controls,
        tab_count,
        scroll_offset_x,
        scroll_max_x,
        netcatty_ui::chrome_sizing::UiChromeSizing::default(),
    )
}

/// Pure layout computation with dynamic chrome sizing so enlarged tabs and utility
/// buttons never oscillate around the Add/overflow threshold.
#[allow(clippy::too_many_arguments)]
pub fn compute_top_tabs_overflow_for(
    viewport_width: f32,
    left_padding: f32,
    root_tabs_compact: bool,
    show_sftp_tab: bool,
    show_host_tree_chrome: bool,
    gutter_w: f32,
    show_window_controls: bool,
    tab_count: usize,
    scroll_offset_x: f32,
    scroll_max_x: f32,
    sizing: netcatty_ui::chrome_sizing::UiChromeSizing,
) -> TopTabsOverflowLayout {
    let utility_btn_w = sizing.utility_button_size();
    let root_count = if show_sftp_tab { 2.0 } else { 1.0 };
    let root_w = root_count * if root_tabs_compact {
        COMPACT_ROOT_TAB_WIDTH.max(sizing.top_tab_icon_size() + 16.0)
    } else {
        (EXPANDED_ROOT_TABS_WIDTH / 2.0) + (sizing.root_tab_label_max_width() - 72.0).max(0.0)
    };
    let host_tree_btn_w = if show_host_tree_chrome {
        utility_btn_w
    } else {
        0.0
    };
    let right_utility_cluster_w = 6.0 * utility_btn_w + 5.0 * 2.0;
    let right_chrome_w = right_utility_cluster_w
        + if show_window_controls {
            10.0 + WINDOW_CONTROL_WIDTH * 3.0
        } else {
            12.0 + TOP_TABS_MAC_RIGHT_SHIM_PX
        };
    let available = (viewport_width
        - left_padding
        - root_w
        - host_tree_btn_w
        - gutter_w
        - TOP_TABS_MIN_DRAG_SPACER_PX
        - right_chrome_w)
        .max(0.0);
    // Estimate tabs + "+" button width at minimum tab width so overflow activates cleanly
    // even on frame 1 before `ScrollHandle::max_offset` settles.
    let tab_min_w = TOP_TAB_MIN_WIDTH + sizing.tab_extra_width();
    let estimated_content_w = (tab_count as f32) * tab_min_w + utility_btn_w;
    let scrolled_left_px = (-scroll_offset_x).max(0.0);
    let max_x = scroll_max_x.max(0.0);
    let has_overflow = max_x > 1.0 || (tab_count > 0 && estimated_content_w > available);
    let can_scroll_left = scrolled_left_px > 1.0;
    let can_scroll_right = (max_x > 1.0 && scrolled_left_px < max_x - 1.0)
        || (max_x <= 1.0 && tab_count > 0 && estimated_content_w > available);

    TopTabsOverflowLayout {
        has_overflow,
        can_scroll_left,
        can_scroll_right,
        available_tab_width: if has_overflow {
            (available - OVERFLOW_TRIGGER_WIDTH_PX).max(0.0)
        } else {
            available
        },
    }
}

/// Move the dragged tab to the indicated side of a visible tab.
pub fn reorder_tabs_in_place(ids: &mut Vec<String>, dragged: &str, target: &str, after: bool) -> bool {
    let (Some(from), Some(to)) = (ids.iter().position(|id| id == dragged), ids.iter().position(|id| id == target)) else { return false; };
    if from == to { return false; }
    let insert = to + usize::from(after) - usize::from(from < to);
    if from == insert { return false; }
    let item = ids.remove(from);
    ids.insert(insert, item);
    true
}

/// Drag-and-drop payload for reordering work tabs in `TopTabs`.
#[derive(Clone, Debug)]
pub(crate) struct TopTabDrag {
    pub(crate) tab_id: String,
    pub(super) title: String,
    pub(super) bg: Hsla,
    pub(super) fg: Hsla,
    pub(super) border: Hsla,
}

impl Render for TopTabDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(TOP_TAB_HEIGHT))
            .max_w(px(180.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(self.bg.alpha(0.92))
            .border_1()
            .border_color(self.border)
            .text_color(self.fg)
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(self.title.clone())
    }
}

/// Drag preview of a top tab. Electron's native drag image is an opaque snapshot of the whole
/// tab at its original size with the grab point under the cursor; GPUI cannot snapshot an
/// element, so the preview is a tab-sized box in the dragged tab's own background carrying its
/// title (the tab icon, status dot and close button are not part of it).
pub(super) struct TopTabDragGhost {
    pub(super) drag: TopTabDrag,
    pub(super) width: Option<f32>,
}

impl Render for TopTabDragGhost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut chip = div()
            .h(px(TOP_TAB_HEIGHT))
            .max_w(px(180.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(self.drag.bg)
            .text_color(self.drag.fg)
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(self.drag.title.clone());
        if let Some(width) = self.width {
            chip = chip.w(px(width));
        }
        chip
    }
}

/// Official leading horizontal padding in `TopTabs.tsx:1158`:
/// `paddingLeft: isMacClient && !isWindowFullscreen ? 76 : 12`.
pub const fn top_tabs_left_padding(is_macos: bool, is_fullscreen: bool) -> f32 {
    if is_macos && !is_fullscreen {
        TOP_TABS_MAC_LEFT_PADDING
    } else {
        TOP_TABS_LEFT_PADDING
    }
}

/// Compute the horizontal spacer between the host-tree toggle button and the
/// first session tab so tabs align flush with the terminal pane's left edge
/// at `x = host_tree_width` (mirrors `computeHostTreeTabGutter` in `TopTabs.tsx`).
pub fn host_tree_tab_gutter_width_for(
    show_host_tree_chrome: bool,
    sidebar_open: bool,
    left_padding: f32,
    host_tree_width: f32,
    show_sftp_tab: bool,
) -> f32 {
    if !show_host_tree_chrome || !sidebar_open {
        return 0.0;
    }
    let left_cluster_right = left_padding + COMPACT_ROOT_TAB_WIDTH * (if show_sftp_tab { 2.0 } else { 1.0 }) + UTILITY_BUTTON_SIZE;
    (host_tree_width - left_cluster_right).max(0.0)
}

#[allow(dead_code)]
pub fn host_tree_tab_gutter_width(
    show_host_tree_chrome: bool,
    sidebar_open: bool,
    left_padding: f32,
) -> f32 {
    host_tree_tab_gutter_width_for(
        show_host_tree_chrome,
        sidebar_open,
        left_padding,
        HOST_TREE_DEFAULT_WIDTH,
        true,
    )
}

#[derive(Debug, Clone)]
pub enum TopTabsAction {
    ToggleSidebar,
    AppendHost { workspace_id: String, host_id: String },
    SelectTab(String),
    CopyTab(String),
    CloseTab(String),
    CommitInlineRename,
    CancelInlineRename,
    SelectEditorTab(String),
    CloseEditorTab(String),
    ReorderTab {
        dragged_id: String,
        target_id: String,
        after: bool,
    },
    OpenTabContextMenu {
        anchor: Point<Pixels>,
        tab_id: String,
        tab_index: usize,
        total_tabs: usize,
    },
    ToggleTabOverflowMenu,
    OpenQuickSwitcher,
    ToggleTransferCenter,
    ToggleAiPanel,
    ToggleSyncPopover,
    ToggleLockApp,
    ToggleQuickControls,
    OpenSettings,
}


pub(crate) struct RemoveDragArea(pub bool);
impl Global for RemoveDragArea {}

impl RemoveDragArea {
    // Electron only collapses the toolbar on Windows, where the caption
    // controls and tab hit targets move all the way to the screen edge.
    #[allow(dead_code)]
    pub(super) fn height(&self, windows: bool) -> f32 {
        if self.0 && windows { TOP_TAB_HEIGHT } else { TOP_TABS_HEIGHT }
    }
}

pub(crate) fn titlebar_height(cx: &App) -> f32 {
    let remove_drag = cx
        .try_global::<RemoveDragArea>()
        .is_some_and(|area| area.0);
    netcatty_ui::chrome_sizing::GlobalUiChromeSizing::current(cx)
        .top_bar_height(remove_drag, cfg!(target_os = "windows"))
}
