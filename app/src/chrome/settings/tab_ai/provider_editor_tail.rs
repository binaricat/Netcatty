use super::*;
use crate::chrome::settings::sections::{render_settings_select, SelectLayout};
#[path = "provider_model_inputs.rs"]
mod model_inputs;
use gpui_kit::component::input::InputState;
use model_inputs::{placeholder, MODEL_KEY};

pub(super) struct ProviderFormTailCtx<'a> {
    pub(super) view: &'a SettingsWindowView,
    pub(super) input_owner: gpui_kit::WindowId,
    pub(super) entity_id: EntityId,
    pub(super) tokens: &'a crate::theme::NetcattyTokens,
    pub(super) ui: &'a netcatty_ui::tokens::UiTokens,
    pub(super) messages: crate::chrome::i18n::Messages,
    pub(super) ed: &'a ProviderEditorSession,
    pub(super) live_model: &'a str,
    pub(super) can_fetch: bool,
    pub(super) can_suggest: bool,
    pub(super) suggestions: &'a [FetchedModel],
    pub(super) presentation: &'a ModelSuggestionsPresentation,
    pub(super) save_disabled: bool,
    pub(super) test_disabled: bool,
    pub(super) emerald: Hsla,
    pub(super) amber: Hsla,
    pub(super) model_state: &'a Entity<InputState>,
    pub(super) cw_state: &'a Entity<InputState>,
    pub(super) adv_max_tokens: &'a Entity<InputState>,
    pub(super) adv_temp: &'a Entity<InputState>,
    pub(super) adv_top_p: &'a Entity<InputState>,
    pub(super) adv_freq: &'a Entity<InputState>,
    pub(super) adv_pres: &'a Entity<InputState>,
}

