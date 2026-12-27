//! Official Netcatty virtual list math, `NcScrollArea`, `BoundMenuShortcut`, `NcInlineRenameInput`,
//! and `primaryOnlyDrag` helpers:
//! - `components/ui/virtualListMath.ts`
//! - `components/ui/FixedSizeVirtualList.tsx`
//! - `components/ui/VariableSizeVirtualList.tsx`
//! - `components/ui/scroll-area.tsx`
//! - `components/ui/BoundMenuShortcut.tsx` + `domain/activeKeyBindings.ts`
//! - `components/ui/inline-rename-input.tsx`
//! - `components/ui/primaryOnlyDrag.ts`

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar, ScrollbarAxis, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::{RADIUS_SM, UiTokens};

// ---------------------------------------------------------------------------
// Virtual List Math (virtualListMath.ts, FixedSizeVirtualList, VariableSizeVirtualList)
// ---------------------------------------------------------------------------

pub const DEFAULT_VIRTUAL_OVERSCAN: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VirtualScrollAlign {
    #[default]
    Auto,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedVirtualWindow {
    pub start_index: usize,
    pub end_index: usize,
    pub effective_scroll_top: f32,
    pub total_height: f32,
}

/// Official `components/ui/virtualListMath.ts:6-13`: clamps `scroll_top` into
/// `[0, max(0, total_height - max(viewport_height, 0))]` so filtered shrinks never blank.
pub fn clamp_scroll_top(scroll_top: f32, total_height: f32, viewport_height: f32) -> f32 {
    if !scroll_top.is_finite() || !total_height.is_finite() {
        return 0.0;
    }
    let vh = if viewport_height.is_finite() {
        viewport_height.max(0.0)
    } else {
        0.0
    };
    let max_scroll = (total_height - vh).max(0.0);
    scroll_top.clamp(0.0, max_scroll)
}

/// Official `components/ui/virtualListMath.ts:15-37`: computes viewport-sized fixed-height slice.
pub fn get_fixed_size_virtual_window(
    item_count: usize,
    item_height: f32,
    scroll_top: f32,
    viewport_height: f32,
    overscan: usize,
) -> FixedVirtualWindow {
    let safe_height = if item_height.is_finite() && item_height > 0.0 {
        item_height
    } else {
        1.0
    };
    let total_height = item_count as f32 * safe_height;
    let effective_scroll_top = clamp_scroll_top(scroll_top, total_height, viewport_height);
    if item_count == 0 {
        return FixedVirtualWindow {
            start_index: 0,
            end_index: 0,
            effective_scroll_top: 0.0,
            total_height: 0.0,
        };
    }

    let first_visible = (effective_scroll_top / safe_height).floor().max(0.0) as usize;
    let visible_count = if viewport_height > 0.0 {
        (viewport_height / safe_height).ceil().max(1.0) as usize
    } else {
        1
    };
    let start_index = first_visible.saturating_sub(overscan).min(item_count - 1);
    let end_index = first_visible
        .saturating_add(visible_count)
        .saturating_add(overscan)
        .min(item_count);

    FixedVirtualWindow {
        start_index,
        end_index: end_index.max(start_index + 1).min(item_count),
        effective_scroll_top,
        total_height,
    }
}

/// Official `components/ui/virtualListMath.ts:40-44`: clamps list index to `[0, length - 1]`, or `0` when empty.
pub fn clamp_list_index(index: isize, length: usize) -> usize {
    if length == 0 || index <= 0 {
        return 0;
    }
    (index as usize).min(length - 1)
}

/// Official `components/ui/virtualListMath.ts:46-50`: steps keyboard cursor by `delta` without wrapping or hitting `-1`.
pub fn step_list_index(index: isize, length: usize, delta: isize) -> usize {
    if length == 0 {
        return 0;
    }
    let next = index.saturating_add(delta);
    clamp_list_index(next, length)
}

/// Official `components/ui/virtualListMath.ts:56-68`: maps logical item indices to visual row indices,
/// skipping headers/hints/separators for keyboard `scrollToIndex`.
pub fn build_item_index_to_visual_index_map<T, F>(
    visual_rows: &[T],
    mut is_item: F,
) -> HashMap<usize, usize>
where
    F: FnMut(&T) -> bool,
{
    let mut map = HashMap::new();
    let mut item_idx = 0usize;
    for (visual_idx, row) in visual_rows.iter().enumerate() {
        if is_item(row) {
            map.insert(item_idx, visual_idx);
            item_idx += 1;
        }
    }
    map
}

/// Official `components/ui/FixedSizeVirtualList.tsx:85-107`: compute target `scrollTop` for `scrollToIndex`.
pub fn compute_fixed_scroll_to_index(
    index: usize,
    item_count: usize,
    item_height: f32,
    current_scroll_top: f32,
    viewport_height: f32,
    align: VirtualScrollAlign,
) -> Option<f32> {
    if index >= item_count || item_height <= 0.0 {
        return None;
    }
    let item_top = index as f32 * item_height;
    let item_bottom = item_top + item_height;
    let total_height = item_count as f32 * item_height;
    let view_top = current_scroll_top;
    let view_bottom = view_top + viewport_height;

    let raw = match align {
        VirtualScrollAlign::Center => {
            (item_top - (viewport_height - item_height) * 0.5).max(0.0)
        }
        VirtualScrollAlign::Auto => {
            if item_top < view_top {
                item_top
            } else if item_bottom > view_bottom {
                item_bottom - viewport_height
            } else {
                view_top
            }
        }
    };
    Some(clamp_scroll_top(raw, total_height, viewport_height))
}

/// Prefix-sum layout for `VariableSizeVirtualList.tsx:75-85`.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableVirtualLayout {
    pub offsets: Vec<f32>,
    pub total_height: f32,
}

