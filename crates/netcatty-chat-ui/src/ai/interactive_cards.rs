use super::*;

/// Max height (`max-h-64` = `16rem` = `256px`) for the scrollable plan-review body (`ChatMessageList.tsx:987`).
pub const AI_PLAN_REVIEW_BODY_MAX_HEIGHT_PX: f32 = 256.0;

pub struct AiPlanReviewProps {
    pub id: SharedString,
    pub plan_text: SharedString,
    pub on_keep_planning: ClickHandler,
    pub on_approve: ClickHandler,
}

/// Official `ChatMessageList.tsx:980-998` Plan Review approval card (`06b-156`).
pub fn ai_plan_review_card(
    props: AiPlanReviewProps,
    labels: netcatty_ui::i18n::Messages,
    t: &UiTokens,
) -> AnyElement {
    use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};

    let t = *t;
    let sel_card = format!("ai-plan-review-{}", props.id);
    let sel_body = format!("ai-plan-review-body-{}", props.id);
    let sel_keep = format!("ai-plan-keep-{}", props.id);
    let sel_approve = format!("ai-plan-approve-{}", props.id);
    let on_keep = props.on_keep_planning;
    let on_approve = props.on_approve;

    div()
        .id(SharedString::from(sel_card.clone()))
        .debug_selector(move || sel_card.clone())
        .role(Role::Region)
        .aria_label(labels.text("ai.planReview.title"))
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(t.border)
        .bg(t.card)
        .p(px(12.0))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.foreground)
                .child(labels.text("ai.planReview.title")),
        )
        .child(
            div()
                .id(SharedString::from(sel_body.clone()))
                .debug_selector(move || sel_body.clone())
                .focusable()
                .tab_index(0)
                .max_h(px(AI_PLAN_REVIEW_BODY_MAX_HEIGHT_PX))
                .overflow_y_scroll()
                .rounded(px(6.4))
                .bg(t.muted.alpha(0.50))
                .p(px(8.0))
                .text_size(px(12.0))
                .line_height(px(19.5))
                .text_color(t.foreground)
                .child(props.plan_text),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.0))
                .child(
                    div().debug_selector({
                        let sel = sel_keep.clone();
                        move || sel.clone()
                    }).child(
                        NcButton::new(SharedString::from(sel_keep), &t)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .label(labels.text("ai.planReview.keepPlanning"))
                            .on_click(move |e, w, cx| on_keep(e, w, cx)),
                    ),
                )
                .child(
                    div().debug_selector({
                        let sel = sel_approve.clone();
                        move || sel.clone()
                    }).child(
                        NcButton::new(SharedString::from(sel_approve), &t)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Sm)
                            .label(labels.text("ai.planReview.approveAndImplement"))
                            .on_click(move |e, w, cx| on_approve(e, w, cx)),
                    ),
                ),
        )
        .into_any_element()
}

// ============================================================================
// Codex User Input Card (components/ai/CodexUserInputCard.tsx:31-109)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCodexUserInputOptionView {
    pub label: SharedString,
    pub description: Option<SharedString>,
}

pub struct AiCodexUserInputQuestionView {
    pub id: SharedString,
    pub header: Option<SharedString>,
    pub question: SharedString,
    pub options: Vec<AiCodexUserInputOptionView>,
    pub is_other: bool,
    pub is_secret: bool,
    pub selected_value: SharedString,
    pub input_slot: Option<AnyElement>,
}

pub struct AiCodexUserInputProps {
    pub interaction_id: SharedString,
    pub questions: Vec<AiCodexUserInputQuestionView>,
    pub auto_resolution_ms: Option<u64>,
    pub complete: bool,
    pub on_select_option: Option<Rc<dyn Fn(SharedString, SharedString, &mut Window, &mut App)>>,
    pub on_skip: ClickHandler,
    pub on_submit: ClickHandler,
}

/// Pure completeness check matching Electron `CodexUserInputCard.tsx`.
pub fn codex_user_input_is_complete(
    questions: &[(String, bool)],
    values: &std::collections::HashMap<String, String>,
) -> bool {
    !questions.is_empty()
        && questions.iter().all(|(id, is_secret)| {
            values.get(id).is_some_and(|v| {
                if *is_secret {
                    !v.is_empty()
                } else {
                    !v.trim().is_empty()
                }
            })
        })
}

