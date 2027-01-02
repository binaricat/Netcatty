use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn trigger_provider_connection_probe(input_owner: gpui_kit::WindowId,
    this: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    let entity_id = cx.entity_id();
    let api_key = UiInputRegistry::value(input_owner, "settings.ai.provider.api_key", &*cx);
    let raw_base_url = UiInputRegistry::value(input_owner, "settings.ai.provider.base_url", &*cx);

    let messages = netcatty_ui::i18n::Messages::current(cx);
    let probe_spec = with_ai_store(entity_id, |store| {
        let ed = store.editor.as_mut()?;
        if ed.is_decrypting || ed.key_unread || ed.headers_loading || ed.headers_load_error { return None; }
        let preset = provider_preset(ed.preset_id);
        let fixed_protocol = preset.fixed_protocol;
        let resolved_style = if fixed_protocol {
            ProviderStyle::OpenAi
        } else {
            resolve_provider_style(ed.preset_id, ed.style, None)
        };
        let base_raw = if raw_base_url.trim().is_empty() {
            preset.default_base_url.to_string()
        } else {
            raw_base_url.trim().to_string()
        };
        let resolved_base = if ed.preset_id == AiProviderId::Ollama {
            normalize_ollama_sdk_base_url(&base_raw)
        } else {
            base_raw
        };
        if let Err(issue) = validate_provider_probe_inputs(&resolved_base, &api_key, ed.preset_id) {
            ed.probe_request_id += 1;
            ed.is_testing = false;
            ed.probe_result = Some(ProbeBannerState {
                health: ProviderProbeHealth::Error,
                message: match issue {
                    ProviderProbeInputIssue::MissingBaseUrl => {
                        messages.text("ai.providers.test.missingBaseUrl").to_string()
                    }
                    ProviderProbeInputIssue::MissingApiKey => {
                        messages.text("ai.providers.test.missingApiKey").to_string()
                    }
                },
            });
            return None;
        }
        let Some(endpoint) = resolve_provider_probe_endpoint(resolved_style, preset.models_endpoint)
        else {
            ed.probe_request_id += 1;
            ed.is_testing = false;
            ed.probe_result = Some(ProbeBannerState {
                health: ProviderProbeHealth::Error,
                message: messages.text("ai.providers.test.unavailable").to_string(),
            });
            return None;
        };
        let rows = read_header_rows_from_inputs(input_owner, &ed.header_rows, &*cx);
        let Ok(custom_headers) = parse_provider_header_rows(&rows) else {
            return None;
        };
        ed.probe_request_id += 1;
        let req_id = ed.probe_request_id;
        ed.is_testing = true;
        ed.probe_result = None;
        let skip_tls = ed.tls_base.as_deref() == Some(raw_base_url.trim())
            && custom_tls_base(ed.preset_id, &resolved_base);
        Some((ed.instance, req_id, model_probe::ProviderProbe {
            id: ed.preset_id,
            base: resolved_base,
            endpoint: endpoint.to_owned(),
            key: api_key,
            headers: custom_headers,
            model: UiInputRegistry::value(input_owner, "settings.ai.provider.default_model", cx),
            style: resolved_style,
            format: ed.openai_api,
            skip_tls,
        }))
    });
    cx.notify();

    let Some((instance, req_id, probe)) = probe_spec else { return; };
    let bg = TokioRuntime::spawn(cx, async move {
        probe.run(&netcatty_transport::http_proxy::global_http_proxy()).await
    });
    let ui_task = cx.spawn(async move |this, cx| {
        let res = bg.await;
        let _ = this.update(cx, |_view, cx| {
            let eid = cx.entity_id();
            with_ai_store(eid, |store| {
                let Some(ed) = store.editor.as_mut() else {
                    return;
                };
                if ed.instance != instance || ed.probe_request_id != req_id {
                    return;
                }
                ed.is_testing = false;
                match res {
                    Ok(c) => {
                        let latency = c.latency_ms.to_string();
                        let msg = match c.health {
                            ProviderProbeHealth::Ok => messages.format("ai.providers.test.ok", &[("latency", &latency)]),
                            ProviderProbeHealth::Warn => {
                                let key = if c.error.is_some() || c.model_count == Some(0) {
                                    "ai.providers.test.warn"
                                } else { "ai.providers.test.warnSlow" };
                                messages.format(key, &[("latency", &latency)])
                            }
                            ProviderProbeHealth::Error => {
                                let detail = c.error.unwrap_or_else(|| format!("HTTP {}", c.status_code));
                                messages.format("ai.providers.test.error", &[("detail", &detail)])
                            }
                        };
                        ed.probe_result = Some(ProbeBannerState {
                            health: c.health,
                            message: msg,
                        });
                    }
                    Err(err) => {
                        ed.probe_result = Some(ProbeBannerState {
                            health: ProviderProbeHealth::Error,
                            message: messages.format("ai.providers.test.error", &[("detail", &err.to_string())]),
                        });
                    }
                }
            });
            cx.notify();
        });
    });
    this.bg_tasks.push(ui_task);
}

