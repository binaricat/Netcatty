use super::*;

pub(super) type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub(super) type ValueHandler<T> = Rc<dyn Fn(T, &mut Window, &mut App) + 'static>;
pub(super) type SharedDismissHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

// ---------------------------------------------------------------------------
// Select Trigger & Popover
// ---------------------------------------------------------------------------

#[derive(IntoElement)]
pub struct NcSelectTrigger {
    pub(super) settings_style: bool,
    pub(super) fit_content: bool,
    pub(super) focus: Option<FocusHandle>,
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) value_label: SharedString,
    pub(super) image:Option<&'static str>,
    pub(super) placeholder: bool,
    pub(super) height_px: f32,
    pub(super) disabled: bool,
    pub(super) open: bool,
    pub(super) on_click: Option<ClickHandler>,
}

impl NcSelectTrigger {
    pub fn new(
        id: impl Into<ElementId>,
        value_label: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            settings_style: false,
            fit_content: false,
            id: id.into(),
            tokens: *tokens,
            value_label: value_label.into(),
            focus: None,
            image:None,
            placeholder: false,
            height_px: 40.0,
            disabled: false,
            open: false,
            on_click: None,
        }
    }

    /// Grow with the selected label instead of truncating it, as Electron's `min-w-max` select
    /// trigger does. The wrapper keeps its minimum width.
    pub fn fit_content(mut self) -> Self {
        self.fit_content = true;
        self
    }

    /// Use the typography and spacing of the Settings page select.
    pub fn settings_style(mut self) -> Self {
        self.settings_style = true;
        self
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub fn image(mut self,path:Option<&'static str>)->Self{self.image=path;self}

    pub fn placeholder(mut self, is_placeholder: bool) -> Self {
        self.placeholder = is_placeholder;
        self
    }

    pub fn h(mut self, height_px: f32) -> Self {
        self.height_px = height_px;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn with_popover(self, popover: Option<NcSelectPopover>) -> impl IntoElement {
        AnchoredSelect { trigger: self, popover }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NcSelectTrigger {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let border_col = if self.open && (!self.settings_style || _window.last_input_was_keyboard()) { t.ring } else { t.input };
        let text_col = if self.placeholder {
            t.muted_foreground
        } else {
            t.foreground
        };

        let mut el = div()
            .debug_selector(|| self.id.to_string())
            .id(self.id)
            .when_some(self.focus.as_ref(),|trigger,focus| trigger.track_focus(focus).tab_index(0).aria_expanded(self.open))
            .when(self.settings_style && !self.disabled, |el| {
                el.focus_visible(move |style| style.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), t.ring).spread_radius(px(1.)),
                ]))
            })
            .role(gpui_kit::Role::ComboBox)
            .aria_label(self.value_label.clone())
            .when(!self.fit_content, |this| this.w_full())
            .h(px(self.height_px))
            .px(px(12.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border_col)
            .bg(t.background)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .text_size(px(14.0))
            .text_color(text_col)
            .when(self.disabled, |this| this.opacity(0.5).cursor_default())
            .when(!self.disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(t.secondary.alpha(0.35)))
            })
            .child({
                let mut value = div().flex().flex_row().items_center().gap(px(8.0)).min_w_0();
                if let Some(path) = self.image {
                    value = value.child(select_image(path));
                }
                value.child(if self.fit_content {
                    div().flex_none().whitespace_nowrap().child(self.value_label)
                } else {
                    div().flex_1().min_w_0().truncate().child(self.value_label)
                })
            })
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(16.0))
                    .text_color(t.muted_foreground.alpha(0.50)),
            );

        if !self.disabled {
            if let Some(handler) = self.on_click {
                el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
            }
        }
        el
    }
}

pub(super) fn select_image(path:&'static str)->impl IntoElement{
    div().size(px(16.)).flex_shrink_0().debug_selector(move||format!("select-art-{path}"))
        .child(img(path).size_full().object_fit(ObjectFit::Contain))
}

#[derive(Debug, Clone)]
pub struct NcSelectOption {
    pub value: SharedString,
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub disabled: bool,
    pub image: Option<&'static str>,
}

