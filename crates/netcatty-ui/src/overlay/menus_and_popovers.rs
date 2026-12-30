use super::*;

/// A trigger owns the entire click. If outside dismissal runs on its mouse-down,
/// the subsequent click sees a closed menu and immediately opens it again.
#[derive(Clone, Default)]
pub struct MenuTriggerBounds(Rc<std::cell::Cell<Option<Bounds<Pixels>>>>);

impl MenuTriggerBounds {
    pub fn marker(&self) -> impl IntoElement + use<> {
        let bounds = self.0.clone();
        canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
            .absolute().inset_0()
    }

    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.0.get()
    }

    fn owns_press(&self, ev: &MouseDownEvent) -> bool {
        ev.button == MouseButton::Left && self.bounds().is_some_and(|b| b.contains(&ev.position))
    }
}


#[derive(IntoElement)]
pub struct NcPopover {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) width_px: Option<f32>,
    pub(super) padding_px: f32,
    pub(super) use_shadow_md: bool,
    pub(super) position: Option<(f32, f32)>,
    pub(super) deferred_priority: Option<usize>,
    trigger: Option<MenuTriggerBounds>,
    pub(super) on_close: Option<SharedDismissHandler>,
    pub(super) children: Vec<AnyElement>,
}

impl NcPopover {
    pub fn new(id: impl Into<ElementId>, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            width_px: None,
            padding_px: 8.0,
            use_shadow_md: false,
            position: None,
            deferred_priority: Some(Z_POPOVER),
            trigger: None,
            on_close: None,
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    pub fn p(mut self, padding_px: f32) -> Self {
        self.padding_px = padding_px;
        self
    }

    /// Use official Tailwind `shadow-md` elevation (`components/ui/popover.tsx:64`).
    pub fn shadow_md(mut self) -> Self {
        self.use_shadow_md = true;
        self
    }

    /// Position absolutely at `(x, y)` in window coordinates (e.g. from `compute_anchored_popover_position`).
    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = Some((x, y));
        self
    }

    /// Scope this popover above modal dialogs (`components/ui/portal-container.tsx` parity).
    pub fn in_dialog(mut self) -> Self {
        self.deferred_priority = Some(Z_DIALOG_POPOVER);
        self
    }

    pub fn portal_layer(mut self, layer: NcPortalLayer) -> Self {
        self.deferred_priority = Some(layer.priority());
        self
    }

    pub fn deferred_priority(mut self, priority: usize) -> Self {
        self.deferred_priority = Some(priority);
        self
    }

    pub fn non_deferred(mut self) -> Self {
        self.deferred_priority = None;
        self
    }

    pub fn trigger(mut self, trigger: &MenuTriggerBounds) -> Self {
        self.trigger = Some(trigger.clone());
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for NcPopover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcPopover {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let shadow = if self.use_shadow_md {
            t.shadow_md()
        } else {
            t.popover_shadow()
        };
        let mut panel = div()
            .id(self.id)
            .when_some(self.position, |this, (x, y)| {
                this.absolute().left(px(x)).top(px(y))
            })
            .when_some(self.width_px, |this, w| this.w(px(w)))
            .p(px(self.padding_px))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border.alpha(0.60))
            .bg(t.popover)
            .text_color(t.popover_foreground)
            .shadow(shadow)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(self.children);

        if let Some(on_close) = self.on_close {
            let on_out = on_close.clone();
            let trigger = self.trigger;
            panel = panel
                .on_mouse_down_out(move |ev, window, cx| {
                    if !trigger.as_ref().is_some_and(|t| t.owns_press(ev)) {
                        on_out(window, cx);
                    }
                })
                .on_key_down(move |ev, window, cx| {
                    if ev.keystroke.key == "escape" {
                        cx.stop_propagation();
                        on_close(window, cx);
                    }
                });
        }

        if let Some(priority) = self.deferred_priority {
            deferred(panel).with_priority(priority).into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

/// Wrapping keyboard step helper for `NcDropdown` (`components/ui/dropdown.tsx:311-350`).
pub fn step_dropdown_index(current: Option<usize>, count: usize, delta: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let next = match current {
        None => {
            if delta >= 0 {
                0
            } else {
                count - 1
            }
        }
        Some(idx) => {
            let signed = idx as isize + delta;
            signed.rem_euclid(count as isize) as usize
        }
    };
    Some(next)
}

/// Reusable controlled dropdown menu surface (`components/ui/dropdown.tsx`).
/// Renders nothing when `!open`, supports outside-click + `Escape` dismiss, optional viewport-clamped
/// anchor position, and dialog-safe portal layering.
#[derive(IntoElement)]
pub struct NcDropdown {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) open: bool,
    pub(super) width_px: Option<f32>,
    pub(super) max_height_px: Option<f32>,
    pub(super) position: Option<(f32, f32)>,
    pub(super) portal_layer: NcPortalLayer,
    pub(super) on_close: Option<SharedDismissHandler>,
    pub(super) children: Vec<AnyElement>,
}

impl NcDropdown {
    pub fn new(id: impl Into<ElementId>, open: bool, tokens: &UiTokens) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            open,
            width_px: None,
            max_height_px: None,
            position: None,
            portal_layer: NcPortalLayer::Default,
            on_close: None,
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = Some(height_px);
        self
    }

    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = Some((x, y));
        self
    }