pub(super) fn handle_save_provider_form(window: &mut Window,
    this: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) {
    let input_owner = this.input_owner;
    let entity_id = cx.entity_id();
    let name_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.name", &*cx);
    let api_key_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.api_key", &*cx);
    let base_url_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.base_url", &*cx);
    let default_model_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.default_model", &*cx);
    let context_window_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.context_window", &*cx);
    let max_tokens_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.adv.max_tokens", &*cx);
    let temperature_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.adv.temperature", &*cx);
    let top_p_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.adv.top_p", &*cx);
    let freq_pen_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.adv.frequency_penalty", &*cx);
    let pres_pen_raw = UiInputRegistry::value(input_owner, "settings.ai.provider.adv.presence_penalty", &*cx);

    let prepared = with_ai_store(entity_id, |store| {
        let ed = store.editor.as_mut()?;
        if !store.hydrated {
            ed.save_error = Some(crate::chrome::i18n::Messages::current(cx).text("ai.toolSettings.conflict").into());
            return None;
        }
        let preset = provider_preset(ed.preset_id);
        let fixed_protocol = preset.fixed_protocol;
        if ed.is_saving
            || ed.is_decrypting || ed.key_unread
            || (!fixed_protocol && (ed.headers_loading || ed.headers_load_error))
        {
            return None;
        }
        let header_rows = read_header_rows_from_inputs(input_owner, &ed.header_rows, &*cx);
        ed.header_rows = header_rows.clone();
        let parsed_headers = if fixed_protocol {
            BTreeMap::new()
        } else {
            match parse_provider_header_rows(&header_rows) {
                Ok(h) => h,
                Err(_) => {
                    ed.save_error = Some(crate::chrome::i18n::Messages::current(cx).text("ai.providers.headers.invalid").into());
                    return None;
                }
            }
        };

        let existing = store
            .providers
            .iter()
            .chain(store.new_provider.iter())
            .find(|p| p.id == ed.provider_id)?
            .clone();
        let trimmed_cw = context_window_raw.trim();
        let manual_cw = if trimmed_cw.is_empty() {
            None
        } else {
            match trimmed_cw.parse::<u64>() {
                Ok(n) if netcatty_domain::ai_context_window::valid_override(n, existing.context_window) => Some(n),
                _ => {
                    ed.context_window_error =
                        Some(crate::chrome::i18n::Messages::current(cx).format(
                            "ai.providers.contextWindow.error",
                            &[("min", &netcatty_domain::ai_context_window::MIN_MANUAL.to_string())],
                        ));
                    return None;
                }
            }
        };
        ed.context_window_error = None;
        ed.save_error = None;

        let mut cleaned_ap = ProviderAdvancedParams::default();
        if let Ok(n) = max_tokens_raw.trim().parse::<f64>() {
            if n.is_finite() && n > 0.0 {
                cleaned_ap.max_tokens = Some((n.round() as u32).max(1));
            }
        }
        if let Ok(n) = temperature_raw.trim().parse::<f64>() {
            if n.is_finite() {
                cleaned_ap.temperature = Some(n.clamp(0.0, 2.0));
            }
        }
        if let Ok(n) = top_p_raw.trim().parse::<f64>() {
            if n.is_finite() {
                cleaned_ap.top_p = Some(n.clamp(0.0, 1.0));
            }
        }
        if let Ok(n) = freq_pen_raw.trim().parse::<f64>() {
            if n.is_finite() {
                cleaned_ap.frequency_penalty = Some(n.clamp(-2.0, 2.0));
            }
        }
        if let Ok(n) = pres_pen_raw.trim().parse::<f64>() {
            if n.is_finite() {
                cleaned_ap.presence_penalty = Some(n.clamp(-2.0, 2.0));
            }
        }
        if is_provider_reasoning_effort(Some(ed.reasoning_effort.as_str())) {
            cleaned_ap.reasoning_effort = Some(ed.reasoning_effort.clone());
        }

        let resolved_style = if fixed_protocol {
            ProviderStyle::OpenAi
        } else {
            resolve_provider_style(ed.preset_id, ed.style, None)
        };
        let base_url_out = if ed.preset_id == AiProviderId::Ollama {
            let candidate = if base_url_raw.trim().is_empty() {
                preset.default_base_url
            } else {
                base_url_raw.trim()
            };
            Some(normalize_ollama_sdk_base_url(candidate))
        } else if base_url_raw.trim().is_empty() {
            None
        } else {
            Some(base_url_raw.trim().to_string())
        };

        let trimmed_name = name_raw.trim();
        let final_name = if trimmed_name.is_empty() {
            preset.name.to_string()
        } else {
            trimmed_name.to_string()
        };

        let next = ProviderConfig {
            id: existing.id.clone(),
            provider_id: existing.provider_id,
            sponsor_id: existing.sponsor_id.clone(),
            name: final_name,
            style: if fixed_protocol { None } else { ed.style },
            openai_api: if !fixed_protocol
                && resolved_style == ProviderStyle::OpenAi
                && ed.openai_api == OpenAiApiFormat::Responses
            {
                Some(OpenAiApiFormat::Responses)
            } else {
                None
            },
            icon_id: if ed.icon_id.is_empty() {
                None
            } else {
                Some(ed.icon_id.clone())
            },
            icon_data_url: if ed.icon_data_url.is_empty() {
                None
            } else {
                Some(ed.icon_data_url.clone())
            },
            api_key: None,
            base_url: base_url_out,
            default_model: if default_model_raw.trim().is_empty() {
                None
            } else {
                Some(default_model_raw.trim().to_string())
            },
            custom_headers: fixed_protocol.then(|| existing.custom_headers.clone()).flatten(),
            enabled: existing.enabled,
            skip_tls_verify: ed.tls_base.as_deref() == Some(base_url_raw.trim()),
            context_window: manual_cw,
            model_context_windows: ed.model_context_windows.clone(),
            advanced_params: if cleaned_ap.is_empty() {
                None
            } else {
                Some(cleaned_ap)
            },
        };

        ed.is_saving = true;
        Some((ed.instance, existing, next, (!fixed_protocol).then_some(parsed_headers)))
    });

    cx.notify();
    let Some((instance, before, mut next, headers)) = prepared else { return };
    let api_key = api_key_raw.trim().to_owned();
    if api_key.is_empty() && headers.as_ref().is_none_or(|rows| rows.values().all(String::is_empty)) {
        if let Some(rows) = headers {
            next.custom_headers = Some(rows);
        }
        finish_provider_save(this, window, instance, before, Some(next), cx);
        return;
    }

    // Keychain access can wait on the OS. Keep the draft open and cancellable
    // until all fields are protected, and never persist a partial result.
    let store = editor_credential_store(cx);
    let worker = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            if let Some(rows) = headers {
                next.custom_headers = Some(encrypt_provider_headers_with_store(&rows, store.as_ref()).ok()?);
            }
            if !api_key.is_empty() {
                next.api_key = Some(encrypt_secret_field_with_store(&api_key, store.as_ref()).ok()?);
            }
            Some(next)
        }).await.ok().flatten()
    });
    let task = cx.spawn_in(window, async move |this, cx| {
        let protected = worker.await.ok().flatten();
        let _ = this.update_in(cx, |view, w, cx| {
            finish_provider_save(view, w, instance, before, protected, cx);
        });
    });
    this.bg_tasks.push(task);
}