pub fn compute_variable_offsets(heights: &[f32]) -> VariableVirtualLayout {
    let mut offsets = Vec::with_capacity(heights.len());
    let mut total = 0.0f32;
    for &h in heights {
        offsets.push(total);
        total += h.max(0.0);
    }
    VariableVirtualLayout {
        offsets,
        total_height: total,
    }
}

/// Official `components/ui/VariableSizeVirtualList.tsx:39-49`: binary search largest index with `offsets[i] <= scroll_top`.
pub fn find_variable_offset_index(offsets: &[f32], scroll_top: f32) -> usize {
    if offsets.is_empty() {
        return 0;
    }
    let mut lo = 0usize;
    let mut hi = offsets.len() - 1;
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if offsets[mid] <= scroll_top {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// Official `components/ui/VariableSizeVirtualList.tsx:206-231`: binary-search window for variable heights.
pub fn get_variable_size_virtual_window(
    layout: &VariableVirtualLayout,
    scroll_top: f32,
    viewport_height: f32,
    overscan: usize,
) -> FixedVirtualWindow {
    let count = layout.offsets.len();
    let effective_scroll_top = clamp_scroll_top(scroll_top, layout.total_height, viewport_height);
    if count == 0 {
        return FixedVirtualWindow {
            start_index: 0,
            end_index: 0,
            effective_scroll_top: 0.0,
            total_height: 0.0,
        };
    }

    let first = find_variable_offset_index(&layout.offsets, effective_scroll_top);
    let start_index = first.saturating_sub(overscan);
    let view_bottom = effective_scroll_top + viewport_height.max(0.0);
    let scan_limit = view_bottom + (overscan as f32) * 40.0;
    let mut scan = start_index;
    while scan < count && layout.offsets[scan] < scan_limit {
        scan += 1;
    }
    let end_index = scan.saturating_add(overscan).min(count);

    FixedVirtualWindow {
        start_index,
        end_index: end_index.max(start_index + 1).min(count),
        effective_scroll_top,
        total_height: layout.total_height,
    }
}

/// Official `components/ui/VariableSizeVirtualList.tsx:124-148`: variable-height `scrollToIndex`.
pub fn compute_variable_scroll_to_index(
    index: usize,
    layout: &VariableVirtualLayout,
    heights: &[f32],
    current_scroll_top: f32,
    viewport_height: f32,
    align: VirtualScrollAlign,
) -> Option<f32> {
    if index >= layout.offsets.len() || index >= heights.len() {
        return None;
    }
    let item_top = layout.offsets[index];
    let item_height = heights[index].max(0.0);
    let item_bottom = item_top + item_height;
    let view_top = current_scroll_top;
    let view_bottom = view_top + viewport_height;

    let raw = match align {
        VirtualScrollAlign::Center => {
            (item_top - (viewport_height - item_height) * 0.5).max(0.0)
        }
        VirtualScrollAlign::Auto => {
            if item_top < view_top {
                item_top
            } else if item_bottom > view_bottom {
                item_bottom - viewport_height
            } else {
                view_top
            }
        }
    };
    Some(clamp_scroll_top(raw, layout.total_height, viewport_height))
}

/// Official `components/ui/VariableSizeVirtualList.tsx:106-205`: `measureEnabled` parked-scroll guard
/// so hidden (`display:none` / parked) side panels ignore zero-height collapses and restore parked
/// scroll position cleanly on `remeasure()`.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableVirtualMeasureState {
    pub measure_enabled: bool,
    pub viewport_height: f32,
    pub scroll_top: f32,
}

impl Default for VariableVirtualMeasureState {
    fn default() -> Self {
        Self {
            measure_enabled: true,
            viewport_height: 0.0,
            scroll_top: 0.0,
        }
    }
}

impl VariableVirtualMeasureState {
    pub fn on_resize(&mut self, next_client_height: f32) {
        if !self.measure_enabled && next_client_height <= 0.0 {
            return;
        }
        self.viewport_height = next_client_height.max(0.0);
    }

    pub fn on_scroll(&mut self, next_scroll_top: f32) {
        if !self.measure_enabled {
            return;
        }
        self.scroll_top = next_scroll_top.max(0.0);
    }

    pub fn remeasure(
        &mut self,
        next_client_height: f32,
        layout: &VariableVirtualLayout,
        heights: &[f32],
    ) -> f32 {
        if !self.measure_enabled && next_client_height <= 0.0 {
            return self.scroll_top;
        }
        if next_client_height > 0.0 {
            self.viewport_height = next_client_height;
        }
        let anchor = self.scroll_top;
        if next_client_height <= 0.0 || layout.offsets.is_empty() {
            return self.scroll_top;
        }
        let index = find_variable_offset_index(&layout.offsets, anchor);
        let item_top = layout.offsets[index];
        let item_height = heights.get(index).copied().unwrap_or(0.0).max(0.0);
        let item_bottom = item_top + item_height;
        let intersects = item_top < anchor + next_client_height && item_bottom > anchor;
        let restored = clamp_scroll_top(anchor, layout.total_height, next_client_height);
        if !intersects {
            if let Some(snapped) = compute_variable_scroll_to_index(
                index,
                layout,
                heights,
                restored,
                next_client_height,
                VirtualScrollAlign::Auto,
            ) {
                self.scroll_top = snapped;
                return self.scroll_top;
            }
        }
        self.scroll_top = restored;
        self.scroll_top
    }
}

// ---------------------------------------------------------------------------
// BoundMenuShortcut (components/ui/BoundMenuShortcut.tsx + domain/activeKeyBindings.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcHotkeyScheme {
    #[default]
    Mac,
    Pc,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcMenuKeyBinding {
    pub action: String,
    pub mac: String,
    pub pc: String,
}

impl NcMenuKeyBinding {
    pub fn new(
        action: impl Into<String>,
        mac: impl Into<String>,
        pc: impl Into<String>,
    ) -> Self {
        Self {
            action: action.into(),
            mac: mac.into(),
            pc: pc.into(),
        }
    }
}

fn mac_modifier_glyph(part: &str) -> &str {
    match part {
        "Ctrl" => "⌃",
        "Alt" => "⌥",
        "Shift" => "⇧",
        "Cmd" => "⌘",
        other => other,
    }
}

fn mac_modifier_order(glyph: &str) -> usize {
    match glyph {
        "⌃" => 0,
        "⌥" => 1,
        "⇧" => 2,
        "⌘" => 3,
        _ => 4,
    }
}

/// Official `domain/activeKeyBindings.ts:43-60`: picks first enabled binding for `action` under
/// `scheme`, formatting `'pc'` with `'+'` and `'mac'` with native glyph order `['⌃','⌥','⇧','⌘']`.
pub fn get_menu_shortcut(
    action: &str,
    scheme: NcHotkeyScheme,
    bindings: &[NcMenuKeyBinding],
) -> Option<String> {
    if scheme == NcHotkeyScheme::Disabled {
        return None;
    }
    let raw = bindings.iter().find_map(|entry| {
        if entry.action != action {
            return None;
        }
        let chord = match scheme {
            NcHotkeyScheme::Mac => entry.mac.as_str(),
            NcHotkeyScheme::Pc => entry.pc.as_str(),
            NcHotkeyScheme::Disabled => return None,
        };
        if chord.is_empty() || chord == "Disabled" {
            None
        } else {
            Some(chord)
        }
    })?;

    let mut parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    if scheme == NcHotkeyScheme::Pc {
        return Some(parts.join("+"));
    }
    let key = parts.pop().unwrap_or_default();
    let mut modifiers: Vec<&str> = parts.into_iter().map(mac_modifier_glyph).collect();
    modifiers.sort_by_key(|m| mac_modifier_order(m));
    let mut out = String::new();
    for m in modifiers {
        out.push_str(m);
    }
    out.push_str(key);
    Some(out)
}

/// Official `components/ui/BoundMenuShortcut.tsx:7-10`: returns `when_disabled` when scheme is
/// `Disabled`, otherwise delegates to `get_menu_shortcut`.
pub fn resolve_bound_menu_shortcut(
    action: &str,
    scheme: NcHotkeyScheme,
    bindings: &[NcMenuKeyBinding],
    when_disabled: Option<&str>,
) -> Option<String> {
    match scheme {
        NcHotkeyScheme::Disabled => when_disabled
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        _ => get_menu_shortcut(action, scheme, bindings),
    }
}

// ---------------------------------------------------------------------------
// NcScrollArea (components/ui/scroll-area.tsx backed by gpui-kit Scrollbar)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcScrollOrientation {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

/// The viewport owns the gutters so a row's shadow can paint outside the row
/// without crossing the scroll clip. Insets are part of the scrollable content.
pub fn scrolling_nav_list(
    id: impl Into<ElementId>,
    horizontal_inset: Pixels,
    vertical_inset: Pixels,
    row_gap: Pixels,
    shadows: &[BoxShadow],
) -> Stateful<Div> {
    let paint = crate::tokens::shadow_outsets(shadows);
    div()
        .id(id.into())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .pl(horizontal_inset.max(paint.left))
        .pr(horizontal_inset.max(paint.right))
        .pt(vertical_inset.max(paint.top))
        .pb(vertical_inset.max(paint.bottom))
        .flex()
        .flex_col()
        .gap(row_gap)
}

/// Reusable themed scroll area (`components/ui/scroll-area.tsx`) wrapping `gpui_kit` scrollable
/// containers with visible draggable `Scrollbar` thumb (`bg-border rounded-full`).
#[derive(IntoElement)]
pub struct NcScrollArea {
    id: ElementId,
    tokens: UiTokens,
    orientation: NcScrollOrientation,
    scroll_handle: Option<ScrollHandle>,
    max_height_px: Option<f32>,
    children: Vec<AnyElement>,
}

impl NcScrollArea {
    pub fn new(id: impl Into<ElementId>, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            orientation: NcScrollOrientation::Vertical,
            scroll_handle: None,
            max_height_px: None,
            children: Vec::new(),
        }
    }

    pub fn orientation(mut self, orientation: NcScrollOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll_handle = Some(handle.clone());
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = Some(height_px);
        self
    }
}