    pub fn in_dialog(mut self) -> Self {
        self.portal_layer = NcPortalLayer::Dialog;
        self
    }

    pub fn portal_layer(mut self, layer: NcPortalLayer) -> Self {
        self.portal_layer = layer;
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for NcDropdown {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcDropdown {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let mut pop = NcPopover::new(self.id.clone(), &self.tokens)
            .p(4.0)
            .shadow_md()
            .portal_layer(self.portal_layer);
        if let Some(w) = self.width_px {
            pop = pop.width(w);
        }
        if let Some((x, y)) = self.position {
            pop = pop.position(x, y);
        }
        if let Some(on_close) = self.on_close {
            pop = pop.on_close(move |window, cx| on_close(window, cx));
        }
        if let Some(max_h) = self.max_height_px {
            pop = pop.child(
                div()
                    .id((self.id, "scroll"))
                    .w_full()
                    .max_h(px(max_h))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(self.children),
            );
        } else {
            pop = pop.children(self.children);
        }
        pop.into_any_element()
    }
}

pub enum NcContextMenuEntry {
    Item {
        id: SharedString,
        label: SharedString,
        icon: Option<IconName>,
        shortcut: Option<SharedString>,
        checkmark: bool,
        custom_icon: Option<AnyElement>,
        inset: bool,
        destructive: bool,
        disabled: bool,
        on_click: Option<ClickHandler>,
    },
    Checkbox {
        id: SharedString,
        label: SharedString,
        checked: bool,
        shortcut: Option<SharedString>,
        disabled: bool,
        on_click: Option<ClickHandler>,
    },
    Radio {
        id: SharedString,
        label: SharedString,
        selected: bool,
        shortcut: Option<SharedString>,
        disabled: bool,
        on_click: Option<ClickHandler>,
    },
    Label {
        text: SharedString,
        inset: bool,
    },
    Submenu {
        id: SharedString,
        label: SharedString,
        icon: Option<IconName>,
        inset: bool,
        disabled: bool,
        open: bool,
        entries: Vec<NcContextMenuEntry>,
        hint: Option<(IconName, SharedString)>,
        on_enter: Option<SharedDismissHandler>,
        on_exit: Option<SharedDismissHandler>,
        on_click: Option<ClickHandler>,
    },
    Separator,
}

impl NcContextMenuEntry {
    pub fn item(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::Item {
            id: id.into(),
            label: label.into(),
            icon: None,
            shortcut: None,
            checkmark: false,
            custom_icon: None,
            inset: false,
            destructive: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn checkbox(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        checked: bool,
    ) -> Self {
        Self::Checkbox {
            id: id.into(),
            label: label.into(),
            checked,
            shortcut: None,
            disabled: false,
            on_click: None,
        }
    }

    pub fn radio(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
    ) -> Self {
        Self::Radio {
            id: id.into(),
            label: label.into(),
            selected,
            shortcut: None,
            disabled: false,
            on_click: None,
        }
    }

    pub fn label(text: impl Into<SharedString>) -> Self {
        Self::Label {
            text: text.into(),
            inset: false,
        }
    }

    pub fn submenu(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        open: bool,
        entries: Vec<NcContextMenuEntry>,
    ) -> Self {
        Self::Submenu {
            id: id.into(),
            label: label.into(),
            icon: None,
            inset: false,
            disabled: false,
            open,
            entries,
            hint: None,
            on_enter: None,
            on_exit: None,
            on_click: None,
        }
    }

    pub fn submenu_hint(mut self, icon: IconName, text: impl Into<SharedString>) -> Self {
        if let Self::Submenu {hint,..} = &mut self {
            *hint=Some((icon,text.into()));
        }
        self
    }

    pub fn on_submenu_exit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        if let Self::Submenu { on_exit, .. } = &mut self {
            *on_exit = Some(Rc::new(handler));
        }
        self
    }

    pub fn on_submenu_enter(mut self, handler: impl Fn(&mut Window, &mut App)+'static) -> Self {
        if let Self::Submenu {on_enter,..} = &mut self {
            *on_enter=Some(Rc::new(handler));
        }
        self
    }

    pub fn inset(mut self) -> Self {
        match &mut self {
            Self::Item { inset, .. }
            | Self::Label { inset, .. }
            | Self::Submenu { inset, .. } => *inset = true,
            _ => {}
        }
        self
    }

    pub fn with_icon(mut self, icon: IconName) -> Self {
        match &mut self {
            Self::Item { icon: slot, .. } | Self::Submenu { icon: slot, .. } => *slot = Some(icon),
            _ => {}
        }
        self
    }

    pub fn with_icon_element(mut self, image: AnyElement) -> Self {
        if let Self::Item { custom_icon, .. } = &mut self {
            *custom_icon = Some(image);
        }
        self
    }

    /// A trailing state indicator, independent of the leading command icon.
    pub fn with_checkmark(mut self, show: bool) -> Self {
        if let Self::Item { checkmark, .. } = &mut self {
            *checkmark = show;
        }
        self
    }

    pub fn with_shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s: SharedString = shortcut.into();
        let val = (!s.is_empty()).then_some(s);
        match &mut self {
            Self::Item { shortcut: slot, .. }
            | Self::Checkbox { shortcut: slot, .. }
            | Self::Radio { shortcut: slot, .. } => *slot = val,
            _ => {}
        }
        self
    }

    pub fn destructive(mut self) -> Self {
        if let Self::Item { destructive, .. } = &mut self {
            *destructive = true;
        }
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        match &mut self {
            Self::Item { disabled, .. }
            | Self::Checkbox { disabled, .. }
            | Self::Radio { disabled, .. }
            | Self::Submenu { disabled, .. } => *disabled = is_disabled,
            _ => {}
        }
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        match &mut self {
            Self::Item { on_click, .. }
            | Self::Checkbox { on_click, .. }
            | Self::Radio { on_click, .. }
            | Self::Submenu { on_click, .. } => *on_click = Some(Box::new(handler)),
            _ => {}
        }
        self
    }
}

#[derive(IntoElement)]
pub struct NcContextMenu {
    standard_icon_size: Option<f32>,
    fit_viewport: bool,
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) min_width_px: f32,
    pub(super) position: Option<Point<Pixels>>,
    trigger: Option<MenuTriggerBounds>,
    pub(super) on_close: Option<SharedDismissHandler>,
    pub(super) entries: Vec<NcContextMenuEntry>,
}

impl NcContextMenu {
    pub fn new(
        id: impl Into<ElementId>,
        entries: Vec<NcContextMenuEntry>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            min_width_px: 180.0,
            standard_icon_size: None,
            fit_viewport: false,
            position: None,
            trigger: None,
            on_close: None,
            entries,
        }
    }