fn finish_provider_save(
    view: &mut SettingsWindowView,
    window: &mut Window,
    instance: uuid::Uuid,
    before: ProviderConfig,
    next: Option<ProviderConfig>,
    cx: &mut Context<SettingsWindowView>,
) {
    let eid = cx.entity_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let commit = with_ai_store(eid, |store| {
        let editor = store.editor.as_mut()?;
        // Cancel followed by reopening the same provider creates a new instance.
        if editor.instance != instance || !editor.is_saving {
            return None;
        }
        editor.is_saving = false;
        if !store.hydrated {
            editor.save_error = Some(messages.text("ai.toolSettings.conflict").to_owned());
            return None;
        }
        if next.is_none() {
            editor.save_error = Some(messages.text("ai.providers.headers.saveError").to_owned());
        }
        next
    });
    if let Some(mut next) = commit {
        with_opencode_go_auto_configured_model(&before, &mut next);
        let change = if with_ai_store(eid, |s| s.new_provider.is_some()) {
            ProviderChange::Add(&before, &next)
        } else {
            ProviderChange::Save(&before, &next)
        };
        if persist_provider_change(view, eid, change, cx) {
            close_provider_editor(view, window, cx);
        }
    }
    cx.notify();
}

pub(in crate::chrome::settings) fn render_ai_tab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let entity_id = cx.entity_id();
    ensure_ai_store_hydrated(view, entity_id);

    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let active_sub = view.state.ai_sub_tab;

    let labels = netcatty_ui::i18n::Messages::current(cx);
    let sub_items = vec![
        NcSegmentItem::new("providers", labels.text("ai.providers")),
        NcSegmentItem::new("agents", labels.text("ai.agents")),
        NcSegmentItem::new("tools", labels.text("ai.toolAccess.title")),
        NcSegmentItem::new("search", labels.text("ai.webSearch.title")),
        NcSegmentItem::new("safety", labels.text("ai.safety.title")),
    ];
    let selected_id = match active_sub {
        AiSubTab::Providers => "providers",
        AiSubTab::Agents => "agents",
        AiSubTab::Tools => "tools",
        AiSubTab::Search => "search",
        AiSubTab::Safety => "safety",
    };

    let body: AnyElement = match active_sub {
        AiSubTab::Providers => render_providers_subtab(view, window, cx).into_any_element(),
        AiSubTab::Agents => render_agents_subtab(view, window, cx).into_any_element(),
        AiSubTab::Tools => render_tools_subtab(view, window, cx).into_any_element(),
        AiSubTab::Search => crate::chrome::settings::web_search::render(view,cx).into_any_element(),
        AiSubTab::Safety => div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(render_safety_subtab(view, window, cx))
            .child(crate::chrome::settings::permission_grants::render_permission_grants(view, window, cx))
            .into_any_element(),
    };

    let add_modal = render_add_provider_modal(view, window, cx);
    let remove_modal = render_remove_provider_confirm_modal(view, cx);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(20.0))
        .child(
            div().flex().flex_row().child(
                NcSegmentedControl::new("settings-ai-subtabs", sub_items, selected_id, &ui)
                    .full_width(false).tabs_layout().track(tokens.muted.alpha(0.5))
                    .on_select(view_value_cb(cx, |this, id: SharedString, _, cx| {
                        this.state.ai_sub_tab = match id.as_ref() {
                            "agents" => {
                                if this.state.ai_sub_tab != AiSubTab::Agents {
                                    this.state.ai_agent_probe_generation = this
                                        .state
                                        .ai_agent_probe_generation
                                        .saturating_add(1)
                                        .max(1);
                                }
                                AiSubTab::Agents
                            }
                            "tools" => AiSubTab::Tools,
                            "search" => AiSubTab::Search,
                            "safety" => AiSubTab::Safety,
                            _ => AiSubTab::Providers,
                        };
                        cx.notify();
                    })),
            ),
        )
        .child(netcatty_ui::controls::tab_panel("settings-ai-panel").child(body))
        .when_some(add_modal, |el, m| el.child(m))
        .when_some(remove_modal, |el, m| el.child(m))
}

