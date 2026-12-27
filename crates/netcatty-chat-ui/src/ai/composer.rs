use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiPermissionTone {
    Observer,
    Confirm,
    Auto,
}

impl AiPermissionTone {
    pub const fn icon(self) -> IconName {
        match self {
            Self::Observer => IconName::Eye,
            Self::Confirm => IconName::ShieldCheck,
            Self::Auto => IconName::Zap,
        }
    }

    pub fn color(self)->Hsla {
        let rgb24 = match self { Self::Observer=>netcatty_ui::tokens::BLUE_400,Self::Confirm=>0xfacc15,Self::Auto=>netcatty_ui::tokens::GREEN_400 };
        Hsla::from(rgb(rgb24)).alpha(0.7)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Observer => "Observer",
            Self::Confirm => "Confirm",
            Self::Auto => "Auto",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Observer => "ai.chat.permObserver",
            Self::Confirm => "ai.chat.permConfirm",
            Self::Auto => "ai.chat.permAuto",
        }
    }
}

pub fn context_usage_ring_color(percent: f32, _tokens: &UiTokens) -> Hsla {
    context_ring::color(percent)
}

// Bounds and keyboard increments follow components/ai/chatInputResize.ts.
pub struct AiComposerSizing {
    pub model_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) desired: Rc<Cell<Option<f32>>>,
    pub(super) panel_height: f32,
    pub(super) shell_height: f32,
    pub(super) drag_origin: (f32, f32),
    pub(super) focus: FocusHandle,
}

impl AiComposerSizing {
    pub fn new(cx: &App) -> Self {
        Self::with_desired_height(Default::default(), cx)
    }

    pub fn with_desired_height(desired: Rc<Cell<Option<f32>>>, cx: &App) -> Self {
        Self { model_bounds: Default::default(), desired, panel_height: 0.0, shell_height: 128.0,
            drag_origin: (0.0, 128.0), focus: cx.focus_handle() }
    }

    pub(super) fn limit(&self) -> f32 {
        (self.panel_height - 112.0).clamp(112.0, 420.0)
    }

    pub(super) fn visible(&self) -> Option<f32> {
        self.desired.get().map(|height| height.min(self.limit()))
    }

    pub fn measure_panel(&mut self, height: f32, cx: &mut Context<Self>) {
        let previous = self.visible();
        if height > 0.0 {
            self.panel_height = height;
        }
        if self.visible() != previous {
            cx.notify();
        }
    }

    pub(super) fn resize(&mut self, requested: f32, cx: &mut Context<Self>) {
        self.desired.set(Some(requested.clamp(112.0, self.limit())));
        cx.notify();
    }
}

pub(super) struct ComposerResizeDrag(Entity<AiComposerSizing>);

