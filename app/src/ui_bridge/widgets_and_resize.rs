use super::*;

impl RenderOnce for NcRegisteredInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = if self.masked {
            UiInputRegistry::ensure_masked(&self.key, &self.initial, &self.placeholder, window, cx)
        } else {
            UiInputRegistry::ensure(&self.key, &self.initial, &self.placeholder, window, cx)
        };

        let mut input = NcInput::new(&state, &self.tokens)
            .size(self.size)
            .monospace(self.monospace)
            .disabled(self.disabled)
            .error(self.error)
            .cleanable(self.cleanable)
            .mask_toggle(self.mask_toggle);
        if let Some(label) = self.aria_label {
            input = input.aria_label(label);
        }

        if let Some(icon) = self.leading_icon {
            input = input.leading_icon(icon);
        }
        if let Some(trailing) = self.trailing {
            input = input.trailing(trailing);
        }
        input
    }
}

/// Zero-plumbing TRUE multi-line textarea backed by `TextareaState` (preserves `\n`!).
#[derive(IntoElement)]
#[allow(dead_code)]
pub struct NcRegisteredTextarea {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) placeholder: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) min_height_px: f32,
    pub(super) max_height_px: Option<f32>,
    pub(super) monospace: bool,
    pub(super) disabled: bool,
    pub(super) error: bool,
}

#[allow(dead_code)]
impl NcRegisteredTextarea {
    pub fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            placeholder: placeholder.into(),
            tokens: *tokens,
            min_height_px: 84.0,
            max_height_px: None,
            monospace: false,
            disabled: false,
            error: false,
        }
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = height_px.max(48.0);
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = Some(height_px.max(self.min_height_px));
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }
}

impl RenderOnce for NcRegisteredTextarea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let state = UiInputRegistry::ensure_textarea(
            &self.key,
            &self.initial,
            &self.placeholder,
            window,
            cx,
        );
        let border_col = if self.error { t.destructive } else { t.input };
        let inner_h = (self.min_height_px - 16.0).max(36.0);

        div()
            .w_full()
            .min_h(px(self.min_height_px))
            .when_some(self.max_height_px, |this, max_h| this.max_h(px(max_h)))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border_col)
            .bg(t.background)
            .text_size(px(13.0))
            .text_color(t.foreground)
            .when(self.monospace, |this| this.font_family(MONO_FONT_FAMILY))
            .when(self.disabled, |this| this.opacity(0.5))
            .child(
                Textarea::new(&state)
                    .appearance(false)
                    .bordered(false)
                    .disabled(self.disabled)
                    .h(px(inner_h)),
            )
    }
}

/// Zero-plumbing Monaco-grade code editor backed by `EditorState` (Tree-sitter highlighting,
/// line numbers, folding, search/replace, true `\n` preservation).
#[derive(IntoElement)]
#[allow(dead_code)]
pub struct NcRegisteredCodeEditor {
    pub(super) key: SharedString,
    pub(super) initial: SharedString,
    pub(super) language: SharedString,
    pub(super) tokens: UiTokens,
    pub(super) line_number: bool,
    pub(super) min_height_px: f32,
    pub(super) borderless: bool,
}

#[allow(dead_code)]
impl NcRegisteredCodeEditor {
    pub fn new(
        key: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        language: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            key: key.into(),
            initial: initial.into(),
            language: language.into(),
            tokens: *tokens,
            line_number: true,
            min_height_px: 200.0,
            borderless: false,
        }
    }

    pub fn line_number(mut self, show: bool) -> Self {
        self.line_number = show;
        self
    }

    pub fn min_h(mut self, height_px: f32) -> Self {
        self.min_height_px = height_px.max(80.0);
        self
    }

    pub fn borderless(mut self, borderless: bool) -> Self {
        self.borderless = borderless;
        self
    }
}