/// Interactive Codex App Server user-input card matching `components/ai/CodexUserInputCard.tsx`.
pub fn ai_codex_user_input_card(
    props: AiCodexUserInputProps,
    labels: netcatty_ui::i18n::Messages,
    t: &UiTokens,
) -> AnyElement {
    use netcatty_ui::button::{NcButton, NcButtonSize, NcButtonVariant};
    let t = *t;
    let sel_card = format!("ai-codex-user-input-{}", props.interaction_id);
    let sel_skip = format!("ai-codex-user-input-skip-{}", props.interaction_id);
    let sel_submit = format!("ai-codex-user-input-submit-{}", props.interaction_id);
    let on_select_option = props.on_select_option;
    let on_skip = props.on_skip;
    let on_submit = props.on_submit;

    let mut card = div()
        .id(SharedString::from(sel_card.clone()))
        .debug_selector(move || sel_card.clone())
        .role(Role::Region)
        .aria_label(labels.text("ai.codex.appServer.userInput.title"))
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(t.border.alpha(0.70))
        .bg(t.card.alpha(0.70))
        .p(px(12.0))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::CircleQuestionMark)
                        .size(px(16.0))
                        .mt(px(2.0))
                        .flex_shrink_0()
                        .text_color(rgb(0x3b82f6)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.foreground)
                                .child(labels.text("ai.codex.appServer.userInput.title")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(20.0))
                                .text_color(t.muted_foreground)
                                .child(labels.text("ai.codex.appServer.userInput.description")),
                        ),
                ),
        );

    for q in props.questions {
        let legend = match q.header.as_ref().filter(|h| !h.trim().is_empty()) {
            Some(header) => format!("{header}: {}", q.question),
            None => q.question.to_string(),
        };
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.foreground)
                    .child(legend),
            );
        if !q.options.is_empty() {
            let mut opts_col = div().flex().flex_col().gap(px(6.0));
            for (idx, opt) in q.options.into_iter().enumerate() {
                let selected = q.selected_value == opt.label;
                let opt_id = format!("ai-codex-opt-{}-{}-{}", props.interaction_id, q.id, idx);
                let q_id = q.id.clone();
                let opt_label = opt.label.clone();
                let on_sel = on_select_option.clone();
                let mut row = div()
                    .id(SharedString::from(opt_id.clone()))
                    .debug_selector(move || opt_id.clone())
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.border.alpha(0.50))
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(12.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.muted.alpha(0.40)))
                    .child(
                        div()
                            .mt(px(2.0))
                            .size(px(14.0))
                            .flex_shrink_0()
                            .rounded(px(RADIUS_FULL))
                            .border_1()
                            .border_color(if selected { t.primary } else { t.border })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded(px(RADIUS_FULL))
                                        .bg(t.primary),
                                )
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.foreground)
                                    .child(opt.label),
                            )
                            .when_some(opt.description, |el, desc| {
                                el.child(
                                    div()
                                        .text_color(t.muted_foreground)
                                        .line_height(px(20.0))
                                        .child(desc),
                                )
                            }),
                    );
                if let Some(cb) = on_sel {
                    row = row.on_click(move |_, w, cx| cb(q_id.clone(), opt_label.clone(), w, cx));
                }
                opts_col = opts_col.child(row);
            }
            block = block.child(opts_col);
            if q.is_other {
                if let Some(slot) = q.input_slot {
                    block = block.child(slot);
                }
            }
        } else if let Some(slot) = q.input_slot {
            block = block.child(slot);
        }
        card = card.child(block);
    }

    if props.auto_resolution_ms.is_some() {
        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(t.muted_foreground)
                .child(labels.text("ai.codex.appServer.userInput.autoResolve")),
        );
    }

    card.child(
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                div()
                    .debug_selector({
                        let sel = sel_skip.clone();
                        move || sel.clone()
                    })
                    .child(
                        NcButton::new(SharedString::from(sel_skip), &t)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Sm)
                            .label(labels.text("ai.codex.appServer.userInput.skip"))
                            .on_click(move |e, w, cx| on_skip(e, w, cx)),
                    ),
            )
            .child(
                div()
                    .debug_selector({
                        let sel = sel_submit.clone();
                        move || sel.clone()
                    })
                    .child(
                        NcButton::new(SharedString::from(sel_submit), &t)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Sm)
                            .disabled(!props.complete)
                            .label(labels.text("ai.codex.appServer.userInput.submit"))
                            .on_click(move |e, w, cx| on_submit(e, w, cx)),
                    ),
            ),
    )
    .into_any_element()
}