pub(super) fn composer_resize_handle(sizing: &Entity<AiComposerSizing>, t: UiTokens, window: &Window, cx: &App) -> impl IntoElement {
    let state = sizing.read(cx);
    let focus = &state.focus;
    let keyboard_focus = focus.is_focused(window) && window.last_input_was_keyboard();
    let label = netcatty_ui::i18n::Messages::current(cx).text("ai.chat.resizeInput");
    let on_press = sizing.clone();
    let on_key = sizing.clone();
    let on_move = sizing.clone();
    div().id("ai-composer-resize").debug_selector(|| "ai-resize".into()).group("ai-resize")
        .role(Role::Splitter)
        .aria_orientation(Orientation::Horizontal)
        .aria_label(label)
        .aria_min_numeric_value(112.)
        .aria_max_numeric_value(state.limit() as f64)
        .aria_numeric_value(state.visible().unwrap_or(128.).clamp(112., state.limit()).round() as f64)
        .aria_numeric_value_step(16.)
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
        .absolute().top(px(-4.0)).left(px(8.0)).right(px(8.0)).h(px(8.0))
        // The lower half of the grip overlaps the input. Keep its press from
        // forwarding focus to the textarea underneath.
        .occlude()
        .flex().justify_center().cursor_row_resize().track_focus(focus).tab_index(0)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            on_press.update(cx, |state, cx| {
                state.focus.focus(window, cx);
                if event.click_count == 2 {
                    state.desired.set(None);
                    cx.notify();
                } else {
                    state.drag_origin = (event.position.y.as_f32(), state.shell_height);
                }
            });
        })
        .on_drag(ComposerResizeDrag(sizing.clone()), |_, _, _, cx| cx.new(|_| EmptyView))
        .on_drag_move(move |event: &DragMoveEvent<ComposerResizeDrag>, _, cx| {
            if event.drag(cx).0 == on_move {
                on_move.update(cx, |state, cx| {
                    let (start_y, height) = state.drag_origin;
                    state.resize(height + start_y - event.event.position.y.as_f32(), cx);
                });
            }
        })
        .on_key_down(move |event, window, cx| {
            let delta = match event.keystroke.key.as_str() {
                "up" => 16.0, "down" => -16.0, _ => return,
            };
            window.prevent_default();
            cx.stop_propagation();
            on_key.update(cx, |state, cx| state.resize(state.shell_height + delta, cx));
        })
        .child(div().mt(px(3.0)).w(px(40.0)).h(px(2.0)).rounded_full()
            .bg(t.border).opacity(if keyboard_focus {0.8} else {0.}).group_hover("ai-resize", |s| s.opacity(0.8)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AiComposerMenu {
    Attach,
    Model,
    Thinking,
    Permission,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiSelectedSkillChip {
    pub id: SharedString,
    pub slug: SharedString,
    pub name: SharedString,
    pub description: SharedString,
}

pub const AI_SKILL_CHIP_HEIGHT_PX: f32 = 28.0;

pub struct AiComposerShellProps {
    pub open_menu: Option<AiComposerMenu>,
    pub on_bounds:Rc<dyn Fn(Bounds<Pixels>)>,
    pub on_input_drop: Rc<dyn Fn(Vec<std::path::PathBuf>, &mut App)>,
    pub on_input_paste: Rc<dyn Fn(&mut App) -> bool>,
    pub on_input_key:Rc<dyn Fn(&str,bool,&mut Window,&mut App)->bool>,
    pub input_state: Entity<TextareaState>,
    pub placeholder: Option<SharedString>,
    pub sizing: Entity<AiComposerSizing>,
    pub model_label: SharedString,
    pub model_badge: Option<AnyElement>,
    pub has_provider_switcher: bool,
    pub model_picker_available: bool,
    pub thinking_level: Option<SharedString>,
    pub permission_tone: Option<AiPermissionTone>,
    pub context_usage: Option<(u64,u64)>,
    pub attachments: Vec<AiAttachmentChip>,
    pub selected_skills: Vec<AiSelectedSkillChip>,
    pub is_streaming: bool,
    pub can_submit: bool,
    pub can_steer: bool,
    pub disabled: bool,
    pub on_attach: Option<MenuTrigger>,
    pub on_model_click: Option<MenuTrigger>,
    pub on_thinking_click: Option<MenuTrigger>,
    pub on_permission_click: Option<MenuTrigger>,
    pub on_submit: Option<ClickHandler>,
    pub on_stop: Option<ClickHandler>,
    pub on_steer: Option<ClickHandler>,
    pub on_remove_attachment: Option<Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>>,
    pub on_remove_skill: Option<Rc<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
}

/// Official `InputGroup` + `PromptInputTextarea` + `PromptInputFooter` AI composer shell:
/// `rounded-xl (12px) border-border/65 bg-background`, true multi-line `TextareaState` (`min-h-82 max-h-208`,
/// preserving `\n` on Shift+Enter and multi-line pastes),
/// left tools (`+`, Model chip, 16×16 `ProgressCircle`, Thinking chip, Permission chip),
/// right circular `32×32` Send (`bg-foreground text-background`) / Stop (`bg-destructive/85`) / Steer button.
pub fn ai_composer_shell(
    id: impl Into<ElementId>,
    props: AiComposerShellProps,
    tokens: &UiTokens,
    window: &Window,
    cx: &App,
) -> AnyElement {
    use gpui_kit::base::A11yDisabledExt as _;
    let t = *tokens;
    let labels=netcatty_ui::i18n::Messages::current(cx);
    let base_id: ElementId = id.into();
    let sizing = props.sizing;
    let height = sizing.read(cx).visible();
    let resize_handle = composer_resize_handle(&sizing, t, window, cx);
    let measure_shell = sizing.clone();
    let focused = props.input_state.focus_handle(cx).is_focused(window);
    // The model list moves focus to its search input outside the composer.
    let trigger_focused = matches!(props.open_menu, Some(
        AiComposerMenu::Permission | AiComposerMenu::Attach | AiComposerMenu::Thinking
    ));
    // The editor adds its own text inset even with appearance(false) and p_0().
    // Keep one shared origin for the painted hint, caret and first character.
    let field_size = gpui_kit::component::Size::default();
    let inset_x = px(16.);
    let inset_y = px(if props.selected_skills.is_empty() { 12. } else { 8. });
    let input_focus = props.input_state.focus_handle(cx);
    let composition=props.input_state.clone();
    let chip_hover = t.muted.alpha(0.24);

    // Selected User Skill chips strip (`ChatInput.tsx:1217-1218,1383-1434`: 28px rounded-full)
    let on_rm_skill = props.on_remove_skill.filter(|_| !props.disabled);
    let has_selected_skills = !props.selected_skills.is_empty();
    let skill_nodes: Vec<AnyElement> = props
        .selected_skills
        .into_iter()
        .map(|skill| {
            let rm_cb = on_rm_skill.clone();
            let display_label = if !skill.name.trim().is_empty() && skill.name != skill.slug {
                skill.name.clone()
            } else {
                SharedString::from(format!("/{}", skill.slug))
            };
            let tip_text = if !skill.description.trim().is_empty() {
                skill.description.clone()
            } else if !skill.name.trim().is_empty() {
                skill.name.clone()
            } else {
                skill.slug.clone()
            };
            let slug_for_rm = skill.slug.clone();
            let slug_sel = skill.slug.clone();
            let slug_rm_sel = skill.slug.clone();
            let rm_aria = SharedString::from(format!("Remove skill {}", display_label));
            let mut rm_btn = div()
                .id((base_id.clone(), SharedString::from(format!("skill-rm-{}", skill.id))))
                .debug_selector(move || format!("ai-remove-skill-{slug_rm_sel}"))
                .role(Role::Button)
                .aria_label(rm_aria)
                .flex_shrink_0()
                .when(!props.disabled, |b| b.focusable().tab_index(0))
                .w(px(18.0))
                .h(px(18.0))
                .rounded(px(RADIUS_FULL))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(t.foreground.alpha(0.42))
                .hover(move |s| s.bg(t.primary.alpha(0.10)).text_color(t.foreground.alpha(0.72)))
                .child(Icon::new(IconName::X).size(px(9.0)));
            if let Some(cb) = rm_cb {
                rm_btn = rm_btn.on_click(move |_, window, cx| cb(slug_for_rm.clone(), window, cx));
            }
            div()
                .id((base_id.clone(), SharedString::from(format!("skill-chip-{}", skill.id))))
                .debug_selector(move || format!("ai-selected-skill-{slug_sel}"))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip_text.clone()).build(w, cx))
                .h(px(AI_SKILL_CHIP_HEIGHT_PX))
                .pl(px(10.0))
                .pr(px(6.0))
                .gap(px(6.0))
                .rounded(px(RADIUS_FULL))
                .border_1()
                .border_color(t.primary.alpha(0.18))
                .bg(t.primary.alpha(0.08))
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.foreground.alpha(0.86))
                .child(
                    Icon::new(IconName::Package)
                        .size(px(11.0))
                        .flex_shrink_0()
                        .text_color(t.primary.alpha(0.72)),
                )
                .child(div().min_w_0().truncate().max_w(px(180.0)).child(display_label))
                .child(rm_btn.a11y_disabled(props.disabled))
                .into_any_element()
        })
        .collect();

    // Attachment chips strip
    let on_rm = props.on_remove_attachment.filter(|_| !props.disabled);
    let attachment_nodes: Vec<AnyElement> = props
        .attachments
        .into_iter()
        .enumerate()
        .map(|(idx, att)| {
            let rm_cb = on_rm.clone();
            let terminal=matches!(att.icon,IconName::SquareTerminal);
            let wide=terminal || matches!(att.icon,IconName::BookOpen);
            let mut rm_btn = div()
                .id((base_id.clone(), SharedString::from(format!("att-{}",att.id))))
                .debug_selector(move || format!("ai-remove-file-{idx}")).role(Role::Button)
                .flex_shrink_0().when(!props.disabled, |b| b.focusable().tab_index(0)).w(px(14.0))
                .h(px(14.0))
                .rounded(px(3.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .opacity(0.50)
                .hover(move |s| s.opacity(1.0).bg(t.muted.alpha(0.5)))
                .child(Icon::new(IconName::X).size(px(8.0)));
            if let Some(cb) = rm_cb {
                rm_btn = rm_btn.on_click(move |_, window, cx| cb(idx, window, cx));
            }
            div().id((base_id.clone(),SharedString::from(format!("draft-file-{}",att.id)))).debug_selector(move||format!("ai-draft-file-{idx}"))
                .max_w_full().min_w_0().when(terminal,|d|d.max_w(px(260.))).h(px(24.0))
                .pl(px(6.0))
                .pr(px(4.0))
                .rounded(px(6.0))
                .bg(t.muted.alpha(0.30))
                .border_1()
                .border_color(t.border.alpha(0.30))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .text_size(px(11.0))
                .text_color(t.foreground.alpha(0.70))
                .child(if let Some(image)=att.preview.clone() {
                    div().size(px(16.)).flex_shrink_0().rounded(px(3.)).overflow_hidden().border_1().border_color(t.border.alpha(0.40))
                        .child(netcatty_ui::preview::image_preview(image).size_full().object_fit(ObjectFit::Cover)).into_any_element()
                } else {
                    Icon::new(att.icon).size(px(if terminal{12.}else{11.})).flex_shrink_0().text_color(t.muted_foreground.alpha(if terminal{0.70}else{0.60})).into_any_element()
                })
                .child(div().id((base_id.clone(),SharedString::from(format!("file-label-{idx}"))))
                    .debug_selector(move||format!("ai-draft-file-label-{idx}")).role(Role::Label).aria_value(att.label.clone()).min_w_0().truncate().max_w(px(if wide{210.}else{80.}))
                    .when(wide,|d|d.text_color(t.foreground.alpha(0.82))).child(att.label))
                .child(rm_btn.a11y_disabled(props.disabled))
                .into_any_element()
        })
        .collect();

    // The model name yields to the mode buttons. At very narrow widths Send/Stop paints on top.
    let mut attach_btn = div()
        .id((base_id.clone(), "attach"))
        .debug_selector(|| "ai-attach".into())
        .aria_expanded(props.open_menu == Some(AiComposerMenu::Attach))
        .aria_label(labels.text("ai.chat.attach")).role(Role::Button)
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(labels.text("ai.chat.attach")).build(w,cx))
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_FULL))
        .flex()
        .items_center()
        .justify_start()
        .cursor_pointer()
        .text_color(t.foreground.alpha(0.62))
        .hover(move |s| s.bg(chip_hover).text_color(t.foreground))
        .child(Icon::new(IconName::Plus).size(px(13.0)));
    if let Some(cb) = props.on_attach.filter(|_| !props.disabled) {
        attach_btn = bind_menu_trigger(attach_btn, cb);
    }

    let model_display = if props.model_label.trim().is_empty() {
        SharedString::from(labels.text("ai.chat.noModel"))
    } else {
        props.model_label
    };
    let model_hint = model_display.clone();
    let mut model_chip = div()
        .id((base_id.clone(), "model"))
        .debug_selector(|| "ai-model".into())
        .aria_expanded(props.open_menu == Some(AiComposerMenu::Model))
        .aria_label(labels.text(if props.has_provider_switcher {"ai.chat.selectProviderAndModel"} else {"ai.chat.selectModel"}))
        .tooltip(move |w,cx| gpui_kit::component::tooltip::Tooltip::new(model_hint.clone()).build(w,cx))
        .h(px(24.0))
        // The browser preserves both 6 px paddings even with an empty content box.
        .min_w(px(12.))
        .flex_shrink(1.0)
        .px(px(6.0))
        .rounded(px(RADIUS_FULL))
        .when(props.model_picker_available, |this| {
            this.cursor_pointer().hover(move |s| s.bg(chip_hover))
        })
        .when(!props.model_picker_available, |this| {
            this.opacity(0.60)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .text_size(px(10.5))
        .text_color(t.foreground.alpha(0.72))
        .child(props.model_badge.unwrap_or_else(||Icon::new(IconName::Cpu).size(px(11.)).text_color(t.muted_foreground.alpha(0.64)).into_any_element()))
        .child(
            div()
                .flex_shrink(1.0)
                .min_w_0()
                .max_w(px(if props.has_provider_switcher{168.}else{96.}))
                .truncate()
                .child(model_display),
        )
        .when(props.model_picker_available, |this| {
            this.child(
                Icon::new(IconName::ChevronDown)
                    .size(px(9.0))
                    .text_color(t.muted_foreground.alpha(0.50)),
            )
        });
    if props.model_picker_available {
        if let Some(cb) = props.on_model_click {
            model_chip = bind_measured_menu_trigger(model_chip, cb, sizing.read(cx).model_bounds.clone());
        }
    }

    let thinking_chip = props.thinking_level.map(|lvl| {
        let display=match lvl.as_ref(){
            ""=>labels.text("ai.chat.thinkingLevel").to_owned(),
            "off"=>labels.text("ai.chat.thinkingOff").to_owned(),
            level=>format_composer_thinking_label(level),
        };
        let mut chip = div()
            .id((base_id.clone(), "thinking"))
        .debug_selector(|| "ai-thinking".into()).aria_expanded(props.open_menu == Some(AiComposerMenu::Thinking)).aria_label(labels.text("ai.chat.thinkingLevel")).tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(labels.text("ai.chat.thinkingLevel")).build(w,cx))
            .h(px(24.0))
            .flex_shrink_0()
            .overflow_hidden()
            .px(px(6.0))
            .rounded(px(RADIUS_FULL))
            .cursor_pointer()
            .hover(move |s| s.bg(chip_hover))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .text_size(px(10.5))
            .text_color(t.foreground.alpha(0.72))
            .child(
                Icon::new(IconName::Brain)
                    .size(px(11.0)).flex_shrink_0()
                    .text_color(t.violet().alpha(0.75)),
            )
            .child(div().min_w_0().truncate().max_w(px(56.0)).child(display))
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(9.0)).flex_shrink_0()
                    .text_color(t.muted_foreground.alpha(0.50)),
            );
        if let Some(cb) = props.on_thinking_click {
            chip = bind_menu_trigger(chip, cb);
        }
        chip
    });

    let perm_chip = props.permission_tone.map(|tone| {
        let mut chip = div()
            .id((base_id.clone(), "perm"))
        .debug_selector(|| "ai-perm".into()).aria_expanded(props.open_menu == Some(AiComposerMenu::Permission))
            .aria_label(labels.text("ai.safety.permissionMode"))
            .tooltip(move|w,cx|gpui_kit::component::tooltip::Tooltip::new(labels.text("ai.safety.permissionMode")).build(w,cx))
            .h(px(24.0))
            .flex_shrink_0()
            .overflow_hidden()
            .px(px(6.0))
            .rounded(px(RADIUS_FULL))
            .cursor_pointer()
            .hover(move |s| s.bg(chip_hover))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .text_size(px(10.5))
            .text_color(t.foreground.alpha(0.72))
            .child(
                Icon::new(tone.icon())
                    .size(px(11.0)).flex_shrink_0()
                    .text_color(tone.color()),
            )
            .child(div().truncate().max_w(px(72.0)).child(labels.text(tone.label_key())))
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(9.0)).flex_shrink_0()
                    .text_color(t.muted_foreground.alpha(0.50)),
            );
        if let Some(cb) = props.on_permission_click {
            chip = bind_menu_trigger(chip, cb);
        }
        chip
    });

    // The 32 px Send/Stop button owns clicks where it overlaps the tools on a narrow split.
    let primary_action_btn = if props.is_streaming {
        let mut stop = div()
            .id((base_id.clone(), "stop")).debug_selector(||"ai-stop".into()).occlude()
            .role(Role::Button).aria_label("Stop").focusable().tab_index(0)
            .tooltip(|w,cx| gpui_kit::component::tooltip::Tooltip::new("Stop").build(w,cx))
            .border_1().border_color(t.destructive.alpha(0.60)).shadow_sm()
            .w(px(32.0))
            .h(px(32.0))
            .rounded(px(RADIUS_FULL))
            .bg(t.destructive.alpha(0.85))
            .text_color(t.destructive_foreground)
            .cursor_pointer()
            .hover(move |s| s.bg(t.destructive))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(Icon::new(IconName::Square).size(px(14.0)));
        if let Some(cb) = props.on_stop {
            stop = stop.on_click(move |ev, window, cx| cb(ev, window, cx));
        }
        stop
    } else {
        let enabled = props.can_submit && !props.disabled;
        let mut send = div()
            .id((base_id.clone(), "send"))
        .debug_selector(|| "ai-send".into()).occlude().role(Role::Button).aria_label("Send")
            .tooltip(|w,cx| gpui_kit::component::tooltip::Tooltip::new("Send").build(w,cx))
            .border_1()
            .when(enabled, |el| el.shadow_sm())
            .w(px(32.0))
            .h(px(32.0))
            .rounded(px(RADIUS_FULL))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .when(enabled, |this| {
                this.focusable().tab_index(0).border_color(t.foreground.alpha(0.20)).bg(t.foreground)
                    .text_color(t.background)
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.foreground.alpha(0.90)))
            })
            .when(!enabled, |this| {
                this.border_color(t.border.alpha(0.80))
                    .bg(t.muted.alpha(0.52))
                    .text_color(t.foreground.alpha(0.72))
                    .cursor_default()
            })
            .child(Icon::new(IconName::ArrowUp).size(px(14.0)));
        if enabled {
            if let Some(cb) = props.on_submit {
                send = send.on_click(move |ev, window, cx| cb(ev, window, cx));
            }
        }
        send
    };

    let steer_btn = (props.is_streaming && props.can_steer).then(|| {
        let mut btn = div()
            .id((base_id.clone(), "steer"))
            .w(px(32.0))
            .h(px(32.0))
            .rounded(px(RADIUS_FULL))
            .bg(t.foreground)
            .text_color(t.background)
            .cursor_pointer()
            .hover(move |s| s.bg(t.foreground.alpha(0.88)))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(Icon::new(IconName::ArrowUp).size(px(14.0)));
        if let Some(cb) = props.on_steer {
            btn = btn.on_click(move |ev, window, cx| cb(ev, window, cx));
        }
        btn
    });

    let measure=props.on_bounds;
    let keydown=props.on_input_key;
    let enabled = !props.disabled;
    let drop_files = props.on_input_drop;
    let paste = props.on_input_paste;
    let paste_key = paste.clone();
    let key_up=keydown.clone();let key_down=keydown.clone();let key_escape=keydown.clone();
    let composition_action=composition.clone();
    div()
        .id(base_id.clone()).debug_selector(||"ai-composer-shell".into())
        .w_full()
        .px(px(16.0))
        .pb(px(16.0))
        .flex_shrink_0()
        .child(
            div()
                .debug_selector(|| "ai-input-shell-bounds".into())
                .relative()
                .child(canvas(move|bounds,_,_|measure(bounds),|_,_,_,_|{}).absolute().inset_0())
                .w_full()
                .rounded(px(RADIUS_XL))
                .border_1()
                .border_color(t.border.alpha(0.65))
                .bg(t.background)
                .flex()
                .flex_col()
                .when_some(height, |el, h| el.h(px(h)))
                .when(focused || trigger_focused, |el| {
                    el.border_color(t.primary.alpha(0.45)).shadow(vec![gpui_kit::BoxShadow {
                        color: t.primary.alpha(0.20),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(1.),
                        inset: false,
                    }])
                })
                // Include the one-pixel border on both edges, matching getBoundingClientRect().
                .child(canvas(move |bounds, _, cx| {
                    measure_shell.update(cx, |state, _| state.shell_height = bounds.size.height.as_f32());
                }, |_, _, _, _| {}).absolute().inset(px(-1.0)))
                // Selected User Skill chips strip (`ChatInput.tsx:1383-1385`: px-3 pt-3 pb-1.5 gap-2)
                .when(has_selected_skills, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "ai-selected-skills".into())
                            .w_full()
                            .px(px(12.0))
                            .pt(px(12.0))
                            .pb(px(6.0))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(8.0))
                            .children(skill_nodes),
                    )
                })
                // Optional attachments strip
                .when(!attachment_nodes.is_empty(), |this| {
                    this.child(
                        div().debug_selector(||"ai-draft-attachments".into())
                            .w_full()
                            .px(px(12.0))
                            .pt(px(8.0))
                            .pb(px(2.0))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(attachment_nodes),
                    )
                })
                // Real editable multi-line Textarea (`min-h-[82px] max-h-[208px] px-4 pt-2 pb-2`)
                .child(
                    div().debug_selector(||"ai-input-body".into())
                        .on_drop(move |paths: &ExternalPaths, _, cx| {
                            if enabled { drop_files(paths.0.to_vec(), cx); }
                        })
                        .capture_action(move |_: &gpui_kit::component::input::Paste, w, cx| {
                            if enabled && paste(cx) { w.prevent_default(); cx.stop_propagation(); }
                            else { cx.propagate(); }
                        })
                        .capture_key_down(move |ev,w,cx| {
                            let mods = ev.keystroke.modifiers;
                            if enabled && ev.keystroke.key.eq_ignore_ascii_case("v") && (mods.platform || mods.control) && !mods.alt && paste_key(cx) {
                                w.prevent_default();
                                cx.stop_propagation();
                            }
                        })
                        .capture_key_down(move |event, window, cx| {
                            if event.keystroke.key != "enter" { return; }
                            let mods = event.keystroke.modifiers;
                            if composition.read(cx).is_composing() {
                                window.prevent_default();
                                cx.stop_propagation();
                            } else if !mods.shift && mods.number_of_modifiers() > 0 {
                                // The browser form accepts every Enter without Shift, including
                                // modifier combinations that have no native editor binding.
                                window.prevent_default();
                                cx.stop_propagation();
                                window.dispatch_action(Box::new(gpui_kit::component::input::Enter {
                                    shift: false, secondary: false,
                                }), cx);
                            }
                        })
                        .capture_action(move|e:&gpui_kit::component::input::Enter,w,cx|{
                            if composition_action.read(cx).is_composing(){w.prevent_default();cx.stop_propagation();}
                            else if !keydown("enter",e.shift,w,cx){cx.propagate();}
                        })
                        .capture_action(move|_:&gpui_kit::component::input::MoveUp,w,cx|{if !key_up("up",false,w,cx){cx.propagate();}})
                        .capture_action(move|_:&gpui_kit::component::input::MoveDown,w,cx|{if !key_down("down",false,w,cx){cx.propagate();}})
                        .capture_action(move|_:&gpui_kit::component::input::Escape,w,cx|{if !key_escape("escape",false,w,cx){cx.propagate();}})
                        .w_full()
                        .min_h(px(88.0))
                        .max_h(px(214.0))
                        .when(height.is_some(), |el| el.flex_1().min_h_0().max_h_full().overflow_hidden())
                        // The textarea owns its padding. In a manually compressed
                        // shell, its flex parent may be shorter than that padding.
                        .child(
                            div()
                                .w_full()
                                .when(height.is_some(), |field| field.h_full())
                                .relative()
                                .px(inset_x - field_size.input_px())
                                .pt(inset_y - field_size.input_py())
                                .when(enabled, |field| field.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    if !input_focus.is_focused(w) {
                                        input_focus.focus(w, cx);
                                    }
                                }))
                                .when_some(props.placeholder.filter(|_| !focused), |field, placeholder| {
                                    field.child(
                                        div()
                                            .debug_selector(|| "ai-composer-placeholder".into())
                                            .absolute()
                                            .top(inset_y)
                                            .left(inset_x)
                                            .right(inset_x)
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(px(20.0))
                                            .text_color(t.muted_foreground.alpha(0.62))
                                            .child(placeholder),
                                    )
                                })
                                .child(
                                    Textarea::new(&props.input_state)
                                        .appearance(false)
                                        .bordered(false)
                                        .disabled(props.disabled)
                                        .h(px(80.0))
                                        .when(height.is_some(), |field| field.h_full())
                                        .text_color(t.foreground.alpha(0.92))
                                        .p_0()
                                        .text_size(px(13.0))
                                        .line_height(px(20.0)),
                                ),
                        ),
                )
                // ChatInput footer: shrink-0 px-3 pb-2 pt-0 gap-1.5.
                .child(
                    div().debug_selector(||"ai-input-footer".into())
                        .w_full()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pb(px(8.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(attach_btn.a11y_disabled(props.disabled))
                                .child(model_chip)
                                .when_some(props.context_usage, |this, (used,capacity)| {
                                    this.child(context_ring::ContextRing {
                                        id:(base_id.clone(),"ctx-ring").into(), used, capacity, track:t.muted.alpha(0.4),
                                    })
                                })
                                .when_some(thinking_chip, |this, chip| this.child(chip))
                                .when_some(perm_chip, |this, chip| this.child(chip)),
                        )
                        .child(div().flex_1().min_w_0())
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .flex_shrink_0()
                                .when_some(steer_btn, |this, b| this.child(b))
                                .child(primary_action_btn.a11y_disabled(!props.is_streaming && (!props.can_submit || props.disabled))),
                        ),
                )
                .child(resize_handle),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 10. Zed-Style Empty State & Full Session History Drawer
// ---------------------------------------------------------------------------

