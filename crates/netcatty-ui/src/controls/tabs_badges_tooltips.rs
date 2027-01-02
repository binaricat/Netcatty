use super::*;

/// Radix roving focus activates the new tab, wraps at either edge, and
/// leaves modified shortcuts and the perpendicular axis to the parent.
pub enum TabAxis {
    Horizontal,
    Vertical,
}

impl TabAxis {
    pub fn target(self, event: &KeyDownEvent, current: usize, count: usize) -> Option<usize> {
        let mods = event.keystroke.modifiers;
        if current >= count || mods.shift || mods.control || mods.platform || mods.alt {
            return None;
        }
        match (self, event.keystroke.key.as_str()) {
            (_, "home" | "pageup") => Some(0),
            (_, "end" | "pagedown") => Some(count - 1),
            (Self::Horizontal, "left" | "arrowleft") | (Self::Vertical, "up" | "arrowup") => {
                Some((current + count - 1) % count)
            }
            (Self::Horizontal, "right" | "arrowright") | (Self::Vertical, "down" | "arrowdown") => {
                Some((current + 1) % count)
            }
            _ => None,
        }
    }
}

/// The active Radix tab panel is a keyboard stop before its own controls.
pub fn tab_panel(id: &'static str) -> Stateful<Div> {
    div().id(id).role(Role::TabPanel).tab_index(0).w_full()
}

#[derive(Debug, Clone)]
pub struct NcSegmentItem {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Option<IconName>,
    pub badge: Option<SharedString>,
}

impl NcSegmentItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            badge: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

/// Official segmented control (`rounded(RADIUS_LG) bg(secondary/60) p(4px)`, active `bg(background) rounded(RADIUS_MD)`).
#[derive(IntoElement)]
pub struct NcSegmentedControl {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) items: Vec<NcSegmentItem>,
    pub(super) selected_id: SharedString,
    pub(super) full_width: bool,
    pub(super) height_px: f32,
    pub(super) track: Option<Hsla>,
    pub(super) border: Option<Hsla>,
    pub(super) tabs: bool,
    small_labels: bool,
    track_padding: f32,
    pub(super) on_select: Option<ValueHandler<SharedString>>,
}