// ============================================================================
// CodeBuddy / Grok / OpenCode Elicitation Card (CodebuddyElicitationCard.tsx)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiElicitationOptionView {
    pub key: SharedString,
    pub label: SharedString,
}

pub struct AiElicitationFieldView {
    pub id: SharedString,
    pub title: SharedString,
    pub description: Option<SharedString>,
    pub field_type: SharedString,
    pub required: bool,
    pub options: Vec<AiElicitationOptionView>,
    pub selected_keys: Vec<SharedString>,
    pub validation_error: Option<SharedString>,
    pub control_slot: Option<AnyElement>,
}

pub struct AiCodebuddyElicitationProps {
    pub elicitation_id: SharedString,
    pub source: Option<SharedString>,
    pub message: Option<SharedString>,
    pub fields: Vec<AiElicitationFieldView>,
    pub complete: bool,
    pub submitting: bool,
    pub error: Option<SharedString>,
    pub on_toggle_option: Option<Rc<dyn Fn(SharedString, SharedString, &mut Window, &mut App)>>,
    pub on_cancel: ClickHandler,
    pub on_decline: Option<ClickHandler>,
    pub on_accept: ClickHandler,
}

pub fn elicitation_title_key(source: Option<&str>) -> &'static str {
    match source {
        Some("grok") => "ai.grok.userQuestion.title",
        Some("opencode-native") => "ai.opencode.userQuestion.title",
        _ => "ai.codebuddy.elicitation.title",
    }
}

pub fn elicitation_is_native_question(source: Option<&str>) -> bool {
    matches!(source, Some("grok") | Some("opencode-native") | Some("codebuddy-native"))
}