impl ParentElement for NcScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcScrollArea {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let thumb_bg = t.muted_foreground.alpha(0.28);
        let thumb_hover = t.muted_foreground.alpha(0.55);

        if let Some(handle) = self.scroll_handle {
            let mut viewport = div()
                .id(self.id)
                .size_full()
                .min_h_0()
                .min_w_0()
                .when_some(self.max_height_px, |this, h| this.max_h(px(h)))
                .track_scroll(&handle);
            viewport = match self.orientation {
                NcScrollOrientation::Vertical => viewport.overflow_y_scroll(),
                NcScrollOrientation::Horizontal => viewport.overflow_x_scroll(),
                NcScrollOrientation::Both => viewport.overflow_scroll(),
            };
            viewport = viewport.children(self.children);

            let axis = match self.orientation {
                NcScrollOrientation::Vertical => ScrollbarAxis::Vertical,
                NcScrollOrientation::Horizontal => ScrollbarAxis::Horizontal,
                NcScrollOrientation::Both => ScrollbarAxis::Both,
            };
            let scrollbar = Scrollbar::new(&handle)
                .axis(axis)
                .mode(ScrollbarMode::Always)
                .styles(move |styles| {
                    styles
                        .track(|s| s.bg(Hsla::transparent_black()))
                        .thumb(move |s| s.bg(thumb_bg).width(px(4.)))
                        .thumb_hover(move |s| s.bg(thumb_hover))
                        .thumb_active(move |s| s.bg(thumb_hover))
                });

            div()
                .relative()
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .when_some(self.max_height_px, |this, h| this.max_h(px(h)))
                .child(viewport)
                .child(scrollbar)
                .into_any_element()
        } else {
            let content = div()
                .id(self.id)
                .size_full()
                .min_h_0()
                .min_w_0()
                .when_some(self.max_height_px, |this, h| this.max_h(px(h)))
                .children(self.children);

            match self.orientation {
                NcScrollOrientation::Vertical => content.overflow_y_scrollbar().into_any_element(),
                NcScrollOrientation::Horizontal => {
                    content.overflow_x_scrollbar().into_any_element()
                }
                NcScrollOrientation::Both => content.overflow_scrollbar().into_any_element(),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// NcInlineRenameInput & InlineRenameGuard (components/ui/inline-rename-input.tsx)
// ---------------------------------------------------------------------------

/// Official `components/ui/inline-rename-input.tsx:27-51` submission/cancellation lock guard:
/// - `Escape` locks immediately so any subsequent `blur` commit is suppressed.
/// - `commit()` locks while in flight; if the commit returns `false` (or errors), it unlocks for retry.
/// - Successful commit stays locked so repeated blurs do not fire duplicate commits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InlineRenameGuard {
    submitting: bool,
}

impl InlineRenameGuard {
    pub const fn new() -> Self {
        Self { submitting: false }
    }

    pub const fn is_locked(&self) -> bool {
        self.submitting
    }

    /// Attempt to start a commit. Returns `false` if already locked (e.g. cancelled or already committed).
    pub fn try_begin_commit(&mut self) -> bool {
        if self.submitting {
            return false;
        }
        self.submitting = true;
        true
    }

    /// Complete an in-flight commit. Passing `false` (rejected/failed validation) unlocks for retry.
    pub fn finish_commit(&mut self, committed: bool) {
        if !committed {
            self.submitting = false;
        }
    }

    /// Attempt to cancel (e.g. on `Escape`). Locks guard so subsequent blur cannot commit.
    pub fn try_cancel(&mut self) -> bool {
        if self.submitting {
            return false;
        }
        self.submitting = true;
        true
    }
}

type RenameCommitHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Reusable inline rename input (`components/ui/inline-rename-input.tsx`) with parent-row click/drag
/// event isolation, `Enter` commit, and `Escape` cancel.
#[derive(IntoElement)]
pub struct NcInlineRenameInput {
    id: ElementId,
    input_state: Entity<InputState>,
    tokens: UiTokens,
    on_commit: Option<RenameCommitHandler>,
    on_cancel: Option<RenameCommitHandler>,
}

impl NcInlineRenameInput {
    pub fn new(
        id: impl Into<ElementId>,
        input_state: &Entity<InputState>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            input_state: input_state.clone(),
            tokens: *tokens,
            on_commit: None,
            on_cancel: None,
        }
    }

    pub fn on_commit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_commit = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcInlineRenameInput {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let on_commit = self.on_commit;
        let on_cancel = self.on_cancel;
        let on_blur_commit = on_commit.clone();

        let mut el = div()
            .id(self.id)
            .flex_1()
            .min_w_0()
            .px(px(4.0))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(t.primary.alpha(0.50))
            .bg(t.background.alpha(0.80))
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.foreground)
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_key_down(move |ev, window, cx| {
                cx.stop_propagation();
                match ev.keystroke.key.as_str() {
                    "enter" => {
                        if let Some(cb) = &on_commit {
                            cb(window, cx);
                        }
                    }
                    "escape" => {
                        if let Some(cb) = &on_cancel {
                            cb(window, cx);
                        }
                    }
                    _ => {}
                }
            })
            .child(Input::new(&self.input_state).appearance(false));

        if let Some(cb) = on_blur_commit {
            el = el.on_mouse_down_out(move |_, window, cx| cb(window, cx));
        }
        el
    }
}

