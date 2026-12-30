use super::*;

#[derive(IntoElement)]
pub struct NcComboboxTrigger {
    pub(super) id: ElementId,
    pub(super) tokens: UiTokens,
    pub(super) label: SharedString,
    pub(super) placeholder: bool,
    pub(super) clearable: bool,
    pub(super) disabled: bool,
    pub(super) on_click: Option<ClickHandler>,
    pub(super) on_clear: Option<ClickHandler>,
}

impl NcComboboxTrigger {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            label: label.into(),
            placeholder: false,
            clearable: false,
            disabled: false,
            on_click: None,
            on_clear: None,
        }
    }

    pub fn placeholder(mut self, placeholder: bool) -> Self {
        self.placeholder = placeholder;
        self
    }

    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NcComboboxTrigger {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let mut el = div()
            .debug_selector(|| self.id.to_string()).id(self.id.clone())
            .w_full()
            .h(px(40.0))
            .px(px(12.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.input)
            .bg(t.background)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(0.0))
            .text_size(px(14.0))
            .text_color(if self.placeholder {
                t.muted_foreground
            } else {
                t.foreground
            })
            .when(self.disabled, |this| this.opacity(0.5).cursor_default())
            .when(!self.disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(t.secondary.alpha(0.5)))
            })
            .child(div().flex_1().min_w_0().pr(px(12.0)).truncate().child(self.label))
            .when(self.clearable && !self.placeholder && !self.disabled, |this| {
                let mut clear_btn = div()
                    .id((self.id.clone(), "clear"))
                    .pr(px(4.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(t.muted_foreground)
                    .hover(move |s| s.text_color(t.foreground))
                    .child(Icon::new(IconName::X).size(px(14.0)));
                if let Some(on_clear) = self.on_clear {
                    clear_btn = clear_btn.on_click(move |ev, window, cx| {
                        cx.stop_propagation();
                        on_clear(ev, window, cx);
                    });
                }
                this.child(clear_btn)
            })
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(16.0))
                    .text_color(t.foreground.alpha(0.5)),
            );

        if !self.disabled {
            if let Some(handler) = self.on_click {
                el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
            }
        }
        el
    }
}

/// Multi-select tag combobox with `bg-primary/10 text-primary rounded-md` pills, optional inline
/// editable input, checkbox-square option popover, and `+ Create` row (`components/ui/combobox.tsx:651-833`).
#[derive(IntoElement)]
pub struct NcMultiCombobox {
    id: ElementId,
    tokens: UiTokens,
    selected_tags: Vec<SharedString>,
    options: Vec<NcComboboxOption>,
    open: bool,
    disabled: bool,
    leading_icon: Option<IconName>,
    input_state: Option<Entity<InputState>>,
    placeholder: SharedString,
    empty_text: SharedString,
    create_candidate: Option<SharedString>,
    create_text: SharedString,
    portal_layer: NcPortalLayer,
    on_click_trigger: Option<ClickHandler>,
    on_remove_tag: Option<ValueHandler<SharedString>>,
    on_toggle_option: Option<ValueHandler<SharedString>>,
    on_create_tag: Option<ValueHandler<SharedString>>,
    on_close: Option<SharedDismissHandler>,
}

