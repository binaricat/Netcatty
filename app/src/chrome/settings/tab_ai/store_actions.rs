use super::*;

#[derive(Debug, Clone)]
pub struct ProbeBannerState {
    pub health: ProviderProbeHealth,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ProviderEditorSession {
    pub instance: uuid::Uuid,
    pub fetch_ticket: u64,
    pub key_unread: bool,
    pub provider_id: String,
    pub preset_id: AiProviderId,
    pub sponsor_id: Option<String>,
    pub style: Option<ProviderStyle>,
    pub openai_api: OpenAiApiFormat,
    pub icon_id: String,
    pub icon_data_url: String,
    pub skip_tls_verify: bool,
    pub model_context_windows: BTreeMap<String, u64>,
    pub reasoning_effort: String,
    pub header_rows: Vec<HeaderRow>,
    pub headers_loading: bool,
    pub headers_load_error: bool,
    pub headers_source_version: u64,
    pub api_key_source_version: u64,
    pub is_decrypting: bool,
    pub is_saving: bool,
    pub save_error: Option<String>,
    pub context_window_error: Option<String>,
    pub icon_error: Option<String>,
    pub show_icon_picker: bool,
    pub show_advanced: bool,
    pub is_testing: bool,
    pub probe_request_id: u64,
    pub probe_fingerprint: String,
    pub probe_result: Option<ProbeBannerState>,
    pub metadata_source_key: String,
    pub discovery: ModelDiscoveryState,
}

#[derive(Debug, Clone)]
pub(super) struct AiTabStore {
    pub(super) hydrated: bool,
    pub(super) providers: Vec<ProviderConfig>,
    pub(super) active_provider_id: String,
    pub(super) active_model_id: String,
    pub(super) add_modal_open: bool,
    pub(super) add_modal_tab: ProviderPickerTab,
    pub(super) remove_confirm: Option<(String, String)>,
    pub(super) editor: Option<ProviderEditorSession>,
}

impl Default for AiTabStore {
    fn default() -> Self {
        Self {
            hydrated: false,
            providers: Vec::new(),
            active_provider_id: String::new(),
            active_model_id: String::new(),
            add_modal_open: false,
            add_modal_tab: ProviderPickerTab::All,
            remove_confirm: None,
            editor: None,
        }
    }
}

thread_local! {
    static AI_TAB_STORES: RefCell<HashMap<EntityId, AiTabStore>> = RefCell::new(HashMap::new());
}

/// Bind provider drafts to the settings view. A deferred input callback must
/// never recreate a store (or keep provider secrets alive) after close.
pub(in crate::chrome::settings) fn attach_provider_store(
    cx: &mut Context<SettingsWindowView>,
) -> Subscription {
    let id = cx.entity_id();
    AI_TAB_STORES.with_borrow_mut(|stores| {
        stores.insert(id, AiTabStore::default());
    });
    cx.on_release(move |_, _| {
        AI_TAB_STORES.with_borrow_mut(|stores| {
            stores.remove(&id);
        });
    })
}

pub(super) fn with_ai_store<R>(entity_id: EntityId, f: impl FnOnce(&mut AiTabStore) -> R) -> R {
    AI_TAB_STORES.with_borrow_mut(|stores| match stores.get_mut(&entity_id) {
        Some(store) => f(store),
        None => f(&mut AiTabStore::default()),
    })
}

/// The provider editor, cloud sync and chat panel use the same complete records.
pub fn stored_provider_configs(ai: &netcatty_domain::models::settings::AiSettings) -> &[Value] {
    &ai.providers
}

pub(in crate::chrome::settings) fn invalidate_providers(entity_id: EntityId) {
    with_ai_store(entity_id, |store| {
        store.hydrated = false;
        store.remove_confirm = None;
    });
}

pub(super) fn ensure_ai_store_hydrated(view: &SettingsWindowView, entity_id: EntityId) {
    with_ai_store(entity_id, |store| {
        if store.hydrated || store.editor.is_some() {
            return;
        }
        store.hydrated = true;
        if let Some(sr) = view.settings_runtime.as_ref() {
            let ai = &sr.settings().ai;
            store.active_provider_id = ai.active_provider_id.clone().unwrap_or_default();
            store.active_model_id = ai.active_model_id.clone().unwrap_or_default();
            let raw_list = stored_provider_configs(ai);
            store.providers = raw_list
                .iter()
                .filter_map(ProviderConfig::from_json)
                .collect();
        } else {
            store.providers = view
                .state
                .ai_providers
                .iter()
                .map(|lp| {
                    let pid = AiProviderId::from_wire(&lp.provider_type);
                    ProviderConfig {
                        id: lp.id.clone(),
                        provider_id: pid,
                        sponsor_id: None,
                        name: lp.name.clone(),
                        style: None,
                        openai_api: None,
                        icon_id: None,
                        icon_data_url: None,
                        api_key: if lp.api_key.is_empty() {
                            None
                        } else {
                            Some(lp.api_key.clone())
                        },
                        base_url: if lp.base_url.is_empty() {
                            None
                        } else {
                            Some(lp.base_url.clone())
                        },
                        default_model: if lp.model.is_empty() {
                            None
                        } else {
                            Some(lp.model.clone())
                        },
                        custom_headers: None,
                        enabled: lp.enabled,
                        skip_tls_verify: false,
                        context_window: None,
                        model_context_windows: BTreeMap::new(),
                        advanced_params: None,
                    }
                })
                .collect();
        }
    });
}

/// Window-level outside-click popover dismissal hook.
pub(in crate::chrome::settings) fn close_popovers(
    this: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> bool {
    let entity_id = cx.entity_id();
    let changed = with_ai_store(entity_id, |store| {
        let mut c = false;
        if let Some(ed) = store.editor.as_mut() {
            if ed.discovery.is_open {
                ed.discovery.is_open = false;
                c = true;
            }
            if ed.show_icon_picker {
                ed.show_icon_picker = false;
                c = true;
            }
        }
        c
    });
    if changed {
        let _ = this;
    }
    changed
}

pub(super) fn open_external_https_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).spawn();
    }
}