// ---------------------------------------------------------------------------
// Primary-only drag helper (components/ui/primaryOnlyDrag.ts)
// ---------------------------------------------------------------------------

/// Official `components/ui/primaryOnlyDrag.ts:8-11`: returns `true` for non-left mouse buttons so
/// right-clicking draggable tree/tab rows opens context menus without initiating a drag.
pub const fn is_non_primary_mouse_button(button: MouseButton) -> bool {
    !matches!(button, MouseButton::Left)
}

#[cfg(test)]
mod tests {
    use gpui_kit::MouseButton;

    use super::{
        InlineRenameGuard, NcHotkeyScheme, NcMenuKeyBinding, VariableVirtualMeasureState,
        VirtualScrollAlign, build_item_index_to_visual_index_map, clamp_list_index,
        clamp_scroll_top, compute_fixed_scroll_to_index, compute_variable_offsets,
        compute_variable_scroll_to_index, find_variable_offset_index,
        get_fixed_size_virtual_window, get_menu_shortcut, get_variable_size_virtual_window,
        is_non_primary_mouse_button, resolve_bound_menu_shortcut, step_list_index,
    };

    #[test]
    fn clamp_scroll_top_keeps_window_on_content_after_deep_scroll_and_filter_shrink() {
        // Port of components/ui/virtualListMath.test.ts:12-18
        assert_eq!(
            clamp_scroll_top(50_000.0, 10.0 * 44.0, 360.0),
            (10.0 * 44.0 - 360.0_f32).max(0.0)
        );
        assert_eq!(clamp_scroll_top(-10.0, 1000.0, 200.0), 0.0);
        assert_eq!(clamp_scroll_top(100.0, 1000.0, 200.0), 100.0);
        assert_eq!(clamp_scroll_top(0.0, 0.0, 200.0), 0.0);
    }