/// Interactive elicitation card matching `components/ai/CodebuddyElicitationCard.tsx:95-272`.
pub fn ai_codebuddy_elicitation_card(
    props: AiCodebuddyElicitationProps,
    labels: netcatty_ui::i18n::Messages,
    t: &UiTokens,
) -> AnyElement {
    use netcatty_ui::button::{NcButton, NcButtonSize, NcButtonVariant};
    let t = *t;
    let is_native = elicitation_is_native_question(props.source.as_deref());
    let title = labels.text(elicitation_title_key(props.source.as_deref()));
    let desc = props
        .message
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| {
            SharedString::from(labels.text(if is_native {
                "ai.grok.userQuestion.description"
            } else {
                "ai.codebuddy.elicitation.description"
            }))
        });
    let sel_card = format!("ai-elicitation-{}", props.elicitation_id);
    let sel_cancel = format!("ai-elicitation-cancel-{}", props.elicitation_id);
    let sel_decline = format!("ai-elicitation-decline-{}", props.elicitation_id);
    let sel_accept = format!("ai-elicitation-accept-{}", props.elicitation_id);
    let on_toggle = props.on_toggle_option;
    let on_cancel = props.on_cancel;
    let on_decline = props.on_decline;
    let on_accept = props.on_accept;

    let mut card = div()
        .id(SharedString::from(sel_card.clone()))
        .debug_selector(move || sel_card.clone())
        .role(Role::Region)
        .aria_label(title)
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(gpui::Hsla::from(rgb(0x3b82f6)).alpha(0.30))
        .bg(t.card.alpha(0.70))
        .p(px(12.0))
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::CircleQuestionMark)
                        .size(px(16.0))
                        .mt(px(2.0))
                        .flex_shrink_0()
                        .text_color(rgb(0x3b82f6)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(20.0))
                                .text_color(t.muted_foreground)
                                .child(desc),
                        ),
                ),
        );

    for field in props.fields {
        let label_text = if field.required {
            format!("{} *", field.title)
        } else {
            field.title.to_string()
        };
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.foreground)
                    .child(label_text),
            )
            .when_some(field.description, |el, d| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.muted_foreground)
                        .child(d),
                )
            });

        if let Some(slot) = field.control_slot {
            block = block.child(slot);
        } else if !field.options.is_empty() {
            let mut opts = div().flex().flex_col().gap(px(6.0));
            let is_multi = field.field_type.as_ref() == "array";
            for (idx, opt) in field.options.into_iter().enumerate() {
                let checked = field.selected_keys.iter().any(|k| k == &opt.key);
                let opt_id = format!("ai-elicit-opt-{}-{}-{}", props.elicitation_id, field.id, idx);
                let f_id = field.id.clone();
                let o_key = opt.key.clone();
                let cb = on_toggle.clone();
                let mut row = div()
                    .id(SharedString::from(opt_id.clone()))
                    .debug_selector(move || opt_id.clone())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.border.alpha(0.50))
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(px(12.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.muted.alpha(0.40)))
                    .child(
                        div()
                            .size(px(14.0))
                            .flex_shrink_0()
                            .rounded(px(if is_multi { 3.0 } else { RADIUS_FULL }))
                            .border_1()
                            .border_color(if checked { t.primary } else { t.border })
                            .bg(if checked && is_multi {
                                t.primary
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(checked && !is_multi, |el| {
                                el.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded(px(RADIUS_FULL))
                                        .bg(t.primary),
                                )
                            })
                            .when(checked && is_multi, |el| {
                                el.child(
                                    Icon::new(IconName::Check)
                                        .size(px(10.0))
                                        .text_color(t.primary_foreground),
                                )
                            }),
                    )
                    .child(div().text_color(t.foreground).child(opt.label));
                if let Some(cb) = cb {
                    row = row.on_click(move |_, w, cx| cb(f_id.clone(), o_key.clone(), w, cx));
                }
                opts = opts.child(row);
            }
            block = block.child(opts);
        }

        if let Some(err) = field.validation_error {
            block = block.child(
                div()
                    .text_size(px(11.0))
                    .text_color(t.destructive)
                    .child(err),
            );
        }
        card = card.child(block);
    }

    if let Some(err) = props.error {
        card = card.child(
            div()
                .text_size(px(11.0))
                .text_color(t.destructive)
                .child(err),
        );
    }

    let mut footer = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap(px(8.0))
        .child(
            div()
                .debug_selector({
                    let sel = sel_cancel.clone();
                    move || sel.clone()
                })
                .child(
                    NcButton::new(SharedString::from(sel_cancel), &t)
                        .variant(NcButtonVariant::Ghost)
                        .size(NcButtonSize::Sm)
                        .disabled(props.submitting)
                        .label(labels.text("common.cancel"))
                        .on_click(move |e, w, cx| on_cancel(e, w, cx)),
                ),
        );

    if !is_native {
        if let Some(on_decline) = on_decline {
            footer = footer.child(
                div()
                    .debug_selector({
                        let sel = sel_decline.clone();
                        move || sel.clone()
                    })
                    .child(
                        NcButton::new(SharedString::from(sel_decline), &t)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .disabled(props.submitting)
                            .label(labels.text("ai.codebuddy.elicitation.decline"))
                            .on_click(move |e, w, cx| on_decline(e, w, cx)),
                    ),
            );
        }
    }

    footer = footer.child(
        div()
            .debug_selector({
                let sel = sel_accept.clone();
                move || sel.clone()
            })
            .child(
                NcButton::new(SharedString::from(sel_accept), &t)
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Sm)
                    .disabled(props.submitting || !props.complete)
                    .label(labels.text(if is_native {
                        "ai.grok.userQuestion.submit"
                    } else {
                        "ai.codebuddy.elicitation.accept"
                    }))
                    .on_click(move |e, w, cx| on_accept(e, w, cx)),
            ),
    );

    card.child(footer).into_any_element()
}