impl NcSelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            disabled: false,
            image:None,
        }
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(IntoElement)]
pub struct NcSelectPopover {
    pub(super) settings_style: bool,
    pub(super) trigger_bounds: Option<Rc<Cell<Bounds<Pixels>>>>,
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) options: Vec<NcSelectOption>,
    group_headers: Vec<(usize, SharedString)>,
    wrap_options: bool,
    pub(super) selected_value: Option<SharedString>,
    pub(super) option_focus: Option<(Vec<FocusHandle>, ScrollHandle)>,
    pub(super) active_index: Option<usize>,
    pub(super) empty_text: Option<SharedString>,
    pub(super) min_width_px: f32,
    pub(super) max_height_px: f32,
    pub(super) portal_layer: NcPortalLayer,
    pub(super) anchor: Option<PickerAnchor>,
    pub(super) popover_focus: Option<FocusHandle>,
    pub(super) on_select: Option<ValueHandler<SharedString>>,
    pub(super) on_active_change: Option<ValueHandler<usize>>,
    pub(super) on_close: Option<SharedDismissHandler>,
}

impl NcSelectPopover {
    pub fn new(
        id: impl Into<ElementId>,
        options: Vec<NcSelectOption>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            settings_style: false,
            id: id.into(),
            trigger_bounds: None,
            tokens: *tokens,
            options,
            group_headers: Vec::new(),
            wrap_options: false,
            selected_value: None,
            option_focus: None,
            active_index: None,
            empty_text: None,
            min_width_px: 128.0,
            max_height_px: 384.0,
            popover_focus: None,
            portal_layer: NcPortalLayer::Default,
            anchor: None,
            on_select: None,
            on_active_change: None,
            on_close: None,
        }
    }

    /// Use the typography and spacing of the Settings page select.
    pub fn settings_style(mut self) -> Self {
        self.settings_style = true;
        self
    }

    pub fn trigger_bounds(mut self, bounds: Rc<Cell<Bounds<Pixels>>>) -> Self {
        self.trigger_bounds = Some(bounds);
        self
    }

    /// Show complete labels and descriptions in variable-height rows.
    pub fn wrap_options(mut self) -> Self {
        self.wrap_options = true;
        self
    }

    /// Use the containing popover's positioning and dismissal when it owns the popup.
    pub fn inside_popover(mut self, focus: FocusHandle) -> Self {
        self.popover_focus = Some(focus);
        self
    }

    /// Use native item focus with bounded navigation for a single-select list.
    pub fn option_focus(mut self, focus: Vec<FocusHandle>, scroll: ScrollHandle) -> Self {
        self.option_focus = Some((focus, scroll));
        self
    }

    /// Labels precede their first row without adding focus stops or scroll indices.
    pub fn group_headers(mut self, headers: Vec<(usize, SharedString)>) -> Self {
        self.group_headers = headers;
        self
    }

    pub fn selected(mut self, value: impl Into<SharedString>) -> Self {
        self.selected_value = Some(value.into());
        self
    }

    pub fn active_index(mut self, index: Option<usize>) -> Self {
        self.active_index = index;
        self
    }

    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = Some(text.into());
        self
    }

    pub fn min_w(mut self, width_px: f32) -> Self {
        self.min_width_px = width_px;
        self
    }

    pub fn max_h(mut self, height_px: f32) -> Self {
        self.max_height_px = height_px;
        self
    }

    /// Scope this select popover above modal dialogs (`components/ui/portal-container.tsx`).
    pub fn in_dialog(mut self) -> Self {
        self.portal_layer = NcPortalLayer::Dialog;
        self
    }

    pub fn portal_layer(mut self, layer: NcPortalLayer) -> Self {
        self.portal_layer = layer;
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    pub fn on_active_change(
        mut self,
        handler: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_active_change = Some(Rc::new(handler));
        self
    }

    /// Dismiss callback triggered on outside click (`on_mouse_down_out`) and `Escape` keydown.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

pub(super) struct SelectOptionKeyBindings;
impl Global for SelectOptionKeyBindings {}

impl RenderOnce for NcSelectPopover {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let settings_style = self.settings_style;
        let on_select = self.on_select;
        let on_active_change = self.on_active_change;
        let on_close = self.on_close;
        let selected = self.selected_value;
        let active_idx = self.active_index;
        let grouped = settings_style && !self.group_headers.is_empty();
        let wrap = self.wrap_options && !grouped;
        let show_active = !settings_style || _window.last_input_was_keyboard();
        const OPTION_KEYS: &str = "NetcattySelectOptions";
        let focus_items = self.option_focus.is_some();
        if focus_items && !cx.has_global::<SelectOptionKeyBindings>() {
            cx.bind_keys(["tab", "shift-tab"]
                .map(|key| KeyBinding::new(key, NoAction, Some(OPTION_KEYS))));
            cx.set_global(SelectOptionKeyBindings);
        }
        let option_meta: Vec<(SharedString, bool)> = self
            .options
            .iter()
            .map(|o| (o.value.clone(), o.disabled))
            .collect();

        let rows: Vec<AnyElement> = if self.options.is_empty() {
            if let Some(empty) = self.empty_text {
                vec![
                    div()
                        .w_full()
                        .py(px(16.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(t.muted_foreground)
                        .child(empty)
                        .into_any_element(),
                ]
            } else {
                Vec::new()
            }
        } else {
            self.options
                .into_iter()
                .enumerate()
                .map(|(idx, opt)| {
                    let is_selected = selected.as_ref() == Some(&opt.value);
                    let is_active = show_active && active_idx == Some(idx);
                    let is_disabled = opt.disabled;
                    let val = opt.value.clone();
                    let handler = on_select.clone();
                    let mut row = div()
                        .debug_selector(|| format!("{}-option-{idx}", self.id))
                        .id((self.id.clone(), SharedString::from(format!("opt-{idx}"))))
                        .when_some(self.option_focus.as_ref().and_then(|(items,_)| items.get(idx)), |row, focus| row.track_focus(focus))
                        .role(gpui_kit::Role::ListBoxOption)
                        .aria_label(opt.label.clone())
                        .aria_selected(is_selected)
                        .w_full()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .when(grouped, |row| row.h(px(32.)))
                        .when(wrap, |row| row.flex_shrink_0())
                        .when(is_selected && !settings_style, |this| this.bg(t.list_item_active_bg()))
                        .when(is_active && (!is_selected || settings_style), |this| this.bg(t.list_item_active_bg()))
                        .when(is_disabled, |this| this.opacity(0.5).cursor_default())
                        .when(!is_disabled, |this| {
                            this.cursor_pointer().hover(move |s| s.bg(t.list_item_hover_bg()))
                        })
                        .child(
                            div()
                                .w(px(if settings_style { 16.0 } else { 14.0 }))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(is_selected, |this| {
                                    this.child(
                                        Icon::new(IconName::Check)
                                            .size(px(if settings_style { 16.0 } else { 13.0 }))
                                            .text_color(match (settings_style, is_active) { (true, true) => t.accent_foreground, (true, false) => t.popover_foreground, _ => t.primary }),
                                    )
                                }),
                        )
                        .when_some(opt.image,|el,path|el.child(select_image(path)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_color(if settings_style && is_active { t.accent_foreground } else { t.popover_foreground })
                                        .when(settings_style, |label| {
                                            label.text_size(px(14.0)).line_height(px(19.25)).whitespace_normal()
                                        })
                                        .when(!settings_style, |label| label.text_size(px(13.0)))
                                        .when(!settings_style && !wrap, |label| label.truncate())
                                        .when(wrap, |label| label.whitespace_normal())
                                        .child(opt.label),
                                )
                                .when_some(opt.description, |this, desc| {
                                    this.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(t.muted_foreground)
                                            .when(!wrap, |desc| desc.truncate())
                                            .when(wrap, |desc| desc.whitespace_normal())
                                            .child(desc),
                                    )
                                }),
                        );
                    if !is_disabled {
                        if let Some(cb) = handler {
                            row = row.on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                cb(val.clone(), window, cx);
                            });
                        }
                    }
                    if let Some((_, label)) = self.group_headers.iter().find(|(i, _)| *i == idx) {
                        return div().w_full().flex().flex_col().flex_shrink_0()
                            .when(idx > 0, |g| g.border_t_1().border_color(t.border).mt(px(4.)).when(grouped, |g| g.pt(px(4.))))
                            .child(div().px(px(8.)).py(px(6.)).text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD).text_color(t.muted_foreground)
                                .when(settings_style, |header| header.pl(px(32.)).text_size(px(14.))
                                    .line_height(px(20.)).text_color(t.popover_foreground))
                                .child(label.clone()))
                            .child(row)
                            .into_any_element();
                    }
                    row.into_any_element()
                })
                .collect()
        };

        let mut panel = div()
            .id(self.id)
            .role(gpui_kit::Role::ListBox)
            .when(focus_items, |panel| panel.key_context(OPTION_KEYS))
            .when_some(self.option_focus.as_ref(), |panel,(_,scroll)| panel.track_scroll(scroll))
            .when_some(self.popover_focus.as_ref(),|panel,focus|panel.track_focus(focus))
            .min_w(px(self.min_width_px))
            .max_h(px(self.max_height_px))
            .overflow_y_scroll()
            .p(px(4.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border)
            .bg(t.popover)
            .text_color(t.popover_foreground)
            .shadow(t.shadow_md())
            .flex()
            .flex_col()
            .gap(px(if settings_style { 0.0 } else { 2.0 }))
            .when(settings_style, |panel| panel.max_w(px(384.0)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows);

        if let Some(close_out) = on_close.clone() {
            let trigger = self.trigger_bounds;
            let anchor = self.anchor.clone();
            panel = panel.on_mouse_down_out(move |ev, window, cx| {
                if !trigger.as_ref().is_some_and(|bounds| bounds.get().contains(&ev.position))
                    && !anchor.as_ref().is_some_and(|a| a.0.read(cx).contains(&ev.position))
                {
                    close_out(window, cx);
                }
            });
        }

        if on_close.is_some() || on_active_change.is_some() || on_select.is_some() {
            panel = panel.on_key_down(move |ev, window, cx| match ev.keystroke.key.as_str() {
                "tab" if focus_items => {
                    window.prevent_default();
                    cx.stop_propagation();
                }
                "escape" => {
                    if let Some(close) = &on_close {
                        cx.stop_propagation();
                        close(window, cx);
                    }
                }
                "down" | "up" => {
                    if let Some(on_active) = &on_active_change {
                        let count = option_meta.len();
                        if count > 0 {
                            cx.stop_propagation();
                            let delta = if ev.keystroke.key == "down" { 1 } else { -1 };
                            let cur = active_idx.map(|i| i as isize).unwrap_or(-1);
                            let next = if focus_items {
                                let mut next = cur + delta;
                                while (0..count as isize).contains(&next) && option_meta[next as usize].1 {
                                    next += delta;
                                }
                                if (0..count as isize).contains(&next) { next } else { cur }
                            } else {
                                get_next_combobox_active_index(cur, count, delta)
                            };
                            if next >= 0 {
                                on_active(next as usize, window, cx);
                            }
                        }
                    }
                }
                "home" => {
                    if let Some(on_active) = &on_active_change {
                        if !option_meta.is_empty() {
                            cx.stop_propagation();
                            if let Some(i) = option_meta.iter().position(|(_, disabled)| !disabled) { on_active(i, window, cx); }
                        }
                    }
                }
                "end" => {
                    if let Some(on_active) = &on_active_change {
                        if !option_meta.is_empty() {
                            cx.stop_propagation();
                            if let Some(i) = option_meta.iter().rposition(|(_, disabled)| !disabled) { on_active(i, window, cx); }
                        }
                    }
                }
                "enter" | "space" => {
                    if let (Some(idx), Some(sel)) = (active_idx, &on_select) {
                        if let Some((val, disabled)) = option_meta.get(idx) {
                            if !disabled {
                                cx.stop_propagation();
                                sel(val.clone(), window, cx);
                            }
                        }
                    }
                }
                _ => {}
            });
        }

        // The portal is outside any scroll area. Keep its rows inside the window
        // even when a trigger is near the bottom of a partially scrolled page.
        if let Some(anchor) = self.anchor {
            anchor.list(panel, self.portal_layer, cx).into_any_element()
        } else if self.popover_focus.is_none() {
            deferred(anchored().snap_to_window_with_margin(px(8.0)).child(panel))
                .with_priority(self.portal_layer.priority()).into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

#[derive(IntoElement)]
pub(super) struct AnchoredSelect {
    pub(super) trigger: NcSelectTrigger,
    pub(super) popover: Option<NcSelectPopover>,
}

impl RenderOnce for AnchoredSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = PickerAnchor::new(&self.trigger.id, window, cx);
        div()
            .relative()
            .w_full()
            .child(anchor.measure(self.popover.is_some()))
            .child(self.trigger)
            .when_some(self.popover, |field, mut popover| {
                popover.anchor = Some(anchor);
                field.child(popover)
            })
    }
}

// ---------------------------------------------------------------------------
// Combobox Helpers, Inline Editable NcCombobox & MultiCombobox (components/ui/combobox.tsx)
// ---------------------------------------------------------------------------