    #[test]
    fn fixed_size_virtual_window_never_blanks_and_materializes_viewport_slice() {
        // Port of components/ui/virtualListMath.test.ts:20-59
        let deep = get_fixed_size_virtual_window(10_000, 44.0, 40_000.0, 300.0, 6);
        assert!(deep.start_index < 10_000);
        assert!(deep.end_index - deep.start_index < 100);
        assert!(deep.end_index <= 10_000);

        let shrunk = get_fixed_size_virtual_window(8, 44.0, 40_000.0, 300.0, 6);
        assert_eq!(shrunk.effective_scroll_top, (8.0 * 44.0 - 300.0_f32).max(0.0));
        assert!(shrunk.start_index < 8);
        assert_eq!(shrunk.end_index, 8);
        assert!(shrunk.end_index > shrunk.start_index);

        let large = get_fixed_size_virtual_window(8_000, 44.0, 0.0, 360.0, 8);
        let rendered = large.end_index - large.start_index;
        assert!(rendered > 0 && rendered < 100);
        assert_eq!(large.start_index, 0);
    }

    #[test]
    fn clamp_and_step_list_index_never_underflow_on_empty_or_non_empty_lists() {
        // Port of components/ui/virtualListMath.test.ts:61-75
        assert_eq!(clamp_list_index(-1, 0), 0);
        assert_eq!(clamp_list_index(5, 0), 0);
        assert_eq!(clamp_list_index(-1, 5), 0);
        assert_eq!(clamp_list_index(99, 5), 4);
        assert_eq!(clamp_list_index(2, 5), 2);

        assert_eq!(step_list_index(0, 0, 1), 0);
        assert_eq!(step_list_index(0, 0, -1), 0);
        assert_eq!(step_list_index(0, 3, 1), 1);
        assert_eq!(step_list_index(2, 3, 1), 2);
        assert_eq!(step_list_index(0, 3, -1), 0);
    }