impl NcMultiCombobox {
    pub fn new(
        id: impl Into<ElementId>,
        selected_tags: Vec<SharedString>,
        tokens: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            tokens: *tokens,
            selected_tags,
            options: Vec::new(),
            open: false,
            disabled: false,
            leading_icon: None,
            input_state: None,
            placeholder: "Select tags...".into(),
            empty_text: "No results found".into(),
            create_candidate: None,
            create_text: "Create Tag".into(),
            portal_layer: NcPortalLayer::Default,
            on_click_trigger: None,
            on_remove_tag: None,
            on_toggle_option: None,
            on_create_tag: None,
            on_close: None,
        }
    }

    pub fn options(mut self, options: Vec<NcComboboxOption>) -> Self {
        self.options = options;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn input_state(mut self, state: &Entity<InputState>) -> Self {
        self.input_state = Some(state.clone());
        self
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = text.into();
        self
    }

    pub fn create_text(mut self, text: impl Into<SharedString>) -> Self {
        self.create_text = text.into();
        self
    }

    pub fn create_candidate(mut self, candidate: Option<SharedString>) -> Self {
        self.create_candidate = candidate;
        self
    }

    pub fn in_dialog(mut self) -> Self {
        self.portal_layer = NcPortalLayer::Dialog;
        self
    }

    pub fn on_click_trigger(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click_trigger = Some(Box::new(handler));
        self
    }

    pub fn on_remove_tag(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_remove_tag = Some(Rc::new(handler));
        self
    }

    pub fn on_toggle_option(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle_option = Some(Rc::new(handler));
        self
    }

    pub fn on_create_tag(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_create_tag = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NcMultiCombobox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let on_remove = self.on_remove_tag.clone();
        let picker_anchor = PickerAnchor::new(&self.id, window, cx);
        let disabled = self.disabled;
        let selected_set: Vec<SharedString> = self.selected_tags.clone();

        let tag_pills: Vec<AnyElement> = self
            .selected_tags
            .into_iter()
            .enumerate()
            .map(|(idx, tag)| {
                let tag_clone = tag.clone();
                let cb = on_remove.clone();
                let mut remove_btn = div()
                    .id((self.id.clone(), SharedString::from(format!("tag-{idx}"))))
                    .debug_selector({
                        let id = self.id.clone();
                        move || format!("{id}-remove-{idx}")
                    })
                    .flex_shrink_0()
                    .w(px(16.0))
                    .h(px(16.0))
                    .rounded(px(3.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!disabled, |this| {
                        this.cursor_pointer()
                            .hover(move |s| s.bg(t.primary.alpha(0.18)).text_color(t.primary))
                    })
                    .text_color(t.primary.alpha(0.75))
                    .child(Icon::new(IconName::X).size(px(12.0)));
                if !disabled {
                    if let Some(handler) = cb {
                        remove_btn = remove_btn.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            handler(tag_clone.clone(), window, cx);
                        });
                    }
                }

                div()
                    .max_w_full()
                    .min_w_0()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.primary.alpha(0.10))
                    .text_color(t.primary)
                    .text_size(px(12.0)).line_height(px(16.0))
                    .font_weight(FontWeight::MEDIUM)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().min_w_0().child(tag))
                    .child(remove_btn)
                    .into_any_element()
            })
            .collect();

        let is_empty = tag_pills.is_empty();
        let has_inline_input = self.input_state.is_some();
        let mut trigger = div()
            .debug_selector(|| self.id.to_string()).id((self.id.clone(), "trigger"))
            .w_full()
            .min_h(px(40.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(if self.open && !disabled {
                t.ring
            } else {
                t.input
            })
            .bg(t.background)
            .when(disabled, |this| this.opacity(0.5).cursor_default())
            .when(!disabled, |this| {
                this.cursor_pointer()
                    .hover(move |s| s.bg(t.secondary.alpha(0.4)))
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(4.0))
            .when_some(self.leading_icon, |this, icon| {
                this.child(
                    Icon::new(icon)
                        .size(px(14.0))
                        .text_color(t.muted_foreground),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .when(is_empty && !has_inline_input, |this| {
                        this.child(
                            div()
                                .text_size(px(14.0))
                                .text_color(t.muted_foreground)
                                .child(self.placeholder),
                        )
                    })
                    .children(tag_pills)
                    // Keep the inline entry space when the editor lives in the popover.
                    .when(!is_empty && !has_inline_input, |row| row.child(div().flex_1().min_w(px(60.)).h(px(24.))))
                    .when_some(self.input_state.clone(), |this, state| {
                        this.child(
                            div()
                                .flex_1()
                                .min_w(px(60.0))
                                .h(px(24.0))
                                .flex()
                                .items_center()
                                .child(Input::new(&state).appearance(false).p_0().h_full().text_size(px(14.)).disabled(disabled)),
                        )
                    }),
            );

        if !disabled {
            if let Some(on_click) = self.on_click_trigger {
                trigger = trigger.on_click(move |ev, window, cx| on_click(ev, window, cx));
            }
        }

        if let Some(field) = self.input_state.as_ref().filter(|_| !disabled).cloned() {
            let create = self.on_create_tag.clone();
            let toggle = self.on_toggle_option.clone();
            let remove = self.on_remove_tag.clone();
            let close = self.on_close.clone();
            let candidate = self.create_candidate.clone();
            let sole = (self.options.len() == 1).then(|| self.options[0].value.clone())
                .filter(|v| !selected_set.contains(v));
            let last = selected_set.last().cloned();
            trigger = trigger.capture_key_down(move |ev, w, cx| {
                if field.read(cx).is_composing() { return; }
                match ev.keystroke.key.as_str() {
                    "enter" => {
                        cx.stop_propagation();
                        if let (Some(cb), Some(value)) = (&create, &candidate) { cb(value.clone(), w, cx); }
                        else if let (Some(cb), Some(value)) = (&toggle, &sole) { cb(value.clone(), w, cx); }
                    }
                    "escape" => {
                        if let Some(cb) = &close { cx.stop_propagation(); cb(w, cx); }
                    }
                    "backspace" if field.read(cx).value().is_empty() => {
                        if let (Some(cb), Some(tag)) = (&remove, &last) { cx.stop_propagation(); cb(tag.clone(), w, cx); }
                    }
                    _ => {}
                }
            });
        }

        let show_popover = self.open && !disabled;
        let popover = show_popover.then(|| {
            let on_toggle = self.on_toggle_option;
            let on_create = self.on_create_tag.clone();
            let mut rows: Vec<AnyElement> = Vec::new();
            if self.options.is_empty() && self.create_candidate.is_none() {
                rows.push(
                    div()
                        .w_full()
                        .py(px(16.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.0))
                        .text_color(t.muted_foreground)
                        .child(self.empty_text)
                        .into_any_element(),
                );
            } else {
                for (idx, opt) in self.options.into_iter().enumerate() {
                    let checked = selected_set.iter().any(|s| s == &opt.value);
                    let val = opt.value.clone();
                    let cb = on_toggle.clone();
                    let mut row = div()
                        .id((self.id.clone(), SharedString::from(format!("mopt-{idx}"))))
                        .debug_selector({let id=self.id.clone();move||format!("{id}-opt-{idx}")})
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_MD))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.secondary.alpha(0.80)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if checked {
                                    t.primary
                                } else {
                                    t.muted_foreground.alpha(0.55)
                                })
                                .bg(if checked {
                                    t.primary
                                } else {
                                    Hsla::transparent_black()
                                })
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(checked, |this| {
                                    this.child(
                                        Icon::new(IconName::Check)
                                            .size(px(12.0))
                                            .text_color(t.primary_foreground),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.0))
                                .text_color(t.popover_foreground)
                                .truncate()
                                .child(opt.label),
                        );
                    if let Some(handler) = cb {
                        row = row.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            handler(val.clone(), window, cx);
                        });
                    }
                    rows.push(row.into_any_element());
                }

                if let Some(candidate) = self.create_candidate.clone() {
                    if !rows.is_empty() {
                        rows.insert(0,
                            div()
                                .w_full()
                                .h(px(1.0))
                                .my(px(4.0))
                                .bg(t.border.alpha(0.60))
                                .into_any_element(),
                        );
                    }
                    let mut create_row = div()
                        .id((self.id.clone(), "pop-create"))
                        .debug_selector({let id=self.id.clone();move||format!("{id}-create")})
                        .w_full()
                        .flex_shrink_0()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_MD))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.secondary.alpha(0.80)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.primary)
                        .child(Icon::new(IconName::Plus).size(px(13.0)))
                        .child(create_option_text(&self.create_text, &candidate, &t));
                    if let Some(cb) = on_create {
                        create_row = create_row.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            cb(candidate.clone(), window, cx);
                        });
                    }
                    rows.insert(0, create_row.into_any_element());
                }
            }

            let mut panel = div()
                .id((self.id.clone(), "mpop"))
                .debug_selector({let id=self.id.clone();move||format!("{id}-list")})
                .w_full()
                .max_h(px(280.0))
                .overflow_y_scroll()
                .p(px(4.0))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(t.border.alpha(0.60))
                .bg(t.popover)
                .text_color(t.popover_foreground)
                .shadow(t.shadow_md())
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows);
            if let Some(close_cb) = self.on_close {
                let close_esc = close_cb.clone();
                let bounds = picker_anchor.0.clone();
                panel = panel
                    .on_mouse_down_out(move |ev, window, cx| { if !bounds.read(cx).contains(&ev.position) { close_cb(window, cx); } })
                    .on_key_down(move |ev, window, cx| {
                        if ev.keystroke.key == "escape" {
                            cx.stop_propagation();
                            close_esc(window, cx);
                        }
                    });
            }
            picker_anchor.list(panel, self.portal_layer, cx)
        });

        div().relative().w_full().child(picker_anchor.measure(show_popover)).child(trigger)
            .when_some(popover, |el, pop| el.child(pop))
    }
}

// ---------------------------------------------------------------------------
// Switch (components/ui/switch.tsx & settings-ui.tsx Toggle)
// ---------------------------------------------------------------------------
