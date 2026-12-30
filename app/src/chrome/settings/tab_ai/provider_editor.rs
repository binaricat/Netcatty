use super::*;

pub(super) fn render_provider_config_form(
    view: &SettingsWindowView,
    provider: &ProviderConfig,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let entity_id = cx.entity_id();
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let preset = provider_preset(provider.provider_id);
    let fixed_protocol = preset.fixed_protocol;

    let name_state = UiInputRegistry::ensure(
        "settings.ai.provider.name",
        &provider.name,
        messages.text("ai.providers.name.placeholder"),
        window,
        &mut *cx,
    );
    let key_state = UiInputRegistry::ensure_masked(
        "settings.ai.provider.api_key",
        "",
        messages.text("ai.providers.apiKey.placeholder"),
        window,
        &mut *cx,
    );
    let key_hint = messages.text(if provider.api_key.is_some() && with_ai_store(entity_id, |store| store.editor.as_ref().is_some_and(|e|e.is_decrypting)) {
        "ai.providers.apiKey.decrypting"
    } else { "ai.providers.apiKey.placeholder" });
    if key_state.read(cx).presentation().placeholder().as_ref() != key_hint {
        key_state.update(cx, |field, cx| field.set_placeholder(key_hint, window, cx));
    }
    let url_state = UiInputRegistry::ensure(
        "settings.ai.provider.base_url",
        provider.base_url.as_deref().unwrap_or(preset.default_base_url),
        if preset.default_base_url.is_empty() {
            "https://"
        } else {
            preset.default_base_url
        },
        window,
        &mut *cx,
    );
    let model_state = UiInputRegistry::ensure(
        "settings.ai.provider.default_model",
        provider.default_model.as_deref().unwrap_or(""),
        messages.text("ai.providers.searchModel"),
        window,
        &mut *cx,
    );
    let cw_state = UiInputRegistry::ensure(
        "settings.ai.provider.context_window",
        &provider
            .context_window
            .map(|v| v.to_string())
            .unwrap_or_default(),
        "Auto",
        window,
        &mut *cx,
    );
    let adv_max_tokens = UiInputRegistry::ensure(
        "settings.ai.provider.adv.max_tokens",
        "",
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let adv_temp = UiInputRegistry::ensure(
        "settings.ai.provider.adv.temperature",
        "",
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let adv_top_p = UiInputRegistry::ensure(
        "settings.ai.provider.adv.top_p",
        "",
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let adv_freq = UiInputRegistry::ensure(
        "settings.ai.provider.adv.frequency_penalty",
        "",
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let adv_pres = UiInputRegistry::ensure(
        "settings.ai.provider.adv.presence_penalty",
        "",
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );

    let live_name = UiInputRegistry::value(input_owner, "settings.ai.provider.name", &*cx);
    let live_key = UiInputRegistry::value(input_owner, "settings.ai.provider.api_key", &*cx);
    let live_base_url = UiInputRegistry::value(input_owner, "settings.ai.provider.base_url", &*cx);
    let live_model = UiInputRegistry::value(input_owner, "settings.ai.provider.default_model", &*cx);

    // Sync probe fingerprint, metadata source key, and header validity on render.
    let ed_snapshot = with_ai_store(entity_id, |store| {
        let ed = store.editor.as_mut()?;
        let live_rows = read_header_rows_from_inputs(input_owner, &ed.header_rows, &*cx);
        if live_rows != ed.header_rows {
            ed.headers_source_version += 1;
            ed.header_rows.clone_from(&live_rows);
        }
        let parsed_hdrs = parse_provider_header_rows(&live_rows);
        let headers_valid = parsed_hdrs.is_ok();
        let custom_headers = parsed_hdrs.unwrap_or_default();

        let resolved_style = if fixed_protocol {
            ProviderStyle::OpenAi
        } else {
            resolve_provider_style(ed.preset_id, ed.style, None)
        };
        let effective_base_raw = if live_base_url.trim().is_empty() {
            preset.default_base_url.to_string()
        } else {
            live_base_url.trim().to_string()
        };
        let resolved_base = if ed.preset_id == AiProviderId::Ollama {
            normalize_ollama_sdk_base_url(&effective_base_raw)
        } else {
            effective_base_raw
        };

        if ed.tls_base.as_deref() != Some(live_base_url.trim()) {
            ed.tls_base = None;
        }
        let skip_tls = ed.tls_base.is_some() && custom_tls_base(ed.preset_id, &resolved_base);
        let next_fp = compute_probe_fingerprint(
            &resolved_base,
            &live_key,
            &custom_headers,
            resolved_style,
            skip_tls,
            preset.models_endpoint,
            &live_model,
            ed.openai_api,
        );
        if ed.probe_fingerprint != next_fp {
            ed.probe_fingerprint = next_fp;
            ed.probe_request_id += 1;
            ed.probe_result = None;
            ed.is_testing = false;
        }

        let next_meta_key = compute_metadata_source_key(
            ed.preset_id,
            &resolved_base,
            ed.api_key_source_version,
            ed.headers_source_version,
            resolved_style,
            skip_tls,
        );
        if ed.metadata_source_key != next_meta_key {
            ed.metadata_source_key = next_meta_key;
            if !ed.model_context_windows.is_empty() {
                ed.model_context_windows.clear();
            }
        }

        let effective_endpoint =
            resolve_models_discovery_endpoint(resolved_style, preset.models_endpoint);
        let can_pass_creds = !ed.key_unread && !ed.is_decrypting && !ed.headers_loading && !ed.headers_load_error && headers_valid;
        let dkey = compute_discovery_key(
            &resolved_base,
            effective_endpoint,
            if can_pass_creds && !live_key.trim().is_empty() {
                Some(live_key.trim())
            } else {
                None
            },
            if can_pass_creds {
                Some(&custom_headers)
            } else {
                None
            },
            resolved_style,
            skip_tls,
        );
        ed.discovery.sync_discovery_key(dkey);

        Some((ed.clone(), live_rows, headers_valid, resolved_style))
    });

    let Some((ed, live_rows, headers_valid, resolved_style)) = ed_snapshot else {
        return div().into_any_element();
    };

    let effective_models_endpoint =
        resolve_models_discovery_endpoint(resolved_style, preset.models_endpoint);
    let needs_api_key = ed.preset_id != AiProviderId::Ollama;
    let can_fetch = effective_models_endpoint.is_some()
        && (!needs_api_key || !live_key.trim().is_empty())
        && !ed.key_unread && !ed.is_decrypting
        && !ed.headers_loading
        && !ed.headers_load_error
        && headers_valid;
    let defaults = provider.model_defaults();
    let has_preset_models = !defaults.is_empty();
    let can_suggest = can_fetch || has_preset_models;

    let suggestions = build_model_suggestions(
        &defaults.iter().map(String::as_str).collect::<Vec<_>>(),
        &ed.discovery.models,
        ed.discovery.has_fetched,
        &live_model,
    );
    let presentation = get_model_suggestions_presentation(
        suggestions.len(),
        ed.discovery.is_loading,
        ed.discovery.error.as_deref(),
        ed.discovery.has_fetched,
        has_preset_models,
    );

    let save_disabled = ed.is_saving
        || ed.key_unread || ed.is_decrypting
        || (!fixed_protocol && (ed.headers_loading || ed.headers_load_error || !headers_valid));
    let test_disabled = ed.is_testing
        || ed.key_unread || ed.is_decrypting
        || (!fixed_protocol && (ed.headers_loading || ed.headers_load_error || !headers_valid));

    let emerald = hsl(158.0, 64.0, 46.0);
    let amber = hsl(38.0, 92.0, 50.0);

    // Header row input states
    let header_input_states: Vec<(Entity<gpui_kit::component::input::InputState>, Entity<gpui_kit::component::input::InputState>)> = live_rows
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let n = UiInputRegistry::ensure(
                &format!("settings.ai.provider.hdr.{idx}.name"),
                &row.name,
                "X-Header",
                window,
                &mut *cx,
            );
            let v = UiInputRegistry::ensure_masked(
                &format!("settings.ai.provider.hdr.{idx}.value"),
                &row.value,
                messages.text("ai.providers.headers.value"),
                window,
                &mut *cx,
            );
            (n, v)
        })
        .collect();

    let mut form = div()
        .w_full()
        .mt(px(12.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(tokens.border.alpha(0.5))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // 1. Icon + Name
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.name")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("ai-provider-icon-trigger").debug_selector(||"ai-provider-icon-trigger".into())
                                .cursor_pointer()
                                .rounded(px(6.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|_this, _, _, cx| {
                                    let eid = cx.entity_id();
                                    with_ai_store(eid, |store| {
                                        if let Some(e) = store.editor.as_mut() {
                                            e.show_icon_picker = !e.show_icon_picker;
                                        }
                                    });
                                    cx.notify();
                                }))
                                .child(render_provider_icon_badge(
                                    ed.preset_id,
                                    if ed.icon_id.is_empty() {
                                        None
                                    } else {
                                        Some(ed.icon_id.as_str())
                                    },
                                    if ed.icon_data_url.is_empty() {
                                        None
                                    } else {
                                        Some(ed.icon_data_url.as_str())
                                    },
                                    &live_name,
                                    32.0,
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(NcInput::new(&name_state, &ui).height(px(32.)).padding_x(px(2.)).font_size(px(14.))),
                        ),
                )
                .when(ed.show_icon_picker, |el| {
                    el.child(
                        div()
                            .w_full()
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.border.alpha(0.6))
                            .bg(tokens.muted.alpha(0.25))
                            .p(px(10.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(BUILTIN_PROVIDER_ICONS.iter().map(|icon| {
                                        let is_sel =
                                            ed.icon_id == icon.id && ed.icon_data_url.is_empty();
                                        let iid = icon.id;
                                        let iname = icon.name;
                                        div()
                                            .id(SharedString::from(format!("ai-icon-pick-{iid}"))).debug_selector(move||format!("ai-icon-pick-{iid}"))
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(if is_sel {
                                                tokens.primary.alpha(0.75)
                                            } else {
                                                transparent_black()
                                            })
                                            .bg(if is_sel {
                                                tokens.primary.alpha(0.14)
                                            } else {
                                                transparent_black()
                                            })
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(tokens.list_item_hover_bg()))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .on_click(cx.listener(move |_this, _, window, cx| {
                                                let eid = cx.entity_id();
                                                let picked = with_ai_store(eid, |store| {
                                                    let Some(e) = store.editor.as_mut() else {
                                                        return false;
                                                    };
                                                    e.icon_error = None;
                                                    if is_sel {
                                                        e.icon_id.clear();
                                                        e.icon_data_url.clear();
                                                        false
                                                    } else {
                                                        e.icon_id = iid.to_string();
                                                        e.icon_data_url.clear();
                                                        true
                                                    }
                                                });
                                                if picked {
                                                    UiInputRegistry::set_value(
                                                        "settings.ai.provider.name",
                                                        iname,
                                                        window,
                                                        &mut *cx,
                                                    );
                                                }
                                                cx.notify();
                                            }))
                                            .child(render_provider_icon_badge(
                                                ed.preset_id,
                                                Some(icon.id),
                                                None,
                                                icon.label,
                                                20.0,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(tokens.foreground)
                                                    .child(icon.label),
                                            )
                                    })),
                            )
                            .when_some(ed.icon_error.clone(),|el,message|el.child(div().text_sm().text_color(tokens.destructive).child(message)))
                            .child(
                                div()
                                    .pt(px(6.0))
                                    .border_t_1()
                                    .border_color(tokens.border.alpha(0.4))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(NcButton::new("ai-icon-upload",&ui).variant(NcButtonVariant::Outline)
                                        .size(NcButtonSize::Compact).label(crate::chrome::i18n::Messages::current(cx).text("ai.providers.icon.upload"))
                                        .on_click(cx.listener(|_,_,_,cx|provider_badges::pick_upload(cx))))
                                    .child(
                                        NcButton::new("ai-icon-reset", &ui)
                                            .variant(NcButtonVariant::Ghost)
                                            .size(NcButtonSize::Xs)
                                            .icon(IconName::RotateCcw)
                                            .label(messages.text("ai.providers.icon.reset"))
                                            .on_click(cx.listener(|_this, _, _, cx| {
                                                let eid = cx.entity_id();
                                                with_ai_store(eid, |store| {
                                                    if let Some(e) = store.editor.as_mut() {
                                                        e.icon_id.clear();
                                                        e.icon_data_url.clear();
                                                        e.icon_error = None;
                                                    }
                                                });
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        NcButton::new("ai-icon-close", &ui)
                                            .variant(NcButtonVariant::Ghost)
                                            .size(NcButtonSize::Xs)
                                            .icon(IconName::X)
                                            .label(messages.text("ai.providers.icon.close"))
                                            .on_click(cx.listener(|_this, _, _, cx| {
                                                let eid = cx.entity_id();
                                                with_ai_store(eid, |store| {
                                                    if let Some(e) = store.editor.as_mut() {
                                                        e.show_icon_picker = false;
                                                    }
                                                });
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                }),
        );

    // 2. Wire-protocol style buttons (hidden for fixedProtocol providers like opencode-go)
    if !fixed_protocol {
        form = form.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.style")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .flex_wrap()
                        .children(ProviderStyle::ALL.iter().copied().map(|st| {
                            let is_sel = resolved_style == st;
                            let is_inherited = ed.style.is_none() && is_sel;
                            let name = messages.lookup(&format!("ai.providers.style.{}", st.as_str())).unwrap_or(st.label());
                            let inherited = messages.text("ai.providers.style.inherited");
                            div()
                                .id(SharedString::from(format!("ai-style-{}", st.as_str())))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(if is_sel {
                                    tokens.primary.alpha(0.75)
                                } else {
                                    tokens.border.alpha(0.6)
                                })
                                .bg(if is_sel {
                                    tokens.primary.alpha(0.14)
                                } else {
                                    tokens.background
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .text_color(if is_sel {
                                    tokens.foreground
                                } else {
                                    tokens.muted_foreground
                                })
                                .on_click(cx.listener(move |_this, _, _, cx| {
                                    let eid = cx.entity_id();
                                    with_ai_store(eid, |store| {
                                        if let Some(e) = store.editor.as_mut() {
                                            e.style = if e.style == Some(st) { None } else { Some(st) };
                                            e.tls_base = None;
                                        }
                                    });
                                    cx.notify();
                                }))
                                .child(name)
                                .when(is_inherited, |el| el.child(div().ml(px(4.)).text_size(px(9.))
                                    .text_color(tokens.muted_foreground.alpha(0.7)).child(format!("({inherited})"))))
                        })),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .line_height(px(16.5)).text_color(tokens.muted_foreground.alpha(0.7))
                        .child(messages.text("ai.providers.style.help")),
                ),
        );
    }

    // 3. OpenAI API format (Chat Completions vs Responses) when !fixedProtocol && style == OpenAi
    if !fixed_protocol && resolved_style == ProviderStyle::OpenAi {
        form = form.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.openaiApi")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .children(OpenAiApiFormat::ALL.iter().copied().map(|fmt| {
                            let is_sel = ed.openai_api == fmt;
                            div()
                                .id(SharedString::from(format!("ai-oai-api-{}", fmt.as_str())))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(if is_sel {
                                    tokens.primary.alpha(0.75)
                                } else {
                                    tokens.border.alpha(0.6)
                                })
                                .bg(if is_sel {
                                    tokens.primary.alpha(0.14)
                                } else {
                                    tokens.background
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .text_color(if is_sel {
                                    tokens.foreground
                                } else {
                                    tokens.muted_foreground
                                })
                                .on_click(cx.listener(move |_this, _, _, cx| {
                                    let eid = cx.entity_id();
                                    with_ai_store(eid, |store| {
                                        if let Some(e) = store.editor.as_mut() {
                                            if e.openai_api != fmt {
                                                e.openai_api = fmt;
                                                e.tls_base = None;
                                            }
                                        }
                                    });
                                    cx.notify();
                                }))
                                .child(messages.lookup(&format!("ai.providers.openaiApi.{}", fmt.as_str())).unwrap_or(fmt.label()))
                        })),
                )
                .child(div().text_size(px(11.)).line_height(px(16.5)).text_color(tokens.muted_foreground.alpha(0.7))
                    .child(messages.text("ai.providers.openaiApi.help"))),
        );
    }

    // 4. API Key (OS Keychain `enc:v1:` encrypted on save, masked with eye toggle)
    form = form.child(
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground).child(messages.text("ai.providers.apiKey")))
            .child(NcInput::new(&key_state, &ui)
                            .height(px(32.)).padding_x(px(2.)).font_size(px(14.))
                            .disabled(ed.is_decrypting)
                            .mask_toggle(true))
            .when(ed.key_unread, |el| el.child(div().debug_selector(|| "ai-provider-key-unread".into()).text_size(px(12.)).text_color(tokens.destructive)
                .child(messages.text("ai.providers.apiKey.loadError"))))
            .when(provider.provider_id == AiProviderId::OpencodeGo, |el| {
                el.child(div().flex().flex_wrap().gap(px(4.)).text_size(px(11.))
                    .text_color(tokens.muted_foreground.alpha(0.7))
                    .child(messages.text("ai.providers.opencodeGo.help"))
                    .child(div().id("opencode-go-console").cursor_pointer().text_color(tokens.primary)
                        .hover(|s| s.underline())
                        .on_click(|_, _, _| { open_external_https_url("https://opencode.ai/console"); })
                        .child(messages.text("ai.providers.opencodeGo.getKey"))))
            })
            .when_some(sponsors::get(provider.sponsor_key()), |el, sponsor| {
                let copy = sponsor.localized(messages);
                let url = sponsor.url.clone();
                el.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(tokens.primary.alpha(0.25))
                        .bg(tokens.primary.alpha(0.05))
                        .px(px(12.0))
                        .py(px(8.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .line_height(px(17.))
                                .text_size(px(11.0))
                                .text_color(tokens.muted_foreground)
                                .child(copy.description.clone()),
                        )
                        .child(
                            div().flex_shrink_0().child(NcButton::new("ai-sponsor-cta", &ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Xs)
                                .icon(IconName::ExternalLink)
                                .label(copy.cta.clone())
                                .on_click(move |_, _, _| {
                                    open_external_https_url(&url);
                                })),
                        ),
                )
            }),
    );

    // 5. Custom HTTP Headers (`ProviderHeadersEditor`, hidden for fixedProtocol)
    if !fixed_protocol {
        let disabled = ed.headers_loading || ed.headers_load_error || ed.is_saving;
        let mut hdr_section = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.)).line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("ai.providers.headers")),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(tokens.muted_foreground)
                    .child(messages.text("ai.providers.headers.help")),
            );

        for (idx, (n_state, v_state)) in header_input_states.iter().enumerate() {
            hdr_section = hdr_section.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(NcInput::new(n_state, &ui).height(px(32.)).padding_x(px(0.)).font_size(px(12.))
                                .disabled(disabled)
                                .aria_label(messages.text("ai.providers.headers.name"))),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            NcInput::new(v_state, &ui)
                                .height(px(32.)).padding_x(px(0.)).font_size(px(12.))
                                .disabled(disabled)
                                .aria_label(messages.text("ai.providers.headers.value")),
                        ),
                    )
                    .child(
                        NcButton::new(SharedString::from(format!("ai-hdr-rm-{idx}")), &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Sm).width(px(38.))
                            .disabled(disabled)
                            .accessibility_label(messages.text("ai.providers.headers.remove"))
                            .icon(IconName::X)
                            .on_click(cx.listener(move |_this, _, window, cx| {
                                let eid = cx.entity_id();
                                let next_rows = with_ai_store(eid, |store| {
                                    let Some(e) = store.editor.as_mut() else {
                                        return Vec::new();
                                    };
                                    let mut cur = read_header_rows_from_inputs(window.window_handle().window_id(), &e.header_rows, &*cx);
                                    if idx < cur.len() {
                                        cur.remove(idx);
                                    }
                                    e.header_rows = cur.clone();
                                    e.headers_source_version += 1;
                                    cur
                                });
                                UiInputRegistry::remove_prefix(window.window_handle().window_id(), "settings.ai.provider.hdr.", &mut *cx);
                                for (i, row) in next_rows.iter().enumerate() {
                                    let _ = UiInputRegistry::ensure(
                                        &format!("settings.ai.provider.hdr.{i}.name"),
                                        &row.name,
                                        "X-Header",
                                        window,
                                        &mut *cx,
                                    );
                                    let _ = UiInputRegistry::ensure_masked(
                                        &format!("settings.ai.provider.hdr.{i}.value"),
                                        &row.value,
                                        messages.text("ai.providers.headers.value"),
                                        window,
                                        &mut *cx,
                                    );
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        hdr_section = hdr_section.child(
            div().flex().flex_row().child(
                NcButton::new("ai-hdr-add", &ui)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm).font_size(px(14.)).icon_size(px(12.))
                    .icon(IconName::Plus)
                    .label(messages.text("ai.providers.headers.add"))
                    .accessibility_label(messages.text("ai.providers.headers.add"))
                    .disabled(disabled)
                    .on_click(cx.listener(move |_this, _, window, cx| {
                        let eid = cx.entity_id();
                        let new_idx = with_ai_store(eid, |store| {
                            let Some(e) = store.editor.as_mut() else {
                                return 0usize;
                            };
                            let mut cur = read_header_rows_from_inputs(window.window_handle().window_id(), &e.header_rows, &*cx);
                            cur.push(HeaderRow {
                                name: String::new(),
                                value: String::new(),
                            });
                            let idx = cur.len() - 1;
                            e.header_rows = cur;
                            e.headers_source_version += 1;
                            idx
                        });
                        let _ = UiInputRegistry::ensure(
                            &format!("settings.ai.provider.hdr.{new_idx}.name"),
                            "",
                            "X-Header",
                            window,
                            &mut *cx,
                        );
                        let _ = UiInputRegistry::ensure_masked(
                            &format!("settings.ai.provider.hdr.{new_idx}.value"),
                            "",
                            messages.text("ai.providers.headers.value"),
                            window,
                            &mut *cx,
                        );
                        cx.notify();
                    })),
            ),
        );

        form = form.child(hdr_section);
    }

    // Fixed-protocol providers still need feedback for a failed API key save.
    let alert = ed.save_error.clone().or_else(|| {
        if fixed_protocol {
            None
        } else if !headers_valid {
            Some(messages.text("ai.providers.headers.invalid").to_owned())
        } else if ed.headers_load_error {
            Some(messages.text("ai.providers.headers.loadError").to_owned())
        } else {
            None
        }
    });
    if let Some(message) = alert {
        form = form.child(
            div()
                .id("ai-provider-form-error")
                .role(Role::Alert)
                .aria_label(message.clone())
                .debug_selector(|| "ai-provider-form-error".into())
                .text_size(px(12.)).line_height(px(16.))
                .text_color(tokens.destructive)
                .child(message)
                .test_support(),
        );
    }

    // 6. Base URL
    form = form.child(
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_size(px(12.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.muted_foreground).child(messages.text("ai.providers.baseUrl")))
            .child(if fixed_protocol {
                    div()
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(tokens.border.alpha(0.6))
                        .bg(tokens.muted.alpha(0.35))
                        .flex()
                        .items_center()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(12.0))
                        .text_color(tokens.muted_foreground)
                        .child(preset.default_base_url)
                        .into_any_element()
                } else {
                    NcInput::new(&url_state, &ui)
                        .height(px(32.)).padding_x(px(2.)).font_size(px(14.))
                        .into_any_element()
                },
            )
            .when(fixed_protocol, |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.fixedBaseUrl.help")),
                )
            })
            .when(resolved_style == ProviderStyle::Anthropic && !fixed_protocol, |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.baseUrl.anthropicHelp")),
                )
            })
            .when(ed.preset_id == AiProviderId::Ollama, |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.baseUrl.ollamaHelp")),
                )
            }),
    );


    append_provider_config_tail(
        form,
        ProviderFormTailCtx {
            view,
            input_owner,
            entity_id,
            tokens: &tokens,
            ui: &ui,
            messages,
            ed: &ed,
            live_model: &live_model,
            can_fetch,
            can_suggest,
            suggestions: &suggestions,
            presentation: &presentation,
            save_disabled,
            test_disabled,
            emerald,
            amber,
            model_state: &model_state,
            cw_state: &cw_state,
            adv_max_tokens: &adv_max_tokens,
            adv_temp: &adv_temp,
            adv_top_p: &adv_top_p,
            adv_freq: &adv_freq,
            adv_pres: &adv_pres,
        },
        window,
        cx,
    )
}