    pub fn min_w(mut self, width_px: f32) -> Self {
        self.min_width_px = width_px;
        self
    }

    /// Electron ContextMenuItem uses 20px text lines, 16px icons and contiguous rows.
    pub fn standard_rows(mut self, icon_size: f32) -> Self { self.standard_icon_size = Some(icon_size); self }

    /// Keep variable-length, single-level command lists inside the window.
    pub fn fit_viewport(mut self, enabled: bool) -> Self {
        self.fit_viewport = enabled && self.entries.iter().all(|entry| matches!(entry, NcContextMenuEntry::Item { .. }));
        self
    }

    /// Anchor to the pointer in window coordinates and fit the measured menu to the viewport.
    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = Some(point(px(x), px(y)));
        self
    }

    pub fn trigger(mut self, trigger: &MenuTriggerBounds) -> Self {
        self.trigger = Some(trigger.clone());
        self
    }

    /// Dismiss callback triggered on outside click (`on_mouse_down_out`) and `Escape` keydown.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

pub(super) fn render_context_menu_entries(
    standard_icon_size: Option<f32>,
    popup_bounds: &mut Vec<Rc<std::cell::Cell<Option<Bounds<Pixels>>>>>,
    entries: Vec<NcContextMenuEntry>,
    root_focus: &MenuFocus,
    keyboard: &mut MenuRows,
    window: &mut Window,
    cx: &mut App,
    t: UiTokens,
    on_close: Option<SharedDismissHandler>,
) -> Vec<AnyElement> {
    entries
        .into_iter()
        .enumerate()
        .map(|(idx, entry)| match entry {
            NcContextMenuEntry::Separator => div()
                .w_full()
                .h(px(1.0))
                .my(px(4.0))
                .bg(t.border.alpha(0.6))
                .into_any_element(),
            NcContextMenuEntry::Label { text, inset } => div()
                .w_full()
                .py(px(6.0))
                .pr(px(8.0))
                .pl(px(if inset { 32.0 } else { 8.0 }))
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.foreground)
                .child(text)
                .into_any_element(),
            NcContextMenuEntry::Checkbox {
                id,
                label,
                checked,
                shortcut,
                disabled,
                on_click,
            } => {
                let mut row = div()
                    .id((SharedString::from(format!("{id}-{idx}")), idx))
                    .role(Role::MenuItem).aria_label(label.clone()).w_full()
                    .pl(px(8.0))
                    .pr(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .text_color(t.popover_foreground)
                    .when(disabled, |this| this.opacity(0.5).cursor_default())
                    .when(!disabled, |this| {
                        this.cursor_pointer().hover(move |s| s.bg(t.list_item_hover_bg()))
                    })
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(checked, |this| {
                                this.child(
                                    Icon::new(IconName::Check)
                                        .size(px(13.0))
                                        .text_color(t.foreground),
                                )
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when_some(shortcut.filter(|s| !s.is_empty()), |this, sc| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .pl(px(16.0))
                                .text_size(px(11.5))
                                .text_color(t.muted_foreground)
                                .child(sc),
                        )
                    });
                if !disabled {
                    if let Some(cb) = on_click {
                        let root = root_focus.clone();
                        row = keyboard.click_item(row, &label, Rc::new(move |ev, w, cx| {
                            root.restore_after_selection(w, cx);
                            cb(ev, w, cx);
                        }), false, t.list_item_active_bg(), cx);
                    }
                }
                row.into_any_element()
            }
            NcContextMenuEntry::Radio {
                id,
                label,
                selected,
                shortcut,
                disabled,
                on_click,
            } => {
                let mut row = div()
                    .id((SharedString::from(format!("{id}-{idx}")), idx))
                    .debug_selector({let selector=id.clone();move||selector.to_string()})
                    .role(Role::MenuItem).aria_label(label.clone()).w_full()
                    .pl(px(8.0))
                    .pr(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .text_color(t.popover_foreground)
                    .when(disabled, |this| this.opacity(0.5).cursor_default())
                    .when(!disabled, |this| {
                        this.cursor_pointer().hover(move |s| s.bg(t.list_item_hover_bg()))
                    })
                    .child(
                        div()
                            .w(px(14.0))
                            .h(px(14.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |this| {
                                this.child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded(px(RADIUS_FULL))
                                        .bg(t.foreground),
                                )
                            }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when_some(shortcut.filter(|s| !s.is_empty()), |this, sc| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .pl(px(16.0))
                                .text_size(px(11.5))
                                .text_color(t.muted_foreground)
                                .child(sc),
                        )
                    });
                if !disabled {
                    if let Some(cb) = on_click {
                        let root = root_focus.clone();
                        row = keyboard.click_item(row, &label, Rc::new(move |ev, w, cx| {
                            root.restore_after_selection(w, cx);
                            cb(ev, w, cx);
                        }), false, t.list_item_active_bg(), cx);
                    }
                }
                row.into_any_element()
            }
            NcContextMenuEntry::Submenu {
                id,
                label,
                icon,
                inset,
                disabled,
                open,
                entries: sub_entries,
                hint,
                on_enter,
                on_exit,
                on_click,
            } => {
                let child_focus = window.use_keyed_state(
                    SharedString::from(format!("{id}-submenu-focus")), cx, |_, cx| MenuFocus::child(cx),
                ).read(cx).clone();
                let mut trigger = div()
                    .id((SharedString::from(format!("{id}-{idx}")), idx))
                    .debug_selector({let selector=id.clone();move||selector.to_string()})
                    .role(Role::MenuItem).aria_label(label.clone()).aria_expanded(open)
                    .w_full()
                    .pl(px(if inset { 32.0 } else { 8.0 }))
                    .pr(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .text_color(t.popover_foreground)
                    .when(open, |this| this.bg(t.list_item_active_bg()))
                    .when(disabled, |this| this.opacity(0.5).cursor_default())
                    .when(!disabled, |this| {
                        this.cursor_pointer().hover(move |s| s.bg(t.list_item_hover_bg()))
                    })
                    .when_some(icon, |this, ic| {
                        this.child(Icon::new(ic).size(px(13.0)).text_color(t.muted_foreground))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when_some(hint, |el,(ic,label)| el.child(div().flex().flex_shrink_0().items_center().gap(px(4.)).text_size(px(10.)).text_color(t.muted_foreground).child(Icon::new(ic).size(px(12.))).child(label.clone())))
                    .when_some(on_enter.filter(|_| !disabled), |el,open| el.on_hover(move |inside,w,cx| {
                        if *inside {open(w,cx)}
                    }))
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(13.0))
                            .text_color(t.muted_foreground),
                    );
                if !disabled {
                    if let Some(cb) = on_click {
                        let child = child_focus.clone();
                        trigger = keyboard.click_item(trigger, &label, Rc::new(move |ev, w, cx| {
                            cb(ev, w, cx);
                            if matches!(ev, ClickEvent::Keyboard(_)) { child.focus_first(w, cx); }
                        }), true, t.accent, cx);
                    }
                }
                let sub_panel = (open && !disabled).then(|| {
                    let trigger_focus = keyboard.last_handle();
                    let mut child = child_focus.rows();
                    let sub_items = render_context_menu_entries(standard_icon_size, popup_bounds, sub_entries, root_focus, &mut child, window, cx, t, on_close.clone());
                    let close_all = on_close.clone();
                    let back: SharedDismissHandler = Rc::new(move |w, cx| {
                        if let Some(exit) = &on_exit { exit(w, cx); }
                        if let Some(trigger) = &trigger_focus { trigger.focus(w, cx); }
                    });
                    let bounds=Rc::new(std::cell::Cell::new(None));
                    popup_bounds.push(bounds.clone());
                    div().id(SharedString::from(format!("{id}-submenu"))).role(Role::Menu)
                        .absolute()
                        .top_0()
                        .left_full()
                        // Submenus extend beyond the root hitbox. Don't let presses
                        // focus the panel below and dismiss the menu before mouse-up.
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .ml(px(6.0))
                        .min_w(px(160.0))
                        .p(px(4.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(t.border.alpha(0.75))
                        .bg(t.popover)
                        .shadow(t.popover_shadow())
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .children(sub_items)
                        .child(canvas(move |b,_,_|bounds.set(Some(b)),|_,_,_,_|{}).absolute().inset_0())
                        .map(|panel| child.panel_with_back(panel, move |w, cx| {
                            if let Some(close) = &close_all { close(w, cx); }
                        }, Some(back)))
                });
                div()
                    .relative()
                    .w_full()
                    .child(trigger)
                    .when_some(sub_panel, |this, panel| this.child(panel))
                    .into_any_element()
            }
            NcContextMenuEntry::Item {
                id,
                label,
                icon,
                shortcut,
                checkmark,
                custom_icon,
                inset,
                destructive,
                disabled,
                on_click,
            } => {
                let fg = if destructive {
                    t.destructive
                } else {
                    t.popover_foreground
                };
                let hover_bg = if destructive {
                    t.destructive.alpha(0.14)
                } else {
                    t.list_item_hover_bg()
                };
                let shortcut_id = id.clone();
                let state_id = id.clone();
                let mut row = div()
                    .id((SharedString::from(format!("{id}-{idx}")), idx))
                    .debug_selector(move || id.to_string())
                    .role(Role::MenuItem)
                    .aria_label(label.clone())
                    .w_full()
                    .flex_shrink_0()
                    .pl(px(if inset { 32.0 } else { 8.0 }))
                    .pr(px(8.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(13.0))
                    .when(standard_icon_size.is_some(), |row| row.text_size(px(14.)).line_height(px(20.)))
                    .text_color(fg)
                    .when(disabled, |this| this.opacity(0.45).cursor_default())
                    .when(!disabled, |this| {
                        this.cursor_pointer().hover(move |s| s.bg(hover_bg))
                    })
                    .when_some(custom_icon, |this, image| this.child(image))
                    .when_some(icon, |this, ic| {
                        this.child(
                            Icon::new(ic).size(px(standard_icon_size.unwrap_or(13.)))
                                .text_color(if standard_icon_size.is_some() || destructive { fg } else { t.muted_foreground }),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when(checkmark, |this| this.child(
                        div().debug_selector(move || format!("{state_id}-checked"))
                            .flex_shrink_0().child(Icon::new(IconName::Check).size(px(13.0))),
                    ))
                    .when_some(shortcut.filter(|s| !s.is_empty()), |this, sc| {
                        this.child(
                            div()
                                .debug_selector(move || format!("{shortcut_id}-shortcut"))
                                .flex_shrink_0()
                                .pl(px(16.0))
                                .text_size(px(11.5))
                                .text_color(t.muted_foreground.alpha(0.85))
                                .child(sc),
                        )
                    });
                if !disabled {
                    if let Some(cb) = on_click {
                        let root = root_focus.clone();
                        row = keyboard.click_item(row, &label, Rc::new(move |ev, w, cx| {
                            root.restore_after_selection(w, cx);
                            cb(ev, w, cx);
                        }), false, t.list_item_active_bg(), cx);
                    }
                }
                row.into_any_element()
            }
        })
        .collect()
}

impl RenderOnce for NcContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let mut submenus = Vec::new();
        let focus = window.use_keyed_state(
            SharedString::from(format!("{}-keyboard", self.id)), cx, |w, cx| MenuFocus::open(w, cx),
        ).read(cx).clone();
        let mut keyboard = focus.rows();
        let dismiss = self.on_close.map(|close| {
            let focus = focus.clone();
            Rc::new(move |w: &mut Window, cx: &mut App| { focus.restore(w, cx); close(w, cx); }) as SharedDismissHandler
        });
        let scroll = self.fit_viewport.then(|| {
            let handle = window.use_keyed_state(
                SharedString::from(format!("{}-scroll", self.id)), cx, |_, _| ScrollHandle::new(),
            ).read(cx).clone();
            let indices = self.entries.iter().enumerate().filter_map(|(i, entry)| {
                matches!(entry, NcContextMenuEntry::Item { disabled: false, on_click: Some(_), .. }).then_some(i)
            }).collect();
            (handle, indices)
        });
        let items = render_context_menu_entries(self.standard_icon_size, &mut submenus, self.entries, &focus, &mut keyboard, window, cx, t, dismiss.clone());

        let menu_id = self.id.clone();
        let mut panel = div()
            .id(self.id)
            .debug_selector(move || menu_id.to_string())
            .role(Role::Menu)
            .min_w(px(self.min_width_px))
            .when(self.fit_viewport, |el| {
                let size = window.viewport_size();
                el.max_h((size.height - px(48.)).max(px(40.)))
                    .max_w((size.width - px(28.)).max(px(self.min_width_px)))
                    .overflow_y_scroll()
            })
            .p(px(4.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border.alpha(0.75))
            .bg(t.popover)
            .shadow(t.shadow_md())
            .flex()
            .flex_col()
            .when(self.standard_icon_size.is_none(), |menu| menu.gap(px(1.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(items);

        if let Some(on_close) = dismiss {
            let on_out = on_close.clone();
            let trigger = self.trigger;
            panel = panel
                .on_mouse_down_out(move |ev, window, cx| {
                    if trigger.as_ref().is_some_and(|t| t.owns_press(ev)) {
                        return;
                    }
                    if !submenus.iter().any(|s|s.get().is_some_and(|b|b.contains(&ev.position))) {
                        on_out(window, cx);
                    }
                })
                .map(|panel| match scroll {
                    Some((handle, indices)) => keyboard.scrollable_panel(panel, move |w, cx| on_close(w, cx), handle, indices),
                    None => keyboard.panel(panel, move |w, cx| on_close(w, cx)),
                });
        }

        let panel = match self.position {
            Some(position) => pointer_context_menu(position, panel, window).into_any_element(),
            None => panel.into_any_element(),
        };
        deferred(panel).with_priority(Z_CONTEXT_MENU)
    }
}