    #[test]
    fn item_index_to_visual_index_map_skips_headers() {
        // Port of components/ui/virtualListMath.test.ts:77-92
        let visual = ["header", "item", "item", "header", "item"];
        let map = build_item_index_to_visual_index_map(&visual, |k| *k == "item");
        assert_eq!(map.get(&0), Some(&1));
        assert_eq!(map.get(&1), Some(&2));
        assert_eq!(map.get(&2), Some(&4));
        assert_eq!(map.len(), 3);
        assert_ne!(map.get(&1), Some(&1));
    }

    #[test]
    fn fixed_and_variable_scroll_to_index_and_parked_remeasure_behave_accurately() {
        assert_eq!(
            compute_fixed_scroll_to_index(10, 100, 40.0, 0.0, 200.0, VirtualScrollAlign::Center),
            Some(320.0)
        );
        assert_eq!(
            compute_fixed_scroll_to_index(10, 100, 40.0, 0.0, 200.0, VirtualScrollAlign::Auto),
            Some(240.0)
        );
        assert_eq!(
            compute_fixed_scroll_to_index(100, 100, 40.0, 0.0, 200.0, VirtualScrollAlign::Auto),
            None
        );

        let heights = vec![32.0, 44.0, 56.0, 44.0, 32.0, 44.0];
        let layout = compute_variable_offsets(&heights);
        assert_eq!(layout.offsets, vec![0.0, 32.0, 76.0, 132.0, 176.0, 208.0]);
        assert_eq!(layout.total_height, 252.0);
        assert_eq!(find_variable_offset_index(&layout.offsets, 80.0), 2);

        let win = get_variable_size_virtual_window(&layout, 80.0, 100.0, 1);
        assert_eq!(win.start_index, 1);
        assert!(win.end_index <= heights.len());
        assert_eq!(
            compute_variable_scroll_to_index(
                5,
                &layout,
                &heights,
                0.0,
                100.0,
                VirtualScrollAlign::Auto
            ),
            Some(152.0)
        );

        // Parked display:none guard
        let mut measure = VariableVirtualMeasureState {
            measure_enabled: true,
            viewport_height: 100.0,
            scroll_top: 90.0,
        };
        measure.measure_enabled = false;
        measure.on_resize(0.0);
        measure.on_scroll(0.0);
        assert_eq!(measure.viewport_height, 100.0);
        assert_eq!(measure.scroll_top, 90.0);

        measure.measure_enabled = true;
        let restored = measure.remeasure(100.0, &layout, &heights);
        assert_eq!(restored, 90.0);
    }