pub(in crate::chrome::settings) fn schedule_agent_probes(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let targets: Vec<_> = AGENT_CARD_ORDER.iter().filter_map(|key| {
        let agent = view.state.ai_external_agents.iter().find(|a| a.managed_key() == *key)?;
        (agent.probe_request == 0 || agent.detected_status == "Not found").then(|| {
            (agent.id.clone(), agent.custom_path().to_owned(), agent_probe_delay_ms(key))
        })
    }).collect();
    for (id, path, delay) in targets {
        probe_agent_command(view, &id, path, delay, cx);
    }
}

pub(super) fn cli_status_found(status: &str) -> bool {
    status.starts_with("Detected") || status.starts_with("Found")
}

pub(super) fn model_selector_key_action(editor: &mut ProviderEditorSession, key: &str, query: &str) -> Option<String> {
    let defaults = sponsors::models(editor.preset_id, editor.sponsor_id.as_deref());
    let suggestions = build_model_suggestions(
        &defaults.iter().map(String::as_str).collect::<Vec<_>>(),
        &editor.discovery.models,
        editor.discovery.has_fetched,
        query,
    );
    let shown: Vec<FetchedModel> = suggestions.into_iter().take(100).collect();
    let count = shown.len();
    match key {
        "up" => {
            editor.discovery.move_highlight(-1, count);
            None
        }
        "down" => {
            editor.discovery.move_highlight(1, count);
            None
        }
        "escape" => {
            editor.discovery.close_from_escape();
            None
        }
        "enter" => {
            let model = shown.get(editor.discovery.highlight)?.clone();
            editor.model_context_windows = merge_model_context_window(
                &editor.model_context_windows,
                &model.id,
                model.context_window,
            );
            editor.discovery.is_open = false;
            Some(model.id)
        }
        _ => None,
    }
}