impl NcSegmentedControl {
    pub fn new(
        id: impl Into<ElementId>,
        items: Vec<NcSegmentItem>,
        selected_id: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            items,
            selected_id: selected_id.into(),
            full_width: true,
            height_px: 32.0,
            track: None,
            border: None,
            tabs: false,
            small_labels: false,
            track_padding: 4.,
            on_select: None,
        }
    }

    /// Electron `components/ui/tabs.tsx` geometry: `rounded-md` list, `rounded-sm` triggers,
    /// `text-sm` labels and no gap between triggers. The defaults suit the smaller segmented
    /// controls elsewhere in the app.
    pub fn tabs_layout(mut self) -> Self {
        self.tabs = true;
        self
    }

    /// The 32px notes and tmux bars use text-xs with different track padding.
    pub fn compact_tabs_layout(mut self, padding: f32) -> Self {
        self.tabs = true;
        self.small_labels = true;
        self.track_padding = padding;
        self.height_px = 32. - padding * 2.;
        self
    }

    pub fn track(mut self, color: Hsla) -> Self {
        self.track = Some(color);
        self
    }

    pub fn border(mut self, color: Hsla) -> Self {
        self.border = Some(color);
        self
    }

    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn item_height(mut self, height_px: f32) -> Self {
        self.height_px = height_px;
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcSegmentedControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let selected = self.selected_id;
        let on_select = self.on_select;
        let full = self.full_width;
        let track = self.track.unwrap_or(t.secondary.alpha(0.6));
        let border = self.border;
        let item_h = px(self.height_px);
        let tabs = self.tabs;
        let compact = self.small_labels;
        // Keep one keyboard stop as the selected tab changes. Other segmented
        // controls (e.g. theme choices) are not Radix tabs.
        let focus = tabs.then(|| {
            window.use_keyed_state((self.id.clone(), "tab-focus"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            }).read(cx).clone()
        });
        let navigation = self.items.iter().position(|item| item.id == selected)
            .filter(|_| tabs)
            .map(|index| (index, self.items.iter().map(|item| item.id.clone()).collect::<Vec<_>>()));
        let keyboard = on_select.clone();

        let buttons: Vec<AnyElement> = self
            .items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| {
                let active = item.id == selected;
                let item_id = item.id.clone();
                let cb = on_select.clone();
                let mut btn = div()
                    .id((self.id.clone(), SharedString::from(format!("seg-{idx}"))))
                    .debug_selector(|| format!("{}-{}", self.id, item_id))
                    .h(item_h)
                    .px(px(if tabs { 12.0 } else { 10.0 }))
                    .rounded(px(if tabs { RADIUS_SM } else { RADIUS_MD }))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(5.0))
                    .text_size(px(if compact { 12. } else if tabs { 14.0 } else { 12.5 }))
                    .font_weight(FontWeight::MEDIUM)
                    .when(full, |this| this.flex_1().min_w_0())
                    .when(tabs, |this| this.role(Role::Tab).aria_selected(active).aria_label(item.label.clone()))
                    .when_some(focus.as_ref().filter(|_| active), |this, focus| {
                        this.track_focus(focus).tab_index(0)
                    })
                    .when(active, |this| {
                        this.bg(t.background)
                            .text_color(t.foreground)
                            .shadow(t.card_shadow())
                    })
                    .when(!active, |this| {
                        this.text_color(t.muted_foreground)
                            .hover(move |s| s.text_color(t.foreground))
                    })
                    .when_some(item.icon, |this, icon| {
                        this.child(Icon::new(icon).size(px(13.0)))
                    })
                    .child(div().truncate().child(item.label))
                    .when_some(item.badge, |this, badge| {
                        this.child(
                            div()
                                .rounded_full()
                                .bg(t.secondary)
                                .px(px(6.0))
                                .text_size(px(10.0))
                                .text_color(t.muted_foreground)
                                .flex_shrink_0()
                                .child(badge),
                        )
                    });
                if let Some(handler) = cb {
                    let focus = focus.clone();
                    btn = btn.on_click(move |_, window, cx| {
                        if let Some(handle) = &focus {
                            window.focus(handle, cx);
                            if active { return; }
                        }
                        handler(item_id.clone(), window, cx);
                    });
                }
                btn.into_any_element()
            })
            .collect();

        div()
            .id(self.id)
            .when(tabs, |this| this.role(Role::TabList))
            .when_some(navigation.zip(keyboard), |this, ((index, ids), handler)| {
                this.on_key_down(move |event, window, cx| {
                    let Some(next) = TabAxis::Horizontal.target(event, index, ids.len()) else { return };
                    if next != index {
                        handler(ids[next].clone(), window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                })
            })
            .p(px(self.track_padding))
            .rounded(px(if tabs { RADIUS_MD } else { RADIUS_LG }))
            .bg(track)
            .when_some(border, |this, color| this.border_1().border_color(color))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if tabs { 0.0 } else { 2.0 }))
            .when(full, |this| this.w_full())
            .when(tabs && !full, |this| this.flex_wrap().max_w_full())
            .children(buttons)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcTabsVariant {
    #[default]
    Pill,
    Underline,
}

#[derive(IntoElement)]
pub struct NcTabs {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) items: Vec<NcSegmentItem>,
    pub(super) selected_id: SharedString,
    pub(super) variant: NcTabsVariant,
    pub(super) pill_track: Option<Hsla>,
    pub(super) on_select: Option<ValueHandler<SharedString>>,
}