pub(super) fn append_provider_config_tail(
    mut form: Div,
    ctx: ProviderFormTailCtx<'_>,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let ProviderFormTailCtx {
        view,
        input_owner,
        entity_id,
        tokens,
        ui,
        messages,
        ed,
        live_model,
        can_fetch,
        can_suggest,
        suggestions,
        presentation,
        save_disabled,
        test_disabled,
        emerald,
        amber,
        model_state,
        cw_state,
        adv_max_tokens,
        adv_temp,
        adv_top_p,
        adv_freq,
        adv_pres,
    } = ctx;
    let model_state = model_state.clone();
    let cw_state = cw_state.clone();
    let adv_max_tokens = adv_max_tokens.clone();
    let adv_temp = adv_temp.clone();
    let adv_top_p = adv_top_p.clone();
    let adv_freq = adv_freq.clone();
    let adv_pres = adv_pres.clone();
    let inputs = model_inputs::bind(
        &model_state,
        &cw_state,
        ed.instance,
        can_suggest,
        window,
        cx,
    );
    let accepted = inputs.read(cx).accepted.clone();
    let accepted_key = accepted.clone();
    let scroll = inputs.read(cx).scroll.clone();
    let keyboard_scroll = scroll.clone();
    let keyboard_input = model_state.clone();
    placeholder(
        &model_state,
        messages.text(if can_suggest {
            "ai.providers.searchModel"
        } else {
            "ai.providers.defaultModel.placeholder"
        }),
        window,
        cx,
    );
    placeholder(
        &adv_max_tokens,
        messages.text("ai.providers.advancedParams.maxTokens.placeholder"),
        window,
        cx,
    );
    for field in [&adv_temp, &adv_top_p, &adv_freq, &adv_pres] {
        placeholder(
            field,
            messages.text("ai.providers.advancedParams.default"),
            window,
            cx,
        );
    }
    // Typing an exact ID before a discovery response arrives should have
    // the same effect as selecting it from the results.
    let selected_context = model_inputs::selected_context(&ed.discovery, live_model);
    if let Some(limit) = selected_context {
        let id = live_model.trim();
        if ed.model_context_windows.get(id) != Some(&limit) {
            with_ai_store(entity_id, |store| {
                if let Some(editor) = store.editor.as_mut() {
                    editor.model_context_windows =
                        merge_model_context_window(&editor.model_context_windows, id, Some(limit));
                }
            });
        }
    }
    if ed.discovery.should_auto_fetch(can_fetch) {
        let weak = cx.weak_entity();
        let key = ed.discovery.discovery_key.clone();
        let instance = ed.instance;
        window.on_next_frame(move |_, cx| {
            let _ = weak.update(cx, |view, cx| {
                let ready = with_ai_store(cx.entity_id(), |store| {
                    store.editor.as_ref().is_some_and(|editor| {
                        editor.instance == instance
                            && editor.discovery.discovery_key == key
                            && editor.discovery.should_auto_fetch(can_fetch)
                    })
                });
                if ready {
                    trigger_model_discovery_fetch(input_owner, view, false, cx);
                }
            });
        });
    }
    let refresh_ui = *ui;
    let refresh_label = messages.text("ai.providers.refreshModels");
    // 7. Default Model (`ModelSelector` with live `/models` discovery + preset suggestions)
    let show_dropdown = ed.discovery.is_open && can_suggest;
    form = form.child(
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .capture_key_down(cx.listener(
                move |_this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if !show_dropdown
                        || !keyboard_input.focus_handle(cx).is_focused(window)
                        || keyboard_input.read(cx).is_composing()
                        || !matches!(key, "up" | "down" | "enter" | "escape")
                    {
                        return;
                    }
                    cx.stop_propagation();
                    let query = UiInputRegistry::value(input_owner, MODEL_KEY, &*cx);
                    let entity = cx.entity_id();
                    let choice = with_ai_store(entity, |store| {
                        let editor = store.editor.as_mut()?;
                        let choice = model_selector_key_action(editor, key, &query);
                        if matches!(key, "up" | "down") {
                            keyboard_scroll.scroll_to_item(editor.discovery.highlight);
                        }
                        choice
                    });
                    if let Some(id) = choice {
                        *accepted_key.borrow_mut() = Some(id.clone());
                        UiInputRegistry::set_value(MODEL_KEY, &id, window, &mut *cx);
                    }
                    cx.notify();
                },
            ))
            .child(
                div()
                    .text_size(px(12.)).line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("ai.providers.defaultModel")),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .id("ai-provider-model-input")
                            .debug_selector(|| "ai-provider-model-input".into())
                            .when(can_suggest, |field| {
                                field.on_click(cx.listener(|_, _, _, cx| {
                                    with_ai_store(cx.entity_id(), |store| {
                                        if let Some(editor) = store.editor.as_mut() {
                                            editor.discovery.is_open = true;
                                        }
                                    });
                                    cx.notify();
                                }))
                            })
                            .child(NcInput::new(&model_state, &ui).height(px(32.)).padding_x(px(2.)).font_size(px(14.))),
                    )
                    .when(can_suggest, |el| {
                        el.child(
                            NcButton::new("ai-model-selector-toggle", &ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::IconSm)
                                .accessibility_label(messages.text("ai.providers.defaultModel"))
                                .icon(if show_dropdown {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let eid = cx.entity_id();
                                    let should_fetch = with_ai_store(eid, |store| {
                                        let Some(e) = store.editor.as_mut() else {
                                            return false;
                                        };
                                        e.discovery.is_open = !e.discovery.is_open;
                                        e.discovery.should_auto_fetch(can_fetch)
                                    });
                                    if should_fetch {
                                        trigger_model_discovery_fetch(input_owner, this, false, cx);
                                    } else {
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .when(can_fetch, |el| {
                        el.child(
                            div()
                                .id("ai-model-refresh-tooltip")
                                .tooltip(move |w, cx| {
                                    netcatty_ui::controls::nc_tooltip_builder(
                                        refresh_label,
                                        refresh_ui,
                                    )(w, cx)
                                })
                                .child(
                                    NcButton::new("ai-model-selector-refresh", &ui)
                                        .accessibility_label(refresh_label)
                                        .loading(ed.discovery.is_loading)
                                        .variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::IconSm)
                                        .icon(IconName::RefreshCw)
                                        .disabled(ed.discovery.is_loading)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let eid = cx.entity_id();
                                            with_ai_store(eid, |store| {
                                                if let Some(e) = store.editor.as_mut() {
                                                    e.discovery.is_open = true;
                                                }
                                            });
                                            trigger_model_discovery_fetch(
                                                input_owner,
                                                this,
                                                true,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                    }),
            )
            .when(show_dropdown, |el| {
                let mut list_box = div()
                    .id("ai-model-selector-dropdown")
                    .debug_selector(|| "ai-model-selector-dropdown".into())
                    .track_scroll(&scroll)
                    .occlude()
                    .w_full()
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.popover)
                    .shadow(ui.popover_shadow())
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    });

                if !presentation.show_suggestions {
                    let msg = match presentation.empty_state {
                        Some(ModelSuggestionsEmptyState::Loading) => {
                            messages.text("ai.providers.loadingModels").to_string()
                        }
                        Some(ModelSuggestionsEmptyState::Error) => ed
                            .discovery
                            .error
                            .clone()
                            .unwrap_or_else(|| messages.text("common.error").to_string()),
                        Some(ModelSuggestionsEmptyState::NoMatches) => {
                            messages.text("ai.providers.noMatchingModels").to_string()
                        }
                        _ => messages.text("ai.providers.clickToLoadModels").to_string(),
                    };
                    let is_err =
                        presentation.empty_state == Some(ModelSuggestionsEmptyState::Error);
                    list_box = list_box.child(
                        div()
                            .px(px(12.0))
                            .py(px(10.0))
                            .text_center()
                            .text_size(px(11.5))
                            .text_color(if is_err {
                                tokens.destructive
                            } else {
                                tokens.muted_foreground
                            })
                            .child(msg),
                    );
                } else {
                    for (idx, m) in suggestions.iter().take(100).enumerate() {
                        let is_sel = m.id == live_model;
                        let focused = idx == ed.discovery.highlight;
                        let selected = accepted.clone();
                        let mid = m.id.clone();
                        let mcw = m.context_window;
                        let hover_bg = tokens.accent.alpha(0.6);
                        list_box = list_box.child(
                            div()
                                .id(SharedString::from(format!("ai-model-opt-{idx}")))
                                .debug_selector(move || format!("ai-model-opt-{idx}"))
                                .flex_shrink_0()
                                .w_full()
                                .px(px(10.0))
                                .py(px(6.0))
                                .cursor_pointer()
                                .bg(if is_sel {
                                    tokens.accent
                                } else if focused {
                                    hover_bg
                                } else {
                                    transparent_black()
                                })
                                .hover(move |s| s.bg(hover_bg))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .on_click(cx.listener(move |_this, _, window, cx| {
                                    let eid = cx.entity_id();
                                    *selected.borrow_mut() = Some(mid.clone());
                                    UiInputRegistry::set_value(MODEL_KEY, &mid, window, &mut *cx);
                                    with_ai_store(eid, |store| {
                                        if let Some(e) = store.editor.as_mut() {
                                            e.model_context_windows = merge_model_context_window(
                                                &e.model_context_windows,
                                                &mid,
                                                mcw,
                                            );
                                            e.discovery.is_open = false;
                                        }
                                    });
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(12.0))
                                        .text_color(if is_sel {
                                            tokens.accent_foreground
                                        } else {
                                            tokens.foreground
                                        })
                                        .truncate()
                                        .child(m.id.clone()),
                                )
                                .when(is_sel, |opt| {
                                    opt.child(
                                        Icon::new(IconName::Check)
                                            .size(px(12.0))
                                            .text_color(tokens.accent_foreground),
                                    )
                                }),
                        );
                    }
                }

                if let Some(footer) = presentation.footer_state {
                    let is_err = footer == ModelSuggestionsFooterState::Error;
                    let text = if is_err {
                        ed.discovery
                            .error
                            .clone()
                            .unwrap_or_else(|| messages.text("common.error").to_string())
                    } else {
                        messages.text("ai.providers.loadingModels").to_string()
                    };
                    list_box = list_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.4))
                            .text_center()
                            .text_size(px(10.5))
                            .text_color(if is_err {
                                tokens.destructive
                            } else {
                                tokens.muted_foreground
                            })
                            .child(text),
                    );
                }

                if suggestions.len() > 100 {
                    list_box = list_box.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.4))
                            .text_center()
                            .text_size(px(10.5))
                            .text_color(tokens.muted_foreground)
                            .child(messages.format(
                                "ai.providers.showingModels",
                                &[("count", &suggestions.len().to_string())],
                            )),
                    );
                }

                el.child(
                    deferred(
                        div()
                            .absolute()
                            .top(px(56.))
                            .left_0()
                            .right_0()
                            .child(list_box),
                    )
                    .with_priority(Z_POPOVER),
                )
            }),
    );

    // 8. Context Window + Skip TLS Verification
    let automatic = netcatty_domain::ai_context_window::resolve(
        live_model,
        None,
        selected_context.or_else(|| ed.model_context_windows.get(live_model.trim()).copied()),
    )
    .to_string();
    if cw_state.read(cx).presentation().placeholder().as_ref() != automatic.as_str() {
        cw_state.update(cx, |input, cx| input.set_placeholder(automatic, window, cx));
    }
    let hint = messages.format(
        "ai.providers.contextWindow.help",
        &[(
            "min",
            &netcatty_domain::ai_context_window::MIN_MANUAL.to_string(),
        )],
    );
    form = form
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(12.)).line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM).text_color(tokens.muted_foreground)
                    .child(messages.text("ai.providers.contextWindow")))
                .child(NcInput::new(&cw_state, &ui)
                    .height(px(32.)).padding_x(px(2.)).font_size(px(14.))
                    .error(ed.context_window_error.is_some()))
                .when_some(ed.context_window_error.clone(), |el, err| {
                    el.child(div().mt(px(4.)).text_size(px(11.)).line_height(px(16.))
                        .text_color(tokens.destructive).child(err))
                })
                .child(div().mt(px(4.)).text_size(px(11.)).line_height(px(16.))
                    .text_color(tokens.muted_foreground.alpha(0.7)).child(hint)),
        )
        .child(
            div()
                .id("ai-provider-skip-tls-row")
                .debug_selector(|| "ai-provider-skip-tls-row".into())
                .role(Role::CheckBox)
                .aria_label(messages.text("ai.providers.skipTLSVerify"))
                .aria_toggled(ed.tls_base.is_some().into())
                .focusable()
                .tab_index(0)
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .capture_key_down(cx.listener(move |_, e: &KeyDownEvent, w, cx| {
                    if e.keystroke.key == "space" {
                        w.prevent_default();
                        cx.stop_propagation();
                        toggle_tls(input_owner, cx);
                    }
                }))
                .on_click(cx.listener(move |_this, _, _, cx| {
                    toggle_tls(input_owner, cx);
                }))
                .child(NcCheckbox::new(
                    "ai-provider-skip-tls",
                    ed.tls_base.is_some(),
                    &ui,
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.skipTLSVerify")),
                ),
        );

    // 9. Collapsible Advanced Parameters
    form = form.child(
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .id("ai-provider-adv-toggle")
                    .role(Role::Button)
                    .aria_label(messages.text("ai.providers.advancedParams"))
                    .aria_expanded(ed.show_advanced)
                    .debug_selector(|| "ai-provider-adv-toggle".into())
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground)
                    .focusable()
                    .tab_index(0)
                    .capture_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            window.prevent_default();
                            cx.stop_propagation();
                            toggle_advanced(cx);
                        }
                    }))
                    .on_click(cx.listener(|_, _, _, cx| toggle_advanced(cx)))
                    .child(
                        Icon::new(if ed.show_advanced {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(13.0)),
                    )
                    .child(messages.text("ai.providers.advancedParams"))
                    .test_support(),
            )
            .when(ed.show_advanced, |el| {
                let mut fields = div().ml(px(4.)).border_l_2().border_color(tokens.border.alpha(0.4))
                    .pl(px(16.)).flex().flex_col().gap(px(10.))
                    .child(div().text_size(px(11.)).line_height(px(16.))
                        .text_color(tokens.muted_foreground.alpha(0.7))
                        .child(messages.text("ai.providers.advancedParams.hint")));
                for (name, range, field, min, max, step) in [
                    ("max_tokens", "", adv_max_tokens, 1., u32::MAX as f64, 1.),
                    ("temperature", "(0–2)", adv_temp, 0., 2., 0.1),
                    ("top_p", "(0–1)", adv_top_p, 0., 1., 0.05),
                    ("frequency_penalty", "(-2–2)", adv_freq, -2., 2., 0.1),
                    ("presence_penalty", "(-2–2)", adv_pres, -2., 2., 0.1),
                ] {
                    let hint = if name == "max_tokens" {
                        "ai.providers.advancedParams.maxTokens.placeholder"
                    } else {
                        "ai.providers.advancedParams.default"
                    };
                    placeholder(&field, messages.text(hint), window, cx);
                    fields = fields.child(div().flex().flex_col().gap(px(0.))
                        .child(div().flex().items_center().gap(px(4.))
                            .text_size(px(12.)).line_height(px(24.)).text_color(tokens.muted_foreground)
                            .child(name).child(div().text_color(tokens.muted_foreground.alpha(0.5)).child(range)))
                        .child(div().debug_selector(move ||format!("ai-provider-param-{name}"))
                            .child(NcInput::new(&field, &ui)
                                .height(px(32.)).padding_x(px(2.)).font_size(px(14.)).aria_label(name))
                            .capture_key_down(move |event, w, cx| {
                                let up = match event.keystroke.key.as_str() {
                                    "up" => true, "down" => false, _ => return,
                                };
                                cx.stop_propagation();
                                w.prevent_default();
                                let next = model_inputs::step_parameter(
                                    &field.read(cx).value(), up, min, max, step,
                                );
                                field.update(cx, |input, cx| input.set_value(next, w, cx));
                            })));
                }
                let options = model_inputs::reasoning_options(messages);
                let label = options.iter().find(|(v,_)| *v == ed.reasoning_effort)
                    .map(|(_, label)| *label).unwrap_or(options[0].1);
                el.child(fields.child(div().flex().flex_col()
                    .child(div().text_size(px(12.)).line_height(px(24.))
                        .text_color(tokens.muted_foreground).child("reasoning_effort"))
                    .child(render_settings_select(
                        "ai-adv-reasoning-effort", view, tokens,
                        ed.reasoning_effort.clone().into(), label.into(),
                        options.into_iter().map(|(v,l)| NcSelectOption::new(v,l)).collect(),
                        SelectLayout::CompactFullWidth, None,
                        |_this, wire, _, cx| {
                            with_ai_store(cx.entity_id(), |store| {
                                if let Some(e) = store.editor.as_mut() {
                                    e.reasoning_effort = wire.to_string();
                                }
                            });
                        }, cx,
                    ))
                    .child(div().mt(px(4.)).text_size(px(11.)).line_height(px(16.))
                        .text_color(tokens.muted_foreground.alpha(0.7))
                        .child(messages.text("ai.providers.advancedParams.reasoningEffort.help")))))
            }),
    );

    // 10. Actions row: Save, Test Connection, Cancel + live probe status
    form = form.child(
        div()
            .pt(px(4.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        NcButton::new("ai-provider-save", &ui)
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Sm)
                            .height(px(32.))
                            .font_size(px(14.))
                            .gap_px(px(6.))
                            .icon(IconName::Check)
                            .label(messages.text("common.save"))
                            .accessibility_label(messages.text("common.save"))
                            .disabled(save_disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                handle_save_provider_form(input_owner, this, cx);
                            })),
                    )
                    .child(
                        NcButton::new("ai-provider-test", &ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Sm)
                            .height(px(32.))
                            .font_size(px(14.))
                            .gap_px(px(6.))
                            .icon(IconName::RefreshCw)
                            .label(if ed.is_testing {
                                messages.text("ai.providers.test.testing")
                            } else {
                                messages.text("ai.providers.test")
                            })
                            .accessibility_label(messages.text(if ed.is_testing {
                                "ai.providers.test.testing"
                            } else {
                                "ai.providers.test"
                            }))
                            .loading(ed.is_testing)
                            .disabled(test_disabled)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                trigger_provider_connection_probe(input_owner, this, cx);
                            })),
                    )
                    .child(
                        NcButton::new("ai-provider-cancel", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Sm)
                            .height(px(32.))
                            .font_size(px(14.))
                            .gap_px(px(6.))
                            .label(messages.text("common.cancel"))
                            .accessibility_label(messages.text("common.cancel"))
                            .on_click(cx.listener(move |_this, _, _, cx| {
                                let eid = cx.entity_id();
                                with_ai_store(eid, |store| {
                                    store.editor = None;
                                });
                                UiInputRegistry::remove_prefix(
                                    input_owner,
                                    "settings.ai.provider.",
                                    &mut *cx,
                                );
                                cx.notify();
                            })),
                    ),
            )
            .when(ed.is_testing || ed.probe_result.is_some(), |el| {
                let (color, text) = if ed.is_testing {
                    (
                        tokens.muted_foreground,
                        messages.text("ai.providers.test.testing").to_string(),
                    )
                } else if let Some(ref res) = ed.probe_result {
                    let c = match res.health {
                        ProviderProbeHealth::Ok => emerald,
                        ProviderProbeHealth::Warn => amber,
                        ProviderProbeHealth::Error => tokens.destructive,
                    };
                    (c, res.message.clone())
                } else {
                    (tokens.muted_foreground, String::new())
                };
                el.child(div().text_size(px(11.5)).text_color(color).child(text))
            }),
    );

    form.into_any_element()
}

fn toggle_tls(input_owner: gpui_kit::WindowId, cx: &mut Context<SettingsWindowView>) {
    let base = UiInputRegistry::value(input_owner, "settings.ai.provider.base_url", cx);
    with_ai_store(cx.entity_id(), |store| {
        if let Some(e) = store.editor.as_mut() {
            e.tls_base = (e.tls_base.is_none() && custom_tls_base(e.preset_id, &base))
                .then(|| base.trim().to_owned());
        }
    });
    cx.notify();
}


fn toggle_advanced(cx: &mut Context<SettingsWindowView>) {
    with_ai_store(cx.entity_id(), |store| {
        if let Some(editor) = store.editor.as_mut() {
            editor.show_advanced = !editor.show_advanced;
        }
    });
    cx.notify();
}