pub(super) fn compute_metadata_source_key(
    preset_id: AiProviderId,
    base_url: &str,
    api_key_ver: u64,
    headers_ver: u64,
    resolved_style: ProviderStyle,
    skip_tls_verify: bool,
) -> String {
    let preset = provider_preset(preset_id);
    let effective_base = if base_url.is_empty() {
        preset.default_base_url
    } else {
        base_url
    };
    json!({
        "providerId": preset_id.as_str(),
        "baseURL": effective_base,
        "modelsEndpoint": preset.models_endpoint.unwrap_or(""),
        "apiKeySourceVersion": api_key_ver,
        "headersSourceVersion": headers_ver,
        "style": resolved_style.as_str(),
        "skipTLSVerify": skip_tls_verify,
    })
    .to_string()
}

pub(super) fn compute_probe_fingerprint(
    base_url: &str,
    api_key: &str,
    custom_headers: &BTreeMap<String, String>,
    resolved_style: ProviderStyle,
    skip_tls_verify: bool,
    preset_models_endpoint: Option<&str>,
    model: &str,
    format: OpenAiApiFormat,
) -> String {
    json!({
        "modelId": model,
        "openaiApi": format.as_str(),
        "baseURL": base_url,
        "apiKey": api_key,
        "customHeaders": custom_headers,
        "style": resolved_style.as_str(),
        "skipTLSVerify": skip_tls_verify,
        "modelsEndpoint": preset_models_endpoint.unwrap_or(""),
    })
    .to_string()
}

pub(super) fn compute_discovery_key(
    base_url: &str,
    effective_endpoint: Option<&str>,
    api_key: Option<&str>,
    custom_headers: Option<&BTreeMap<String, String>>,
    resolved_style: ProviderStyle,
    skip_tls_verify: bool,
) -> String {
    json!({
        "baseURL": base_url,
        "effectiveModelsEndpoint": effective_endpoint.unwrap_or(""),
        "apiKey": api_key.unwrap_or(""),
        "customHeaders": custom_headers,
        "resolvedStyle": resolved_style.as_str(),
        "skipTLSVerify": skip_tls_verify,
    })
    .to_string()
}

