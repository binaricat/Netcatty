use super::*;

/// Deferred paint priority for standard dropdown menus and popovers (always above cards/headers).
pub const Z_POPOVER: usize = 10;
/// Deferred paint priority for modal dialogs (always above standard popovers and cards).
pub const Z_DIALOG: usize = 20;
/// Deferred paint priority for popovers, selects, comboboxes, and tooltips scoped inside a dialog
/// (`components/ui/portal-container.tsx` parity: always above parent modal).
pub const Z_DIALOG_POPOVER: usize = 24;
/// Deferred paint priority for top-layer context menus (`#netcatty-context-menu-root` parity:
/// always above dialogs and dialog popovers).
pub const Z_CONTEXT_MENU: usize = 28;
/// Deferred paint priority for floating toasts (topmost).
pub const Z_TOAST: usize = 30;

/// Place the backdrop at the window origin even when the caller lives in scrolled content.
pub fn window_dialog_overlay(backdrop: impl IntoElement, window: &Window) -> impl IntoElement {
    let viewport = window.viewport_size();
    deferred(anchored().position(point(px(0.), px(0.))).child(
        div().relative().w(viewport.width).h(viewport.height).occlude().child(backdrop),
    ))
    .with_priority(Z_DIALOG)
}

/// Scoped portal layer (`components/ui/portal-container.tsx` parity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcPortalLayer {
    #[default]
    Default,
    Dialog,
    ContextMenu,
    Toast,
}

impl NcPortalLayer {
    pub const fn priority(self) -> usize {
        match self {
            Self::Default => Z_POPOVER,
            Self::Dialog => Z_DIALOG_POPOVER,
            Self::ContextMenu => Z_CONTEXT_MENU,
            Self::Toast => Z_TOAST,
        }
    }
}

/// Official `components/ui/context-menu.tsx` viewport collision padding (`top`, `right`, `bottom`, `left`).
pub const MENU_COLLISION_PADDING: (f32, f32, f32, f32) = (36.0, 12.0, 12.0, 12.0);
/// Official `components/ui/popover.tsx` / `dropdown.tsx` viewport collision padding.
pub const POPOVER_COLLISION_PADDING: f32 = 8.0;

/// Place a pointer menu beside the click, flipping horizontally when the measured panel
/// needs more room. A click within the title bar stays attached to the pointer.
pub fn pointer_context_menu(
    position: Point<Pixels>,
    panel: impl IntoElement,
    window: &Window,
) -> impl IntoElement {
    let (_, right, bottom, left) = MENU_COLLISION_PADDING;
    let viewport = window.viewport_size();
    // Radix keeps the mouse attached even when it is inside the viewport padding.
    let gap = px(2.);
    let side_padding = px(left.min(right))
        .min(position.x + gap)
        .min(viewport.width - position.x + gap)
        .max(px(0.));
    let bottom = px(bottom).min(viewport.height - position.y).max(px(0.));
    // Include collision padding in the measured footprint on either side of the point.
    // On a flip GPUI reverses the offset, keeping the same two-pixel pointer clearance.
    anchored()
        .attach(Bounds::new(position, Size::default()), Anchor::TopRight)
        .offset(point(gap - side_padding, px(0.)))
        .snap_to_window()
        .child(div().px(side_padding).pb(bottom).child(panel))
}