impl NcTabs {
    pub fn new(
        id: impl Into<ElementId>,
        items: Vec<NcSegmentItem>,
        selected_id: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            items,
            selected_id: selected_id.into(),
            variant: NcTabsVariant::Pill,
            pill_track: None,
            on_select: None,
        }
    }

    pub fn pill_track(mut self, color: Hsla) -> Self {
        self.pill_track = Some(color);
        self
    }

    pub fn variant(mut self, variant: NcTabsVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcTabs {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if self.variant == NcTabsVariant::Pill {
            let mut seg = NcSegmentedControl::new(self.id, self.items, self.selected_id, &self.tokens)
                .full_width(false);
            if let Some(track) = self.pill_track {
                seg = seg.track(track);
            }
            if let Some(cb) = self.on_select {
                seg = seg.on_select(move |id, window, cx| cb(id, window, cx));
            }
            return seg.into_any_element();
        }

        let t = self.tokens;
        let selected = self.selected_id;
        let on_select = self.on_select;
        let tabs: Vec<AnyElement> = self
            .items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| {
                let active = item.id == selected;
                let item_id = item.id.clone();
                let cb = on_select.clone();
                let mut tab = div()
                    .id((self.id.clone(), SharedString::from(format!("tab-{idx}"))))
                    .px(px(12.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if active {
                        t.primary
                    } else {
                        Hsla::transparent_black()
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(13.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        t.foreground
                    } else {
                        t.muted_foreground
                    })
                    .when(!active, |this| {
                        this.hover(move |s| s.text_color(t.foreground))
                    })
                    .when_some(item.icon, |this, icon| {
                        this.child(Icon::new(icon).size(px(13.0)))
                    })
                    .child(item.label);
                if let Some(handler) = cb {
                    tab = tab.on_click(move |_, window, cx| handler(item_id.clone(), window, cx));
                }
                tab.into_any_element()
            })
            .collect();

        div()
            .id(self.id)
            .w_full()
            .border_b_1()
            .border_color(t.border)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .children(tabs)
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Badge & Tooltip
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcBadgeVariant {
    #[default]
    Default,
    Secondary,
    Outline,
    Destructive,
    Success,
    Warning,
    Info,
}

#[derive(IntoElement)]
pub struct NcBadge {
    pub(super) tokens: UiTokens,
    pub(super) label: SharedString,
    pub(super) variant: NcBadgeVariant,
    pub(super) icon: Option<IconName>,
}

impl NcBadge {
    pub fn new(label: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            label: label.into(),
            variant: NcBadgeVariant::Default,
            icon: None,
        }
    }

    pub fn variant(mut self, variant: NcBadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for NcBadge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let (bg, fg, border) = match self.variant {
            NcBadgeVariant::Default => (t.primary, t.primary_foreground, None),
            NcBadgeVariant::Secondary => (t.secondary, t.secondary_foreground, None),
            NcBadgeVariant::Outline => (Hsla::transparent_black(), t.foreground, Some(t.border)),
            NcBadgeVariant::Destructive => (t.destructive, t.destructive_foreground, None),
            NcBadgeVariant::Success => {
                let c = t.emerald();
                (c.alpha(0.14), c, Some(c.alpha(0.30)))
            }
            NcBadgeVariant::Warning => {
                let c = t.amber();
                (c.alpha(0.14), c, Some(c.alpha(0.30)))
            }
            NcBadgeVariant::Info => {
                let c = t.sky();
                (c.alpha(0.14), c, Some(c.alpha(0.30)))
            }
        };

        div()
            .px(px(10.0))
            .py(px(2.0))
            .rounded(px(RADIUS_FULL))
            .bg(bg)
            .text_color(fg)
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .flex_shrink_0()
            .when_some(border, |this, bc| this.border_1().border_color(bc))
            .when_some(self.icon, |this, icon| {
                this.child(Icon::new(icon).size(px(11.0)))
            })
            .child(self.label)
    }
}

/// Continuous animated loading spinner (`components/ui/spinner.tsx`: Lucide `Loader2` `animate-spin`).
#[derive(IntoElement)]
pub struct NcSpinner {
    pub(super) size_px: f32,
    pub(super) color: Option<Hsla>,
}

impl NcSpinner {
    pub fn new() -> Self {
        Self {
            size_px: 16.0,
            color: None,
        }
    }

    pub fn size(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl Default for NcSpinner {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for NcSpinner {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut s = KitSpinner::new()
            .icon(Icon::new(IconName::LoaderCircle).size(px(self.size_px)));
        if let Some(color) = self.color {
            s = s.color(color);
        }
        s
    }
}

/// Reusable collapsible disclosure wrapper (`components/ui/collapsible.tsx`) backed by `gpui-kit`
/// `Collapsible` with click + `Enter`/`Space` trigger toggle support.
#[derive(IntoElement)]
pub struct NcCollapsible {
    pub(super) id: ElementId,
    pub(super) open: bool,
    pub(super) disabled: bool,
    pub(super) trigger: Option<AnyElement>,
    pub(super) content: Option<AnyElement>,
    pub(super) on_toggle: Option<ValueHandler<bool>>,
}

impl NcCollapsible {
    pub fn new(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            disabled: false,
            trigger: None,
            content: None,
            on_toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn trigger(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcCollapsible {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let next = !self.open;
        let disabled = self.disabled;
        let on_toggle = self.on_toggle;

        let trigger_el = self.trigger.map(|trig| {
            let mut wrap = div()
                .id((self.id.clone(), "trigger"))
                .when(!disabled, |this| this.cursor_pointer())
                .when(disabled, |this| this.opacity(0.5).cursor_default())
                .child(trig);
            if !disabled {
                if let Some(cb) = on_toggle {
                    let key_cb = cb.clone();
                    wrap = wrap
                        .on_click(move |_, window, cx| cb(next, window, cx))
                        .on_key_down(move |ev, window, cx| {
                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                key_cb(next, window, cx);
                            }
                        });
                }
            }
            wrap
        });

        let mut col = KitCollapsible::new()
            .motion_id(self.id)
            .open(self.open);
        if let Some(trig) = trigger_el {
            col = col.child(trig);
        }
        if let Some(body) = self.content {
            col = col.content(body);
        }
        col
    }
}

/// GPUI measures hover views at min-content size before positioning them.
/// Reserve space for the Kit popup's margins, padding and border around the text.
pub fn tooltip_content(window: &Window) -> Div {
    div()
        .max_w((window.viewport_size().width - px(64.)).clamp(px(1.), px(384.)))
        .whitespace_normal()
}

pub fn text_tooltip(text: impl Into<SharedString>) -> gpui_kit::component::tooltip::Tooltip {
    let text = text.into();
    gpui_kit::component::tooltip::Tooltip::element(move |window, _| {
        tooltip_content(window).child(text.clone())
    })
}

/// Show the full label on hover when its parent truncates the rendered text.
pub fn text_with_overflow_tooltip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> InteractiveText {
    let label = label.into();
    let text = StyledText::new(label.clone());
    let layout = text.layout().clone();
    InteractiveText::new(id, text).tooltip(move |_, window, cx| {
        (layout.text() != label.as_ref()).then(|| text_tooltip(label.clone()).build(window, cx))
    })
}

pub(super) struct NcTooltipView {
    pub(super) text: SharedString,
    pub(super) tokens: UiTokens,
}

impl Render for NcTooltipView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(384.)))
            .whitespace_normal()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(self.tokens.primary)
            .text_color(self.tokens.primary_foreground)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .shadow_md()
            .child(self.text.clone())
    }
}

/// Build a native GPUI hover tooltip view (`components/ui/tooltip.tsx` parity, `shell-438`).
pub fn nc_tooltip_builder(
    text: impl Into<SharedString>,
    tokens: UiTokens,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |_window, cx| {
        cx.new(|_| NcTooltipView {
            text: text.clone(),
            tokens,
        })
        .into()
    }
}

/// Themed tooltip surface (`components/ui/tooltip.tsx`: `bg-primary text-primary-foreground rounded-md px-3 py-1.5 text-xs`).
#[derive(IntoElement)]
pub struct NcTooltip {
    pub(super) tokens: UiTokens,
    pub(super) text: SharedString,
    pub(super) shortcut: Option<SharedString>,
    pub(super) portal_layer: NcPortalLayer,
}

impl NcTooltip {
    pub fn new(text: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            text: text.into(),
            shortcut: None,
            portal_layer: NcPortalLayer::Default,
        }
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn in_dialog(mut self) -> Self {
        self.portal_layer = NcPortalLayer::Dialog;
        self
    }
}

impl RenderOnce for NcTooltip {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let _ = self.portal_layer;
        div()
            .max_w((window.viewport_size().width - px(16.)).clamp(px(1.), px(384.)))
            .whitespace_normal()
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(RADIUS_MD))
            .bg(t.primary)
            .text_color(t.primary_foreground)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_size(px(12.0))
            .child(div().min_w_0().child(self.text))
            .when_some(self.shortcut, |this, key| {
                this.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(t.primary_foreground.alpha(0.16))
                        .text_size(px(10.5))
                        .text_color(t.primary_foreground)
                        .child(key),
                )
            })
    }
}