pub(super) fn render_providers_subtab(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let entity_id = cx.entity_id();
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);

    let (providers, active_provider_id, editing) = with_ai_store(entity_id, |store| {
        (
            store.providers.clone(),
            store.active_provider_id.clone(),
            store.editor.as_ref().and_then(|e| store.new_provider.iter().chain(&store.providers)
                .find(|p| p.id == e.provider_id).map(|p| (p.clone(), store.editor_scroll.clone()))),
        )
    });

    let mut container = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_header(&tokens, messages.text("ai.providers")))
                .child(
                    NcButton::new("ai-add-provider", &ui)
                        .track_focus(&view.select_trigger("ai-add-provider", cx))
                        .accessibility_label(messages.text("ai.providers.add"))
                        .variant(NcButtonVariant::Outline)
                        .height(px(36.)).font_size(px(14.)).icon_size(px(14.))
                        .icon(IconName::Plus)
                        .label(messages.text("ai.providers.add"))
                        .on_click(cx.listener(|_, _, window, cx| open_picker(window, cx))),
                )
                .at_setting("ai-providers", view, cx),
        );

    if providers.is_empty() {
        container = container.child(
            div()
                .w_full()
                .rounded(px(RADIUS_LG))
                .border_1()
                .border_dashed()
                .border_color(tokens.border.alpha(0.6))
                .p(px(24.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::Bot)
                        .size(px(24.0))
                        .text_color(tokens.muted_foreground),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .text_color(tokens.muted_foreground)
                        .child(messages.text("ai.providers.empty")),
                ),
        );
    } else {
        let cards: Vec<AnyElement> = providers
            .iter()
            .map(|p| {
                let is_active = p.id == active_provider_id;
                render_provider_card(view, p, is_active, cx).into_any_element()
            })
            .collect();
        container = container.child(div().w_full().flex().flex_col().gap(px(8.0)).children(cards));
    }

    container.when_some(editing, |container, (provider, scroll)| {
        let (form, actions) = render_provider_config_form(view, &provider, window, cx);
        let scope = cx.focus_handle();
        let body = div().track_focus(&scope)
            // Input's Escape action clears the mark before key-down reaches the dialog.
            .capture_action(|_: &gpui_kit::component::input::Escape, w, cx| {
                use gpui_kit::component::WindowExt as _;
                if let Some(field) = w.focused_input(cx).and_then(|f| f.as_input().cloned())
                    .filter(|field| field.read(cx).is_composing())
                {
                    field.update(cx, |input, cx| input.replace_text_in_range(None, "", w, cx));
                    cx.stop_propagation();
                }
            })
            .child(form);
        let footer = cx.focus_handle();
        let actions = actions.track_focus(&footer);
        let close = view.select_trigger("ai-provider-close", cx);
        let close_key = close.clone();
        container.child(NcDialog::new("ai-provider-editor", provider.name.clone(), &ui)
            .width(640.).scroll_within_viewport(32.).track_body_scroll(&scroll)
            .on_close(cx.listener(|v, _, w, cx| close_provider_editor(v, w, cx)))
            .confirm_keyboard(&close, cx.listener(move |v, e: &KeyDownEvent, w, cx| {
                match e.keystroke.key.as_str() {
                    "tab" => {
                        if close_key.is_focused(w) {
                            if e.keystroke.modifiers.shift {
                                v.select_trigger("ai-provider-cancel", cx).focus(w, cx);
                            } else {
                                UiInputRegistry::focus("settings.ai.provider.name", w, cx);
                            }
                        } else {
                            if e.keystroke.modifiers.shift { w.focus_prev(cx); } else { w.focus_next(cx); }
                            if !scope.contains_focused(w, cx) && !footer.contains_focused(w, cx) { close_key.focus(w, cx); }
                        }
                    }
                    "enter" | "space" if !e.is_held && (close_key.is_focused(w) || v.select_trigger("ai-provider-cancel", cx).is_focused(w)) => close_provider_editor(v, w, cx),
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
            .child(body).footer(actions))
    })
}

pub(super) fn render_provider_card(
    view: &SettingsWindowView,
    provider: &ProviderConfig,
    is_active: bool,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let has_api_key = provider.api_key.as_deref().is_some_and(|k| !k.is_empty());
    let pid_for_edit = provider.clone();
    let pid_for_toggle = provider.id.clone();
    let next_enabled = !provider.enabled;
    let pid_for_remove = provider.id.clone();
    let name_for_remove = provider.name.clone();
    let emerald = hsl(158.0, 64.0, 46.0);

    let trigger = view.select_trigger(&format!("ai-prov-edit-{}", provider.id), cx);
    div()
        .w_full()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(if is_active {
            tokens.primary.alpha(0.50)
        } else {
            tokens.border
        })
        .bg(if is_active {
            tokens.list_item_active_bg()
        } else {
            tokens.card
        })
        .px(px(14.)).py(px(9.))
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(render_provider_icon_badge(
                    provider.provider_id,
                    provider.icon_id.as_deref(),
                    provider.icon_data_url.as_deref(),
                    &provider.name,
                    32.0,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tokens.foreground)
                                        .truncate()
                                        .child(provider.name.clone()),
                                )
                                .when(is_active, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.5))
                                            .rounded(px(RADIUS_FULL))
                                            .bg(tokens.primary.alpha(0.18))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.primary)
                                            .child(messages.text("ai.providers.active")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(if has_api_key {
                                            emerald
                                        } else {
                                            tokens.muted_foreground
                                        })
                                        .child(if has_api_key {
                                            messages.text("ai.providers.apiKeyConfigured")
                                        } else {
                                            messages.text("ai.providers.noApiKey")
                                        }),
                                )
                                .when_some(
                                    provider
                                        .default_model
                                        .as_deref()
                                        .filter(|m| !m.is_empty())
                                        .map(str::to_string),
                                    |el, model| {
                                        el.child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(tokens.muted_foreground)
                                                .child("|"),
                                        )
                                        .child(
                                            div()
                                                .font_family(MONO_FONT_FAMILY)
                                                .text_size(px(11.5))
                                                .text_color(tokens.muted_foreground)
                                                .truncate()
                                                .child(model),
                                        )
                                    },
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            NcButton::new(
                                SharedString::from(format!("ai-prov-edit-{}", provider.id)),
                                &ui,
                            )
                            .track_focus(&trigger)
                            .accessibility_label(messages.text("common.edit"))
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::Pencil)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                open_provider_config_editor(this, &pid_for_edit, window, cx);
                            })),
                        )
                        .child(
                            NcButton::new(
                                SharedString::from(format!("ai-prov-rm-{}", provider.id)),
                                &ui,
                            )
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::IconXs)
                            .icon(IconName::Trash)
                            .on_click(cx.listener(move |_this, _, _, cx| {
                                let eid = cx.entity_id();
                                with_ai_store(eid, |store| {
                                    store.remove_confirm =
                                        Some((pid_for_remove.clone(), name_for_remove.clone()));
                                });
                                cx.notify();
                            })),
                        )
                        .child(render_toggle(
                            SharedString::from(format!("ai-prov-toggle-{}", provider.id)),
                            &tokens,
                            provider.enabled,
                            move |this, _, cx| {
                                let eid = cx.entity_id();
                                persist_provider_change(this, eid,
                                    ProviderChange::Toggle(&pid_for_toggle, next_enabled), cx);
                            },
                            cx,
                        )),
                ),
        )
}