impl RenderOnce for NcRegisteredCodeEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let state = UiInputRegistry::ensure_code_editor(
            &self.key,
            &self.initial,
            &self.language,
            self.line_number,
            window,
            cx,
        );
        div()
            .w_full()
            .flex_1()
            .min_h(px(self.min_height_px))
            .when(!self.borderless, |this| {
                this.rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.input)
                    .bg(t.background)
            })
            .overflow_hidden()
            .child(
                Editor::new(&state)
                    .appearance(false)
                    .bordered(false)
                    .h_full(),
            )
    }
}

// ---------------------------------------------------------------------------
// Root-Window-Captured Resize Drag Coordinator (`ActiveResizeDrag`)
// ---------------------------------------------------------------------------

pub const VAULT_SIDEBAR_MIN_W: f32 = 56.0;
pub const VAULT_SIDEBAR_MAX_W: f32 = 320.0;
pub const VAULT_ASIDE_MIN_W: f32 = 320.0;
pub const SNIPPETS_PANEL_WIDTH_KEY: &str = "netcatty_snippets_panel_width_v1";
/// Electron `components/PortForwardingNew.tsx:983`: the port forwarding panels are `w-[360px]`.
pub const PORT_FORWARDING_PANEL_DEFAULT_WIDTH: f32 = 360.0;
/// Electron `infrastructure/config/storageKeys.ts:37`.
pub const PORT_FORWARDING_PANEL_WIDTH_KEY: &str = "netcatty_port_forwarding_panel_width_v1";
/// `PluginVaultAISidebar` resize width constraints (`MIN 320`, `DEFAULT 400`, `MAX 680`).
pub const PLUGIN_AI_SIDEBAR_MIN_WIDTH: f32 = 320.0;
pub const PLUGIN_AI_SIDEBAR_DEFAULT_WIDTH: f32 = 400.0;
pub const PLUGIN_AI_SIDEBAR_MAX_WIDTH: f32 = 680.0;