    #[test]
    fn bound_menu_shortcut_formats_mac_glyph_order_pc_and_disabled() {
        let bindings = vec![
            NcMenuKeyBinding::new("split-h", "Disabled", "Disabled"),
            NcMenuKeyBinding::new("split-h", "Cmd + Shift + Alt + Ctrl + D", "Ctrl + Shift + D"),
            NcMenuKeyBinding::new("copy", "Cmd + C", "Ctrl + Shift + C"),
        ];
        // Native macOS glyph order: ⌃ ⌥ ⇧ ⌘
        assert_eq!(
            get_menu_shortcut("split-h", NcHotkeyScheme::Mac, &bindings),
            Some("⌃⌥⇧⌘D".to_string())
        );
        assert_eq!(
            get_menu_shortcut("split-h", NcHotkeyScheme::Pc, &bindings),
            Some("Ctrl+Shift+D".to_string())
        );
        assert_eq!(
            get_menu_shortcut("copy", NcHotkeyScheme::Mac, &bindings),
            Some("⌘C".to_string())
        );
        assert_eq!(
            resolve_bound_menu_shortcut("copy", NcHotkeyScheme::Disabled, &bindings, Some("Alt")),
            Some("Alt".to_string())
        );
        assert_eq!(
            resolve_bound_menu_shortcut("copy", NcHotkeyScheme::Disabled, &bindings, None),
            None
        );
    }

    #[test]
    fn inline_rename_guard_matches_official_escape_blur_and_retry_semantics() {
        // Port of components/ui/inline-rename-input.test.tsx:31-108
        let mut g1 = InlineRenameGuard::new();
        assert!(g1.try_cancel());
        assert!(!g1.try_begin_commit(), "blur after Escape must not commit");

        let mut g2 = InlineRenameGuard::new();
        // Attempt 1 returns false -> unlocks
        assert!(g2.try_begin_commit());
        g2.finish_commit(false);
        assert!(!g2.is_locked());
        // Attempt 2 throws/false -> unlocks
        assert!(g2.try_begin_commit());
        g2.finish_commit(false);
        // Attempt 3 succeeds -> stays locked
        assert!(g2.try_begin_commit());
        g2.finish_commit(true);
        assert!(g2.is_locked());
        // Attempt 4 skipped
        assert!(!g2.try_begin_commit());

        assert!(!is_non_primary_mouse_button(MouseButton::Left));
        assert!(is_non_primary_mouse_button(MouseButton::Right));
        assert!(is_non_primary_mouse_button(MouseButton::Middle));
    }
}