/// Clamp a context-menu anchor `(x, y)` inside `(viewport_w, viewport_h)` using official
/// `MENU_COLLISION_PADDING` (`top: 36, right: 12, bottom: 12, left: 12`).
pub fn clamp_context_menu_position(
    x: f32,
    y: f32,
    menu_w: f32,
    menu_h: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let (pad_top, pad_right, pad_bottom, pad_left) = MENU_COLLISION_PADDING;
    let max_x = (viewport_w - menu_w - pad_right).max(pad_left);
    let max_y = (viewport_h - menu_h - pad_bottom).max(pad_top);
    (x.clamp(pad_left, max_x), y.clamp(pad_top, max_y))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcPopoverAlign {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcPopoverSide {
    Top,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NcAnchorRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NcPopoverPlacement {
    pub x: f32,
    pub y: f32,
    pub side: NcPopoverSide,
    pub max_height: f32,
}

/// Viewport-aware anchored placement matching `components/ui/dropdown.tsx:150-254` and
/// `components/ui/popover.tsx:54-59`: computes preferred side/align, flips once to the side with
/// more space when overflowing without double-flip bounce, clamps within `margin`, and caps `max_height`.
#[allow(clippy::too_many_arguments)]
pub fn compute_anchored_popover_position(
    anchor: NcAnchorRect,
    content_w: f32,
    content_h: f32,
    viewport_w: f32,
    viewport_h: f32,
    preferred_side: NcPopoverSide,
    align: NcPopoverAlign,
    side_offset: f32,
    margin: f32,
) -> NcPopoverPlacement {
    let space_below = (viewport_h - (anchor.y + anchor.height) - side_offset - margin).max(0.0);
    let space_above = (anchor.y - side_offset - margin).max(0.0);

    let side = match preferred_side {
        NcPopoverSide::Bottom => {
            if content_h <= space_below || space_below >= space_above {
                NcPopoverSide::Bottom
            } else {
                NcPopoverSide::Top
            }
        }
        NcPopoverSide::Top => {
            if content_h <= space_above || space_above >= space_below {
                NcPopoverSide::Top
            } else {
                NcPopoverSide::Bottom
            }
        }
    };

    let available_h = match side {
        NcPopoverSide::Bottom => space_below,
        NcPopoverSide::Top => space_above,
    };
    let effective_h = content_h.min(available_h.max(48.0));

    let raw_y = match side {
        NcPopoverSide::Bottom => anchor.y + anchor.height + side_offset,
        NcPopoverSide::Top => anchor.y - side_offset - effective_h,
    };
    let max_y = (viewport_h - effective_h - margin).max(margin);
    let y = raw_y.clamp(margin, max_y);

    let raw_x = match align {
        NcPopoverAlign::Start => anchor.x,
        NcPopoverAlign::Center => anchor.x + (anchor.width - content_w) * 0.5,
        NcPopoverAlign::End => anchor.x + anchor.width - content_w,
    };
    let max_x = (viewport_w - content_w - margin).max(margin);
    let x = raw_x.clamp(margin, max_x);

    NcPopoverPlacement {
        x,
        y,
        side,
        max_height: available_h.max(48.0),
    }
}

/// Official `components/ui/aside-panel.tsx` width constants.
pub const ASIDE_DEFAULT_WIDTH_PX: f32 = 380.0;
pub const ASIDE_MIN_WIDTH_PX: f32 = 320.0;
pub const ASIDE_MAX_WIDTH_PX: f32 = 720.0;

pub fn clamp_aside_inline_width(width: f32) -> f32 {
    if !width.is_finite() {
        return ASIDE_DEFAULT_WIDTH_PX;
    }
    width.clamp(ASIDE_MIN_WIDTH_PX, ASIDE_MAX_WIDTH_PX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcAsideLayout {
    #[default]
    Inline,
    Overlay,
    /// The caller already positions the overlay and owns its stacking order.
    HostedOverlay,
}

/// Official `components/ui/aside-panel.tsx:179-185`: closes the action menu BEFORE invoking the
/// item's callback, and still closes cleanly when no action callback is supplied.
pub fn invoke_aside_action_menu_item_click(
    close_menu: Option<&mut dyn FnMut()>,
    on_click: Option<&mut dyn FnMut()>,
) {
    if let Some(close) = close_menu {
        close();
    }
    if let Some(action) = on_click {
        action();
    }
}

pub(super) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub(super) type SharedClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub(super) type SharedDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

// ---------------------------------------------------------------------------
// AsidePanel (components/ui/aside-panel.tsx)
// ---------------------------------------------------------------------------

#[derive(IntoElement)]
pub struct NcAsidePanel {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) title: Option<SharedString>,
    pub(super) subtitle: Option<SharedString>,
    pub(super) width_px: f32,
    pub(super) max_width_px: Option<f32>,
    pub(super) layout: NcAsideLayout,
    inline_shadow: bool,
    pub(super) show_back: bool,
    pub(super) content_padding: (f32, f32),
    pub(super) content_scroll: Option<ScrollHandle>,
    focus_rows: Option<u64>,
    focus_insets: Vec<(usize, u16, u16)>,
    content_gap: f32,
    pub(super) header_actions: Option<AnyElement>,
    pub(super) footer: Option<AnyElement>,
    pub(super) on_back: Option<ClickHandler>,
    pub(super) on_close: Option<ClickHandler>,
    pub(super) children: Vec<AnyElement>,
}

impl NcAsidePanel {
    pub const HEADER_GROUP: &'static str = "nc-aside-header";

    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        let title_str: SharedString = title.into();
        Self {
            id: id.into(),
            tokens: *tokens,
            title: (!title_str.is_empty()).then_some(title_str),
            subtitle: None,
            width_px: ASIDE_DEFAULT_WIDTH_PX,
            max_width_px: None,
            layout: NcAsideLayout::Inline,
            inline_shadow: true,
            show_back: false,
            content_padding: (16., 16.),
            content_scroll: None,
            focus_rows: None,
            focus_insets: Vec::new(),
            content_gap: 16.,
            header_actions: None,
            footer: None,
            on_back: None,
            on_close: None,
            children: Vec::new(),
        }
    }

    /// Create an aside panel without a built-in header (`components/ui/aside-panel.tsx:362`).
    pub fn titleless(id: impl Into<ElementId>, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            title: None,
            subtitle: None,
            width_px: ASIDE_DEFAULT_WIDTH_PX,
            max_width_px: None,
            layout: NcAsideLayout::Inline,
            inline_shadow: true,
            show_back: false,
            content_padding: (16., 16.),
            content_scroll: None,
            focus_rows: None,
            focus_insets: Vec::new(),
            content_gap: 16.,
            header_actions: None,
            footer: None,
            on_back: None,
            on_close: None,
            children: Vec::new(),
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = width_px;
        self
    }

    pub fn max_width(mut self, max_width_px: f32) -> Self {
        self.max_width_px = Some(max_width_px);
        self
    }

    pub fn inline_shadow(mut self, enabled:bool)->Self {
        self.inline_shadow=enabled;
        self
    }

    pub fn layout(mut self, layout: NcAsideLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Official `aside-panel.test.ts:27-34`: overlay panels occlude native child views; inline panels do not.
    pub const fn occludes_native_view(&self) -> bool {
        matches!(self.layout, NcAsideLayout::Overlay | NcAsideLayout::HostedOverlay)
    }

    pub fn show_back(mut self, show: bool) -> Self {
        self.show_back = show;
        self
    }

    /// Keep the viewport with its form when the parent temporarily hides this panel.
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.content_scroll = Some(handle.clone());
        self
    }

    /// Opt in for forms with one control group per direct child. The revision
    /// distinguishes new drafts that reuse this panel's element ID.
    pub fn reveal_focused_rows(mut self, revision: u64) -> Self {
        self.focus_rows = Some(revision);
        self
    }

    /// Reveal the controls inside this row without scrolling to include its
    /// non-interactive label or decorative padding. Insets use logical pixels.
    pub fn form_row(mut self, top: u16, bottom: u16, row: impl IntoElement) -> Self {
        self.focus_insets.push((self.children.len(), top, bottom));
        self.child(row)
    }

    /// Spacing between direct form rows, independent of the viewport padding.
    pub fn content_gap(mut self, gap: f32) -> Self {
        self.content_gap = gap;
        self
    }

    pub fn content_padding(mut self, padding: (f32, f32)) -> Self {
        self.content_padding = padding;
        self
    }

    pub fn header_actions(mut self, actions: impl IntoElement) -> Self {
        self.header_actions = Some(actions.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn on_back(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_back = Some(Box::new(handler));
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }
}

impl ParentElement for NcAsidePanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

struct AsideRowFocus {
    handle: FocusHandle,
    _subscription: Subscription,
}

fn reveal_form_row(scroll: &ScrollHandle, index: usize, insets: (u16, u16), window: &mut Window) {
    if !window.last_input_was_keyboard() {
        return;
    }
    let Some(mut row) = scroll.bounds_for_item(index) else {
        return;
    };
    let (above, below) = (px(insets.0 as f32), px(insets.1 as f32));
    if row.size.height > above + below {
        row.origin.y += above;
        row.size.height -= above + below;
    }
    let viewport = scroll.bounds();
    let offset = scroll.offset();
    let top = row.top() + offset.y;
    let bottom = row.bottom() + offset.y;
    if top >= viewport.top() && bottom <= viewport.bottom() {
        return;
    }
    // Chromium centers offscreen fields. When a field is already partly
    // visible, move only far enough to expose the clipped edge.
    let space = viewport.size.height - row.size.height;
    let target = if space <= px(0.) {
        viewport.top() - row.top()
    } else if top >= viewport.bottom() || bottom <= viewport.top() {
        viewport.top() - row.top() + space * 0.5
    } else if top < viewport.top() {
        viewport.top() - row.top()
    } else {
        viewport.bottom() - row.bottom()
    };
    let y = target.clamp(-scroll.max_offset().y, px(0.));
    scroll.set_offset(point(offset.x, y));
    window.refresh();
}

impl RenderOnce for NcAsidePanel {
    fn render(mut self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if let Some(rev) = self.focus_rows {
            let key = SharedString::from(format!("{}-rows-{rev}", self.id));
            let scroll = _window.use_keyed_state(key.clone(), _cx, |_, _| ScrollHandle::new());
            let scroll = self.content_scroll.get_or_insert_with(|| scroll.read(_cx).clone());
            self.children = self.children.into_iter().enumerate().map(|(index, child)| {
                let insets = self.focus_insets.iter().find(|entry| entry.0 == index)
                    .map(|&(_, top, bottom)| (top, bottom)).unwrap_or_default();
                // Dynamic forms reuse a row index for different control types.
                let row_key = SharedString::from(format!("{key}-{index}-{}-{}", insets.0, insets.1));
                let row = _window.use_keyed_state(row_key, _cx, |window, cx| {
                    let handle = cx.focus_handle();
                    let scroll = scroll.clone();
                    let subscription = window.on_focus_in(&handle, cx, move |window, _| {
                        reveal_form_row(&scroll, index, insets, window);
                    });
                    AsideRowFocus { handle, _subscription: subscription }
                });
                div().w_full().flex_none().track_focus(&row.read(_cx).handle)
                    .tab_stop(false).child(child).into_any_element()
            }).collect();
        }
        let t = self.tokens;
        let rtl = crate::i18n::Messages::current(_cx).is_rtl();
        let effective_w = match self.max_width_px {
            Some(cap) if cap > 0.0 => self.width_px.min(cap),
            _ => self.width_px,
        };

        let header = self.title.map(|title_text| {
            let mut close_btn = div()
                .debug_selector(||format!("{}-close",self.id))
                .id((self.id.clone(), "close"))
                .w(px(30.0))
                .h(px(30.0))
                .rounded(px(RADIUS_MD))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(t.foreground)
                .hover(move |s| s.bg(t.muted))
                .child(Icon::new(IconName::X).size(px(18.0)));
            if let Some(on_close) = self.on_close {
                close_btn = close_btn.on_click(move |ev, window, cx| on_close(ev, window, cx));
            }

            let back_btn = self.show_back.then(|| {
                let mut btn = div()
                    .debug_selector(||format!("{}-back",self.id))
                    .id((self.id.clone(), "back"))
                    .w(px(30.0))
                    .h(px(30.0))
                    .rounded(px(RADIUS_MD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(t.muted_foreground)
                    .hover(move |s| s.bg(t.subtle_hover()).text_color(t.foreground))
                    .child(Icon::new(IconName::ArrowLeft).size(px(15.0)));
                if let Some(on_back) = self.on_back {
                    btn = btn.on_click(move |ev, window, cx| on_back(ev, window, cx));
                }
                btn
            });

            div()
                .when(self.header_actions.is_some(), |el| el.group(Self::HEADER_GROUP))
                .w_full()
                .px(px(16.0))
                .py(px(12.0))
                .flex_shrink_0()
                .border_b_1()
                .border_color(t.border.alpha(0.6))
                .flex()
                .flex_row()
                .when(rtl, |row| row.flex_row_reverse())
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .when(rtl, |row| row.flex_row_reverse())
                        .items_center()
                        .gap(px(8.0))
                        .when_some(back_btn, |this, btn| this.child(btn))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.foreground)
                                        .truncate()
                                        .when(rtl, |el| el.text_right())
                                        .child(title_text),
                                )
                                .when_some(self.subtitle, |this, sub| {
                                    this.child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted_foreground)
                                            .truncate()
                                            .when(rtl, |el| el.text_right())
                                            .child(sub),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .when(rtl, |row| row.flex_row_reverse())
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .when_some(self.header_actions, |this, actions| this.child(actions))
                        .child(close_btn),
                )
        });

        let panel = div()
            .id(self.id.clone())
            .w(px(effective_w))
            .max_w_full()
            .h_full()
            .flex_shrink_0()
            .when(matches!(self.layout, NcAsideLayout::Inline), |this| {
                this.rounded_r(px(11.0)).when(self.inline_shadow,|el|el.shadow(t.aside_shadow()))
            })
            .when(matches!(self.layout, NcAsideLayout::Overlay), |this| {
                this.absolute().right_0().top_0().bottom_0()
            })
            .bg(t.background)
            .border_l_1()
            .border_color(t.border.alpha(0.6))
            .flex()
            .flex_col()
            .overflow_hidden()
            .when_some(header, |this, h| this.child(h))
            // Scrollable content (`p-4 space-y-4`)
            .child({
                let body = div()
                    .id((self.id, "content"))
                    .when_some(self.content_scroll.as_ref(), |view, scroll| view.track_scroll(scroll))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .px(px(self.content_padding.0))
                    .py(px(self.content_padding.1))
                    .flex()
                    .flex_col()
                    .gap(px(self.content_gap))
                    .children(self.children);
                if let (Some(_), Some(scroll)) = (self.focus_rows, self.content_scroll.as_ref()) {
                    use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
                    // Radix tracks pointer presence over the whole viewport.
                    // Keyboard scrolling alone should not flash the thumb.
                    const GROUP: &str = "aside-form-viewport";
                    let inside = scroll.bounds().contains(&_window.mouse_position());
                    let bar = Scrollbar::vertical(scroll)
                        .id("aside-form-scrollbar")
                        .mode(ScrollbarMode::Always)
                        .styles(move |style| style
                            .track(|track| track.bg(Hsla::transparent_black()))
                            .thumb(move |thumb| thumb.bg(t.border).width(px(7.)).inset(px(1.)).radius(px(4.))));
                    div().relative().flex_1().min_h_0().w_full().flex().flex_col()
                        .group(GROUP)
                        .child(body)
                        .child(div().id("aside-scroll-layer").absolute().inset_0()
                            .opacity(if inside { 1. } else { 0. })
                            .group_hover(GROUP, |style| style.opacity(1.))
                            .group_active(GROUP, |style| style.opacity(1.))
                            .child(bar))
                        .into_any_element()
                } else {
                    body.into_any_element()
                }
            })
            // Footer (`px-4 py-3 border-t`)
            .when_some(self.footer, |this, footer| {
                this.child(
                    div()
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(t.border.alpha(0.6))
                        .bg(t.background)
                        .child(footer),
                )
            });

        if matches!(self.layout, NcAsideLayout::Overlay) {
            deferred(panel).with_priority(Z_POPOVER).into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

/// Item entry for `NcAsideActionMenu` (`components/ui/aside-panel.tsx:188-210`).
pub struct NcAsideActionMenuItem {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Option<IconName>,
    pub destructive: bool,
    pub on_click: Option<ClickHandler>,
}

impl NcAsideActionMenuItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            destructive: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

/// Reusable `...` action menu for aside panel headers (`components/ui/aside-panel.tsx:159-177`).
/// Closes menu BEFORE invoking any item action; toggles on trigger click and dismisses on outside click / `Escape`.
#[derive(IntoElement)]
pub struct NcAsideActionMenu {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) open: bool,
    pub(super) items: Vec<NcAsideActionMenuItem>,
    pub(super) on_toggle: Option<SharedDismissHandler>,
    pub(super) on_close: Option<SharedDismissHandler>,
}

impl NcAsideActionMenu {
    pub fn new(
        id: impl Into<ElementId>,
        open: bool,
        items: Vec<NcAsideActionMenuItem>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            open,
            items,
            on_toggle: None,
            on_close: None,
        }
    }

    pub fn on_toggle(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcAsideActionMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let on_close = self.on_close;

        let bounds = MenuTriggerBounds::default();
        let trigger_id = format!("{}-trigger", self.id);
        let mut trigger = div()
            .debug_selector(move || trigger_id.clone())
            .id((self.id.clone(), "trigger"))
            .relative().child(bounds.marker())
            .w(px(30.0))
            .h(px(30.0))
            .rounded(px(RADIUS_MD))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(t.muted_foreground)
            .hover(move |s| s.bg(t.muted).text_color(t.foreground))
            .child(Icon::new(IconName::EllipsisVertical).size(px(18.0)));
        if let Some(toggle) = self.on_toggle {
            trigger = trigger.on_click(move |_, window, cx| {
                cx.stop_propagation();
                toggle(window, cx);
            });
        }

        let popover = self.open.then(|| {
            let rows: Vec<AnyElement> = self
                .items
                .into_iter()
                .enumerate()
                .map(|(idx, item)| {
                    let close_cb = on_close.clone();
                    let fg = if item.destructive {
                        t.destructive
                    } else {
                        t.popover_foreground
                    };
                    let hover_bg = if item.destructive {
                        t.destructive.alpha(0.10)
                    } else {
                        t.muted
                    };
                    let selector = item.id.clone();
                    let mut row = div()
                        .debug_selector(move || selector.to_string())
                        .line_height(px(20.))
                        .id((self.id.clone(), SharedString::from(format!("item-{idx}"))))
                        .w_full()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_MD))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(14.0))
                        .text_color(fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .when_some(item.icon, |this, ic| {
                            this.child(Icon::new(ic).size(px(14.0)).text_color(fg))
                        })
                        .child(item.label);

                    let action = item.on_click;
                    row = row.on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        if let Some(close) = &close_cb {
                            close(window, cx);
                        }
                        if let Some(cb) = &action {
                            cb(ev, window, cx);
                        }
                    });
                    row.into_any_element()
                })
                .collect();

            let mut pop = NcPopover::new((self.id.clone(), "popover"), &t).trigger(&bounds)
                .width(160.0)
                .p(4.0)
                .shadow_md();
            if let Some(close_cb) = on_close {
                pop = pop.on_close(move |window, cx| close_cb(window, cx));
            }
            div()
                .absolute()
                .right_0()
                .top(px(34.0))
                .child(pop.child(div().flex().flex_col().children(rows)))
        });

        div()
            .relative()
            .child(trigger)
            .when_some(popover, |this, pop| this.child(pop))
    }
}

// ---------------------------------------------------------------------------
// Dialog & ConfirmDialog (components/ui/dialog.tsx)
// ---------------------------------------------------------------------------