pub const PLUGIN_AI_WIDTH_KEY: &str = "netcatty:plugin-ai-sidebar-width";
pub const VAULT_ASIDE_MAX_W: f32 = 720.0;
pub const NOTES_SIDEBAR_MIN_W: f32 = 160.0;
pub const NOTES_SIDEBAR_MAX_W: f32 = 520.0;
/// Electron `NOTES_TREE_DEFAULT_WIDTH` (`components/notes/NotesManager.tsx:121`).
pub const NOTES_SIDEBAR_DEFAULT_W: f32 = 300.0;
/// Electron `STORAGE_KEY_VAULT_NOTES_TREE_WIDTH` (`infrastructure/config/storageKeys.ts:75`);
/// written on drag end only, like `useStoredNumber`'s explicit `persist()`.
pub const NOTES_SIDEBAR_WIDTH_KEY: &str = "netcatty_vault_notes_tree_width_v1";
pub const HOST_TREE_MIN_W: f32 = 176.0;
pub const HOST_TREE_MAX_W: f32 = 360.0;
pub const SIDE_PANEL_MIN_W: f32 = 280.0;
pub const SIDE_PANEL_MAX_W: f32 = 1200.0;
pub const SIDE_PANEL_MIN_H: f32 = 200.0;
pub const SIDE_PANEL_MAX_H: f32 = 1200.0;
pub const SFTP_SPLIT_MIN_RATIO: f32 = 0.25;
pub const SFTP_SPLIT_MAX_RATIO: f32 = 0.75;
pub const SFTP_TRANSFER_PANEL_HEIGHT_KEY: &str = "netcatty_sftp_transfer_panel_height_v1";
pub const SFTP_TRANSFER_MIN_H: f32 = 112.0;
pub const SFTP_TRANSFER_MAX_H: f32 = 480.0;
pub const SFTP_TRANSFER_CHILD_NAME_MIN_W: f32 = 160.0;
pub const SFTP_TRANSFER_CHILD_NAME_MAX_W: f32 = 480.0;
pub const SFTP_TRANSFER_CHILD_NAME_DEFAULT_W: f32 = 260.0;
pub const SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY: &str = "netcatty_sftp_transfer_child_name_width_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ResizeTarget {
    VaultSidebar,
    VaultAside,
    VaultUtilityAside,
    SnippetsAside,
    PortForwardingPanel,
    PluginAi,
    NotesSidebar,
    HostTree,
    SidePanelRight,
    SidePanelLeft,
    SidePanelBottom,
    SftpSplit,
    SftpTransferQueue,
    SftpTransferChildName,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveResizeDrag {
    pub target: ResizeTarget,
    pub start_pos: f32,
    pub start_value: f32,
    pub container_extent: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutDimensions {
    pub vault_sidebar_width: f32,
    pub vault_aside_width: f32,
    pub vault_utility_aside_width: f32,
    pub snippets_aside_width: f32,
    pub port_forwarding_panel_width: f32,
    pub plugin_ai_width: f32,
    pub notes_sidebar_width: f32,
    pub host_tree_width: f32,
    pub side_panel_width: f32,
    pub side_panel_height: f32,
    pub sftp_split_ratio: f32,
    pub sftp_transfer_height: f32,
    pub sftp_transfer_child_name_width: f32,
}

impl Default for LayoutDimensions {
    fn default() -> Self {
        Self {
            vault_sidebar_width: VAULT_SIDEBAR_DEFAULT_WIDTH,
            vault_aside_width: VAULT_HOST_ASIDE_WIDTH,
            vault_utility_aside_width: 380.,
            snippets_aside_width: 380.,
            port_forwarding_panel_width: PORT_FORWARDING_PANEL_DEFAULT_WIDTH,
            plugin_ai_width: PLUGIN_AI_SIDEBAR_DEFAULT_WIDTH,
            notes_sidebar_width: NOTES_SIDEBAR_DEFAULT_W,
            host_tree_width: HOST_TREE_DEFAULT_WIDTH,
            side_panel_width: 360.0,
            side_panel_height: 280.0,
            sftp_split_ratio: 0.50,
            sftp_transfer_height: 220.0,
            sftp_transfer_child_name_width: SFTP_TRANSFER_CHILD_NAME_DEFAULT_W,
        }
    }
}

/// Pure, monotonic, clamped resize computation for all 9 app-shell resize handles.
pub fn apply_resize_drag(
    dims: &mut LayoutDimensions,
    drag: &ActiveResizeDrag,
    current_x: f32,
    current_y: f32,
) {
    let dx = current_x - drag.start_pos;
    let dy = current_y - drag.start_pos;
    match drag.target {
        ResizeTarget::VaultSidebar => {
            dims.vault_sidebar_width =
                (drag.start_value + dx).clamp(VAULT_SIDEBAR_MIN_W, VAULT_SIDEBAR_MAX_W);
        }
        ResizeTarget::SnippetsAside => {
            if dx != 0. {
                dims.snippets_aside_width = (drag.start_value - dx).clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
            }
        }
        ResizeTarget::VaultUtilityAside => {
            dims.vault_utility_aside_width = (drag.start_value - dx).clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
        }
        ResizeTarget::PluginAi => {
            dims.plugin_ai_width = (drag.start_value - dx).round()
                .clamp(PLUGIN_AI_SIDEBAR_MIN_WIDTH, PLUGIN_AI_SIDEBAR_MAX_WIDTH);
        }
        ResizeTarget::PortForwardingPanel => {
            // Left edge of the right-docked port forwarding drawer -> dragging left widens it.
            // Electron `aside-panel.tsx:285-288` clamps the same way: 320..720.
            dims.port_forwarding_panel_width =
                (drag.start_value - dx).clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
        }
        ResizeTarget::VaultAside => {
            let dx = current_x.round() - drag.start_pos.round();
            dims.vault_aside_width =
                (drag.start_value - dx).clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
        }
        ResizeTarget::NotesSidebar => {
            dims.notes_sidebar_width =
                (drag.start_value + dx).clamp(NOTES_SIDEBAR_MIN_W, NOTES_SIDEBAR_MAX_W);
        }
        ResizeTarget::HostTree => {
            let dx = current_x.round() - drag.start_pos.round();
            dims.host_tree_width =
                (drag.start_value + dx).clamp(HOST_TREE_MIN_W, HOST_TREE_MAX_W);
        }
        ResizeTarget::SidePanelRight => {
            // Left edge of right-docked side panel -> dragging left widens panel.
            dims.side_panel_width =
                (drag.start_value - dx).clamp(SIDE_PANEL_MIN_W, SIDE_PANEL_MAX_W);
        }
        ResizeTarget::SidePanelLeft => {
            // Right edge of left-docked side panel -> dragging right widens panel.
            dims.side_panel_width =
                (drag.start_value + dx).clamp(SIDE_PANEL_MIN_W, SIDE_PANEL_MAX_W);
        }
        ResizeTarget::SidePanelBottom => {
            // Top edge of bottom-docked side panel -> dragging up increases height.
            dims.side_panel_height =
                (drag.start_value - dy).clamp(SIDE_PANEL_MIN_H, SIDE_PANEL_MAX_H);
        }
        ResizeTarget::SftpSplit => {
            let denom = drag.container_extent.max(200.0);
            dims.sftp_split_ratio = (drag.start_value + dx / denom)
                .clamp(SFTP_SPLIT_MIN_RATIO, SFTP_SPLIT_MAX_RATIO);
        }
        ResizeTarget::SftpTransferQueue => {
            // Top edge of bottom transfer drawer -> dragging up increases height.
            let max = if drag.container_extent > 0.0 {
                (drag.container_extent * 0.6).floor().clamp(SFTP_TRANSFER_MIN_H, SFTP_TRANSFER_MAX_H)
            } else { SFTP_TRANSFER_MAX_H };
            dims.sftp_transfer_height = (drag.start_value - dy).clamp(SFTP_TRANSFER_MIN_H, max);
        }
        ResizeTarget::SftpTransferChildName => {
            dims.sftp_transfer_child_name_width = (drag.start_value + dx).clamp(
                SFTP_TRANSFER_CHILD_NAME_MIN_W,
                SFTP_TRANSFER_CHILD_NAME_MAX_W,
            );
        }
    }
}

#[derive(Default)]
pub struct ResizeLayoutGlobal {
    pub dims: LayoutDimensions,
    pub(super) has_saved_host_editor_width: bool,
}

#[derive(Default)]
pub(super) struct WindowResize {
    mirror_x: bool,
    pub(super) drag: Option<ActiveResizeDrag>,
    pub(super) pointer: Option<Point<Pixels>>,
}

pub struct ResizeSnapshot {
    pub dims: LayoutDimensions,
    pub active_drag: Option<ActiveResizeDrag>,
}

impl Global for ResizeLayoutGlobal {}

#[allow(dead_code)]
impl ResizeLayoutGlobal {
    pub fn init(cx: &mut App) {
        if cx.try_global::<Self>().is_none() {
            cx.set_global(Self::default());
        }
    }

    pub fn snapshot(owner: WindowId, cx: &App) -> ResizeSnapshot {
        let mut dims = cx.try_global::<Self>().map(|s| s.dims).unwrap_or_default();
        let preview = WindowState::<WindowResize>::get(owner, cx);
        let active_drag = preview.and_then(|state| state.drag);
        if let (Some(drag), Some(pointer)) = (active_drag, preview.and_then(|state| state.pointer)) {
            apply_resize_drag(&mut dims, &drag, pointer.x.as_f32(), pointer.y.as_f32());
        }
        ResizeSnapshot { dims, active_drag }
    }

    pub fn vault_aside_width(cx: &App) -> f32 {
        cx.try_global::<Self>().map(|s| s.dims.vault_aside_width).unwrap_or(VAULT_HOST_ASIDE_WIDTH)
    }

    pub fn begin_drag(
        owner: WindowId,
        target: ResizeTarget,
        pointer: Point<Pixels>,
        start_value: f32,
        container_extent: f32,
        cx: &mut App,
    ) {
        Self::init(cx);
        // Keep preview and release in the same coordinate system, even if
        // the UI language changes during the drag.
        let mirror_x = matches!(target, ResizeTarget::VaultSidebar | ResizeTarget::VaultAside)
            && netcatty_ui::i18n::Messages::current(cx).is_rtl();
        let start_pos = match target {
            ResizeTarget::SidePanelBottom | ResizeTarget::SftpTransferQueue => pointer.y.as_f32(),
            _ if mirror_x => -pointer.x.as_f32(),
            _ => pointer.x.as_f32(),
        };
        *WindowState::<WindowResize>::get_mut(owner, cx) = WindowResize {
            mirror_x,
            drag: Some(ActiveResizeDrag { target, start_pos, start_value, container_extent }),
            pointer: None,
        };
        cx.refresh_windows();
    }

    pub fn update_drag(owner: WindowId, pointer: Point<Pixels>, cx: &mut App) -> Option<ResizeTarget> {
        let state = WindowState::<WindowResize>::get_existing_mut(owner, cx)?;
        let drag = state.drag?;
        let pointer = if state.mirror_x { point(-pointer.x, pointer.y) } else { pointer };
        let position = match drag.target {
            ResizeTarget::SidePanelBottom | ResizeTarget::SftpTransferQueue => pointer.y,
            _ => pointer.x,
        };
        if state.pointer.is_none() && position.as_f32() == drag.start_pos {
            return None;
        }
        state.pointer = Some(pointer);
        Some(drag.target)
    }

    pub fn end_drag(owner: WindowId, cx: &mut App) -> Option<ResizeTarget> {
        let state = WindowState::<WindowResize>::get_existing_mut(owner, cx)?;
        let drag = state.drag.take()?;
        let pointer = state.pointer.take();
        cx.refresh_windows();
        let pointer = pointer?;
        if drag.target == ResizeTarget::SnippetsAside && pointer.x.as_f32() == drag.start_pos {
            return None;
        }
        if drag.target == ResizeTarget::VaultAside && pointer.x.as_f32().round() == drag.start_pos.round() {
            return None;
        }
        // Apply only this handle to the latest shared dimensions. Another window
        // may already have committed a different handle during this drag.
        apply_resize_drag(&mut cx.global_mut::<Self>().dims, &drag, pointer.x.as_f32(), pointer.y.as_f32());
        if drag.target == ResizeTarget::VaultAside {
            cx.global_mut::<Self>().has_saved_host_editor_width = true;
        }
        Some(drag.target)
    }

    pub fn saved_host_editor_width(cx: &App) -> Option<f32> {
        cx.try_global::<Self>()
            .filter(|layout| layout.has_saved_host_editor_width)
            .map(|layout| layout.dims.vault_aside_width)
    }

    pub fn host_editor_drag_width(owner: WindowId, cx: &App) -> Option<f32> {
        let state = WindowState::<WindowResize>::get(owner, cx)?;
        let drag = state.drag?;
        let pointer = state.pointer?;
        let x = pointer.x.as_f32();
        if drag.target != ResizeTarget::VaultAside || x.round() == drag.start_pos.round() {
            return None;
        }
        let mut dims = LayoutDimensions::default();
        apply_resize_drag(&mut dims, &drag, x, pointer.y.as_f32());
        Some(dims.vault_aside_width)
    }

    pub fn set_host_editor_width(width: f32, cx: &mut App) {
        Self::init(cx);
        if !width.is_nan() {
            let layout = cx.global_mut::<Self>();
            let width = width.trunc().clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
            layout.dims.vault_aside_width = width;
            layout.has_saved_host_editor_width = true;
        }
    }

    pub fn load_plugin_ai_width(saved: Option<f32>, cx: &mut App) {
        Self::init(cx);
        cx.global_mut::<Self>().dims.plugin_ai_width = saved
            .filter(|w| (PLUGIN_AI_SIDEBAR_MIN_WIDTH..=PLUGIN_AI_SIDEBAR_MAX_WIDTH).contains(w))
            .map(f32::round).unwrap_or(PLUGIN_AI_SIDEBAR_DEFAULT_WIDTH);
    }

    pub fn set_snippets_aside_width(width: f32, cx: &mut App) {
        Self::init(cx);
        if width.is_finite() {
            cx.global_mut::<Self>().dims.snippets_aside_width =
                width.clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
        }
    }

    pub fn set_port_forwarding_panel_width(width: f32, cx: &mut App) {
        Self::init(cx);
        if width.is_finite() {
            cx.global_mut::<Self>().dims.port_forwarding_panel_width =
                width.trunc().clamp(VAULT_ASIDE_MIN_W, VAULT_ASIDE_MAX_W);
        }
    }

    pub fn set_notes_sidebar_width(width: f32, cx: &mut App) {
        Self::init(cx);
        if width.is_finite() {
            cx.global_mut::<Self>().dims.notes_sidebar_width =
                width.clamp(NOTES_SIDEBAR_MIN_W, NOTES_SIDEBAR_MAX_W);
        }
    }

    pub fn set_vault_sidebar_width(width: f32, cx: &mut App) {
        Self::init(cx);
        if width.is_finite() {
            cx.global_mut::<Self>().dims.vault_sidebar_width = width.clamp(VAULT_SIDEBAR_MIN_W, VAULT_SIDEBAR_MAX_W);
        }
    }

    pub fn set_host_tree_width(width: f32, cx:&mut App) {
        Self::init(cx);
        if width.is_finite() { cx.global_mut::<Self>().dims.host_tree_width=width.clamp(HOST_TREE_MIN_W,HOST_TREE_MAX_W); }
    }

    pub fn set_side_panel_size(width: f32, height: f32, cx: &mut App) {
        Self::init(cx);
        let dims = &mut cx.global_mut::<Self>().dims;
        dims.side_panel_width = width.clamp(SIDE_PANEL_MIN_W, SIDE_PANEL_MAX_W);
        dims.side_panel_height = height.clamp(SIDE_PANEL_MIN_H, SIDE_PANEL_MAX_H);
    }

    pub fn set_sftp_split(ratio: f32, cx: &mut App) {
        Self::init(cx);
        cx.global_mut::<Self>().dims.sftp_split_ratio =
            ratio.clamp(SFTP_SPLIT_MIN_RATIO, SFTP_SPLIT_MAX_RATIO);
    }
}

/// A transparent pointer target. The caller positions it over the visible dividing edge.
pub fn resize_drag_handle(
    id: &'static str,
    target: ResizeTarget,
    current_value: f32,
    container_extent: f32,
) -> Stateful<Div> {
    let handle = div().id(id).debug_selector(move || id.into()).occlude();
    let handle = match target {
        ResizeTarget::SidePanelBottom | ResizeTarget::SftpTransferQueue => handle.cursor_row_resize(),
        _ => handle.cursor_col_resize(),
    };
    handle.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
        window.prevent_default();
        cx.stop_propagation();
        ResizeLayoutGlobal::begin_drag(window.window_handle().window_id(), target, ev.position, current_value, container_extent, cx);
    })
}

/// Render a crisp 6px vertical (`col-resize`) drag handle that hands mouse capture off
/// to the full-window root `NetcattyShell` listener via [`ResizeLayoutGlobal::begin_drag`].
pub fn render_vertical_resize_handle(
    id: &'static str,
    target: ResizeTarget,
    current_value: f32,
    container_extent: f32,
    is_dragging: bool,
    border_color: Hsla,
    primary_color: Hsla,
) -> impl IntoElement {
    let line_idle = border_color.alpha(0.35);
    let line_hover = border_color.alpha(0.85);
    let line_active = primary_color.alpha(0.85);

    resize_drag_handle(id, target, current_value, container_extent)
        .w(px(6.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(if is_dragging { 2.0 } else { 1.0 }))
                .h_full()
                .bg(if is_dragging { line_active } else { line_idle })
                .hover(move |s| s.w(px(2.0)).bg(line_hover)),
        )
}