pub(super) fn open_provider_config_editor(
    this: &mut SettingsWindowView,
    provider: &ProviderConfig,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
        let input_owner = window.window_handle().window_id();
    let entity_id = cx.entity_id();
    UiInputRegistry::remove_prefix(input_owner, "settings.ai.provider.", &mut *cx);

    let messages = netcatty_ui::i18n::Messages::current(cx);
    let instance = uuid::Uuid::new_v4();
    let preset = provider_preset(provider.provider_id);
    let base_url_init = provider
        .base_url
        .as_deref()
        .unwrap_or(preset.default_base_url);
    let default_model_init = provider.default_model.as_deref().unwrap_or("");
    let context_window_init = provider
        .context_window
        .map(|cw| cw.to_string())
        .unwrap_or_default();
    let ap = provider.advanced_params.clone().unwrap_or_default();

    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.name",
        &provider.name,
        messages.text("ai.providers.name.placeholder"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure_masked(
        "settings.ai.provider.api_key",
        "",
        if provider.api_key.is_some() {
            messages.text("ai.providers.apiKey.decrypting")
        } else {
            messages.text("ai.providers.apiKey.placeholder")
        },
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.base_url",
        base_url_init,
        if preset.default_base_url.is_empty() {
            "https://"
        } else {
            preset.default_base_url
        },
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.default_model",
        default_model_init,
        messages.text("ai.providers.searchModel"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.context_window",
        &context_window_init,
        messages.text("ai.providers.contextWindow.placeholder"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.adv.max_tokens",
        &ap.max_tokens.map(|v| v.to_string()).unwrap_or_default(),
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.adv.temperature",
        &ap.temperature.map(|v| v.to_string()).unwrap_or_default(),
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.adv.top_p",
        &ap.top_p.map(|v| v.to_string()).unwrap_or_default(),
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.adv.frequency_penalty",
        &ap.frequency_penalty
            .map(|v| v.to_string())
            .unwrap_or_default(),
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );
    let _ = UiInputRegistry::ensure(
        "settings.ai.provider.adv.presence_penalty",
        &ap.presence_penalty
            .map(|v| v.to_string())
            .unwrap_or_default(),
        messages.text("ai.providers.advancedParams.default"),
        window,
        &mut *cx,
    );

    let resolved_style = if preset.fixed_protocol {
        ProviderStyle::OpenAi
    } else {
        resolve_provider_style(provider.provider_id, provider.style, None)
    };
    let meta_key = compute_metadata_source_key(
        provider.provider_id,
        base_url_init,
        0,
        0,
        resolved_style,
        provider.skip_tls_verify,
    );
    let probe_fp = compute_probe_fingerprint(
        base_url_init,
        "",
        &BTreeMap::new(),
        resolved_style,
        provider.skip_tls_verify,
        preset.models_endpoint,
        default_model_init,
        resolve_openai_api(provider.provider_id, provider.openai_api, provider.default_model.as_deref()),
    );

    let has_encrypted_key = provider.api_key.is_some();
    let has_stored_headers = !preset.fixed_protocol && provider
        .custom_headers
        .as_ref()
        .is_some_and(|h| !h.is_empty());

    let session = ProviderEditorSession {
        instance, fetch_ticket: 0, key_unread: false,
        provider_id: provider.id.clone(),
        preset_id: provider.provider_id,
        sponsor_id: provider.sponsor_id.clone(),
        style: provider.style,
        openai_api: resolve_openai_api(
            provider.provider_id,
            provider.openai_api,
            provider.default_model.as_deref(),
        ),
        icon_id: provider.icon_id.clone().unwrap_or_default(),
        icon_data_url: provider.icon_data_url.clone().unwrap_or_default(),
        skip_tls_verify: provider.skip_tls_verify,
        model_context_windows: provider.model_context_windows.clone(),
        reasoning_effort: ap.reasoning_effort.unwrap_or_default(),
        header_rows: Vec::new(),
        headers_loading: has_stored_headers,
        headers_load_error: false,
        headers_source_version: 0,
        api_key_source_version: 0,
        is_decrypting: has_encrypted_key,
        is_saving: false,
        save_error: None,
        context_window_error: None,
        icon_error: None,
        show_icon_picker: false,
        show_advanced: false,
        is_testing: false,
        probe_request_id: 0,
        probe_fingerprint: probe_fp,
        probe_result: None,
        metadata_source_key: meta_key,
        discovery: ModelDiscoveryState::default(),
    };

    with_ai_store(entity_id, |store| {
        store.editor = Some(session);
    });

    // Decrypt stored API key and custom headers cleanly off-thread so Keychain never stalls UI.

    let stored_key = provider.api_key.clone();
    let stored_headers = provider.custom_headers.clone().unwrap_or_default();
    if !has_encrypted_key { watch_provider_key(entity_id, instance, window, cx); }
    if has_encrypted_key || has_stored_headers {
        let store = editor_credential_store(cx);
        let bg = TokioRuntime::spawn(cx, async move {
            let dec_key = stored_key.map(|k| decrypt_secret_field_with_store(&k, store.as_ref()));
            let dec_headers = if !has_stored_headers {
                Ok(BTreeMap::new())
            } else {
                decrypt_provider_headers_with_store(&stored_headers, store.as_ref())
            };
            (dec_key, dec_headers)
        });
        let ui_task = cx.spawn_in(window, async move |this, cx| {
            let res = bg.await;
            let _ = this.update_in(cx, |_view, window, cx| {
                let eid = cx.entity_id();
                {
                    let (dec_key, dec_headers) = res.unwrap_or_else(|_| (
                        has_encrypted_key.then_some(DecryptFieldOutcome { value: None, unread: true }),
                        if has_stored_headers { Err("Header unlock failed".into()) } else { Ok(BTreeMap::new()) },
                    ));
                    let still_editing = with_ai_store(eid, |store| {
                        let Some(ed) = store.editor.as_mut() else {
                            return false;
                        };
                        if ed.instance != instance {
                            return false;
                        }
                        ed.is_decrypting = false;
                        ed.key_unread = dec_key.as_ref().is_some_and(|key| key.unread);
                        ed.headers_loading = false;
                        match dec_headers {
                            Ok(map) => {
                                ed.headers_load_error = false;
                                ed.header_rows = map
                                    .into_iter()
                                    .map(|(name, value)| HeaderRow { name, value })
                                    .collect();
                            }
                            Err(_) => {
                                ed.headers_load_error = true;
                            }
                        }
                        true
                    });
                    if still_editing {
                        if let Some(plain) = dec_key.and_then(|key| key.value) {
                            UiInputRegistry::set_value(
                                "settings.ai.provider.api_key",
                                &plain,
                                window,
                                &mut *cx,
                            );
                        }
                        if has_encrypted_key {
                            window.defer(cx, move |w, cx| watch_provider_key(eid, instance, w, cx));
                        }
                        let rows_snapshot = with_ai_store(eid, |store| {
                            store
                                .editor
                                .as_ref()
                                .map(|e| e.header_rows.clone())
                                .unwrap_or_default()
                        });
                        for (idx, row) in rows_snapshot.iter().enumerate() {
                            let _ = UiInputRegistry::ensure(
                                &format!("settings.ai.provider.hdr.{idx}.name"),
                                &row.name,
                                "X-Header",
                                window,
                                &mut *cx,
                            );
                            let _ = UiInputRegistry::ensure_masked(
                                &format!("settings.ai.provider.hdr.{idx}.value"),
                                &row.value,
                                messages.text("ai.providers.headers.value"),
                                window,
                                &mut *cx,
                            );
                        }
                        cx.notify();
                    }
                }
            });
        });
        this.bg_tasks.push(ui_task);
    }

    cx.notify();
}

// Attach after initial hydration so decrypting a saved key is not treated
// as a user edit and does not invalidate learned per-model context limits.
fn watch_provider_key(eid: EntityId, instance: uuid::Uuid, window: &mut Window, cx: &mut App) {
    if !with_ai_store(eid, |store| store.editor.as_ref().is_some_and(|e|e.instance == instance)) { return; }
    UiInputRegistry::on_input_change("settings.ai.provider.api_key", window, cx, move |_, _| {
        with_ai_store(eid, |store| {
            if let Some(editor) = store.editor.as_mut().filter(|e| e.instance == instance) {
                editor.api_key_source_version += 1;
                editor.key_unread = false;
            }
        });
    });
}

pub(super) fn read_header_rows_from_inputs(input_owner: gpui_kit::WindowId, rows: &[HeaderRow], cx: &App) -> Vec<HeaderRow> {
    rows.iter()
        .enumerate()
        .map(|(idx, row)| {
            let nkey = format!("settings.ai.provider.hdr.{idx}.name");
            let vkey = format!("settings.ai.provider.hdr.{idx}.value");
            HeaderRow {
                name: if UiInputRegistry::contains(input_owner, &nkey, cx) {
                    UiInputRegistry::value(input_owner, &nkey, cx)
                } else {
                    row.name.clone()
                },
                value: if UiInputRegistry::contains(input_owner, &vkey, cx) {
                    UiInputRegistry::value(input_owner, &vkey, cx)
                } else {
                    row.value.clone()
                },
            }
        })
        .collect()
}

pub(super) fn trigger_model_discovery_fetch(input_owner: gpui_kit::WindowId,
    this: &mut SettingsWindowView,
    explicit_refresh: bool,
    cx: &mut Context<SettingsWindowView>,
) {
    let entity_id = cx.entity_id();
    let api_key = UiInputRegistry::value(input_owner, "settings.ai.provider.api_key", &*cx);
    let raw_base_url = UiInputRegistry::value(input_owner, "settings.ai.provider.base_url", &*cx);

    let fetch_spec = with_ai_store(entity_id, |store| {
        let ed = store.editor.as_mut()?;
        let preset = provider_preset(ed.preset_id);
        let fixed_protocol = preset.fixed_protocol;
        let resolved_style = if fixed_protocol {
            ProviderStyle::OpenAi
        } else {
            resolve_provider_style(ed.preset_id, ed.style, None)
        };
        let effective_endpoint =
            resolve_models_discovery_endpoint(resolved_style, preset.models_endpoint)?;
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
        if resolved_base.is_empty() {
            return None;
        }
        let rows = read_header_rows_from_inputs(input_owner, &ed.header_rows, &*cx);
        let custom_headers = parse_provider_header_rows(&rows).ok()?;
        let headers_valid = !ed.headers_loading && !ed.headers_load_error;
        let effective_key = if headers_valid && !api_key.trim().is_empty() {
            Some(api_key.trim().to_string())
        } else {
            None
        };
        let needs_api_key = ed.preset_id != AiProviderId::Ollama;
        if needs_api_key && effective_key.is_none() {
            return None;
        }
        let dkey = compute_discovery_key(
            &resolved_base,
            Some(effective_endpoint),
            effective_key.as_deref(),
            if headers_valid {
                Some(&custom_headers)
            } else {
                None
            },
            resolved_style,
            ed.skip_tls_verify,
        );
        ed.discovery.sync_discovery_key(dkey);
        if ed.is_decrypting || ed.key_unread || !headers_valid { return None; }
        ed.fetch_ticket += 1;
        let request_key = ed.discovery.begin_fetch(explicit_refresh);
        let url = build_provider_probe_url(&resolved_base, effective_endpoint);
        let req_headers = build_model_discovery_headers(
            resolved_style,
            effective_key.as_deref(),
            &custom_headers,
            Some(&resolved_base),
        );
        Some((
            (ed.instance, ed.fetch_ticket),
            request_key,
            url,
            req_headers,
            resolved_style,
            ed.skip_tls_verify,
        ))
    });

    let Some((ticket, request_key, url, req_headers, style, skip_tls)) = fetch_spec else {
        return;
    };
    cx.notify();

    let bg = TokioRuntime::spawn(cx, async move {
        fetch_discovered_models(url, req_headers, style, skip_tls).await
    });
    let ui_task = cx.spawn(async move |this, cx| {
        let res = bg.await;
        let _ = this.update(cx, |_view, cx| {
            let eid = cx.entity_id();
            with_ai_store(eid, |store| {
                if let Some(ed) = store.editor.as_mut() {
                    if (ed.instance, ed.fetch_ticket) == ticket {
                        let mapped = res.map_err(|e| format!("Task failed: {e}")).and_then(|result| result);
                        ed.discovery.apply_fetch_result(&request_key, mapped);
                    }
                }
            });
            cx.notify();
        });
    });
    this.bg_tasks.push(ui_task);
}


#[cfg(test)]
pub(crate) fn provider_store_exists(id: EntityId) -> bool {
    AI_TAB_STORES.with_borrow(|stores| stores.contains_key(&id))
}

#[cfg(test)]
pub(crate) fn simulate_late_input(id: EntityId) {
    with_ai_store(id, |store| store.active_model_id = "late".into());
}
