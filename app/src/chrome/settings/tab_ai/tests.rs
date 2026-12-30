use super::*;
use std::prelude::v1::test;
use netcatty_domain::storage::MemorySecretStore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[cfg(windows)]
#[test]
fn windows_provider_uses_desktop_fields_in_both_directions() {
    use netcatty_domain::FileVaultStore;
    use std::fs;

    // Profile resolution and the mounted desktop live for the entire process.
    const CHILD: &str = "NETCATTY_TEST_PROVIDER_ROOT";
    let Some(root) = std::env::var_os(CHILD) else {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("resources")).unwrap();
        fs::write(root.join("resources/netcatty-package"), b"").unwrap();
        fs::create_dir(root.join("data")).unwrap();
        let exe = root.join("provider-test.exe");
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let status = Command::new(exe)
            .arg("windows_provider_uses_desktop_fields_in_both_directions")
            .env(CHILD, root).env_remove("PORTABLE_EXECUTABLE_DIR")
            .status().unwrap();
        assert!(status.success());
        return;
    };
    let data = std::path::PathBuf::from(root).join("data");
    assert_eq!(netcatty_domain::profile_directory::profile_directory(), Some(data.clone()));
    FileVaultStore::connect_installed_desktop().unwrap();
    let desktop = FileVaultStore::with_dir(data).vault_secrets(std::sync::Arc::new(MemorySecretStore::default()));
    let fields = desktop.credential_fields().unwrap();
    let saved = fields.protect("first").unwrap();
    assert_eq!(decrypt_secret_field(&saved).value.as_deref(), Some("first"));
    let updated = encrypt_secret_field_with_store("second", default_credential_store().as_ref()).unwrap();
    assert!(updated.starts_with(CREDENTIAL_ENC_PREFIX));
    assert_eq!(fields.reveal(&updated).unwrap(), "second");
}

#[test]
fn advanced_params_survive_provider_reload_without_filling_blanks() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    for params in [json!({"topP":0.,"temperature":0.,"maxTokens":127,"frequencyPenalty":0.,"presencePenalty":-0.5}), json!({"topP":0.35})] {
        let provider = ProviderConfig::from_json(&json!({"id":"example","providerId":"openai","advancedParams":params})).unwrap();
        let dir = tempfile::tempdir().unwrap();
        SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
            .update_settings(|s| s.ai.providers = vec![provider.to_json()]).unwrap();
        let reopened = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let loaded = ProviderConfig::from_json(&reopened.settings().ai.providers[0]).unwrap();
        assert_eq!(loaded.advanced_params.unwrap().to_json(), params);
    }
}

struct FailingSecretStore;
impl SecretStore for FailingSecretStore {
    fn set_secret(&self, _key: &str, _secret: &str) -> Result<(), netcatty_domain::DomainError> {
        Err(netcatty_domain::DomainError::Storage("keyring unavailable".into()))
    }
    fn get_secret(&self, _key: &str) -> Result<Option<String>, netcatty_domain::DomainError> {
        Err(netcatty_domain::DomainError::Storage("keyring unavailable".into()))
    }
    fn delete_secret(&self, _key: &str) -> Result<(), netcatty_domain::DomainError> {
        Err(netcatty_domain::DomainError::Storage("keyring unavailable".into()))
    }
}

// ------------------------------------------------------------------------
// Port of `modelMetadata.test.ts` (settings-697, settings-737, settings-820)
// ------------------------------------------------------------------------
#[test]
fn parse_fetched_models_reads_common_context_window_fields() {
    let payload: Value = serde_json::from_str(
        r#"{
            "data": [
                { "id": "openrouter/model", "name": "OpenRouter Model", "context_length": 131072 },
                { "id": "vercel/model", "context_window": 262144 },
                { "id": "custom/model", "contextWindow": 65536 },
                {
                    "id": "opencode-go/deepseek-v4.1-flash",
                    "name": "DeepSeek V4.1 Flash",
                    "limit": { "context": 1000000, "output": 384000 }
                }
            ]
        }"#,
    )
    .unwrap();
    let parsed = parse_fetched_models(&payload);
    assert_eq!(
        parsed,
        vec![
            FetchedModel {
                id: "openrouter/model".into(),
                name: Some("OpenRouter Model".into()),
                context_window: Some(131072),
            },
            FetchedModel {
                id: "vercel/model".into(),
                name: None,
                context_window: Some(262144),
            },
            FetchedModel {
                id: "custom/model".into(),
                name: None,
                context_window: Some(65536),
            },
            FetchedModel {
                id: "opencode-go/deepseek-v4.1-flash".into(),
                name: Some("DeepSeek V4.1 Flash".into()),
                context_window: Some(1_000_000),
            },
        ]
    );
}

#[test]
fn merge_model_context_window_stores_valid_windows_only() {
    let m1 = merge_model_context_window(&BTreeMap::new(), "qwen", Some(262144));
    assert_eq!(m1.get("qwen"), Some(&262144));

    let mut prev = BTreeMap::new();
    prev.insert("old".to_string(), 8192);
    let m2 = merge_model_context_window(&prev, "qwen", None);
    assert_eq!(m2, prev);
}

#[test]
fn build_model_suggestions_uses_presets_before_discovery_and_merges_without_duplicates() {
    let preset = ["gpt-6.3-astra", "gpt-6.2-sol"];
    assert_eq!(build_model_suggestions(&preset, &[], false, preset[0]).len(), 2);
    assert_eq!(build_model_suggestions(&preset, &[], false, "6.2")[0].id, preset[1]);
    let before = build_model_suggestions(&["qwen3.6-plus", "qwen3.6-flash"], &[], false, "plus");
    assert_eq!(
        before,
        vec![FetchedModel {
            id: "qwen3.6-plus".into(),
            name: None,
            context_window: None,
        }]
    );

    let merged = build_model_suggestions(
        &["kimi-k2.6", "moonshot-v1-128k"],
        &[
            FetchedModel {
                id: "kimi-k2.6".into(),
                name: Some("Kimi K2.6".into()),
                context_window: Some(131072),
            },
            FetchedModel {
                id: "moonshot-v1-8k".into(),
                name: Some("Moonshot 8K".into()),
                context_window: Some(8192),
            },
        ],
        true,
        "",
    );
    let ids: Vec<&str> = merged.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["kimi-k2.6", "moonshot-v1-128k", "moonshot-v1-8k"]);
    assert_eq!(merged[0].name.as_deref(), Some("Kimi K2.6"));
}

// ------------------------------------------------------------------------
// Port of `dropdownLayout.test.ts` (settings-698, settings-706)
// ------------------------------------------------------------------------
#[test]
fn preset_model_suggestions_stay_visible_during_loading_and_on_error() {
    let loading = get_model_suggestions_presentation(2, true, None, false, true);
    assert_eq!(
        loading,
        ModelSuggestionsPresentation {
            show_suggestions: true,
            empty_state: None,
            footer_state: Some(ModelSuggestionsFooterState::Loading),
        }
    );

    let err = get_model_suggestions_presentation(
        2,
        false,
        Some("Failed to fetch models"),
        false,
        true,
    );
    assert_eq!(
        err,
        ModelSuggestionsPresentation {
            show_suggestions: true,
            empty_state: None,
            footer_state: Some(ModelSuggestionsFooterState::Error),
        }
    );
}

// ------------------------------------------------------------------------
// Port of `ModelSelector.discovery.test.tsx` (settings-699, settings-701)
// ------------------------------------------------------------------------
#[test]
fn model_discovery_failure_settles_without_retry_until_refresh_or_config_change() {
    let mut st = ModelDiscoveryState::default();
    st.sync_discovery_key("key-1".into());
    st.is_open = true;
    assert!(st.should_auto_fetch(true));

    let decode = |response| model_manifest::catalog_payload(response)
        .map(|payload| parse_fetched_models(&payload));
    let req0 = st.begin_fetch(false);
    assert!(st.is_loading);
    assert!(!st.should_auto_fetch(true));

    // 404 failure settles error and MUST NOT re-trigger auto-fetch on reopen
    st.apply_fetch_result(
        &req0,
        decode(HttpGetResponse {
            ok: false,
            status: 404,
            data: r#"{"error":"no route"}"#.into(),
            error: Some("HTTP 404".into()),
        }),
    );
    assert!(!st.is_loading);
    assert!(st.error.as_deref().unwrap().contains("HTTP 404"));
    assert!(!st.should_auto_fetch(true));
    st.is_open = false;
    st.is_open = true;
    assert!(!st.should_auto_fetch(true));

    // Explicit refresh retries once
    let req1 = st.begin_fetch(true);
    st.apply_fetch_result(
        &req1,
        decode(HttpGetResponse {
            ok: true,
            status: 200,
            data: "{not json".into(),
            error: None,
        }),
    );
    assert!(st.error.as_deref().unwrap().contains("Failed to parse response"));
    assert!(!st.should_auto_fetch(true));

    // Changing config clears settled error & permits 1 fresh discovery
    assert!(st.sync_discovery_key("key-2".into()));
    assert!(st.error.is_none());
    assert!(st.should_auto_fetch(true));

    // Stale response from key-1 is dropped after switching to key-2
    let req2 = st.begin_fetch(false);
    st.apply_fetch_result(
        &req2,
        decode(HttpGetResponse {
            ok: true,
            status: 200,
            data: r#"{"data":[{"id":"current-model"}]}"#.into(),
            error: None,
        }),
    );
    assert!(!st.apply_fetch_result(
        &req0,
        decode(HttpGetResponse {
            ok: false,
            status: 404,
            data: String::new(),
            error: Some("stale 404".into()),
        }),
    ));
    assert!(st.error.is_none());
    assert_eq!(st.models.len(), 1);
    assert_eq!(st.models[0].id, "current-model");

    // Cached across close/reopen without re-fetching
    st.is_open = false;
    st.is_open = true;
    assert!(!st.should_auto_fetch(true));
}

#[test]
fn model_list_keyboard_moves_across_non_models_endpoints() {
    assert_eq!(resolve_models_discovery_endpoint(ProviderStyle::Anthropic, None), Some("/v1/models"));
    assert_eq!(resolve_models_discovery_endpoint(ProviderStyle::Google, Some("/v1beta/models")), Some("/v1beta/models"));
    assert_eq!(resolve_models_discovery_endpoint(ProviderStyle::OpenAi, None), Some("/models"));
    let mut state = ModelDiscoveryState::default();
    state.models = vec![
        FetchedModel { id: "a".into(), name: None, context_window: None },
        FetchedModel { id: "b".into(), name: None, context_window: Some(8) },
    ];
    state.is_open = true;
    state.move_highlight(1, 2);
    assert_eq!(state.highlight, 1);
    state.move_highlight(5, 2);
    assert_eq!(state.highlight, 1);
    let models = state.models.clone();
    let chosen = state.take_highlighted(&models).unwrap();
    assert_eq!(chosen.id, "b");
    assert!(!state.is_open);
    state.is_open = true;
    assert!(state.close_from_escape());
    assert!(!state.is_open);
}

#[test]
fn tls_exception_requires_the_selected_custom_provider() {
    let mut p = ProviderConfig::from_preset("private".into(), AiProviderId::OpenAi);
    p.base_url = Some("https://localhost:8443/private".into());
    assert_eq!(p.tls_exception_base(), None);
    p.skip_tls_verify = true;
    let saved = ProviderConfig::from_json(&p.to_json()).unwrap();
    assert_eq!(saved.tls_exception_base(), p.base_url);
    let mut other = ProviderConfig::from_preset("other".into(), AiProviderId::OpenAi);
    other.base_url = p.base_url.clone();
    assert_eq!(other.tls_exception_base(), None);
    for base in ["", "http://localhost:8443", "https://api.openai.com:443/alternate", "https://api.anthropic.com/v1", "https://ollama.com/v1"] {
        p.base_url = Some(base.into());
        assert_eq!(p.tls_exception_base(), None, "{base}");
    }
    p.provider_id = AiProviderId::OpencodeGo;
    p.base_url = Some("https://localhost:8443".into());
    assert_eq!(p.tls_exception_base(), None);
}

#[test]
fn keyboard_selects_the_filtered_suggestion_not_the_raw_fetch_row() {
    let mut editor = ProviderEditorSession {
        instance: uuid::Uuid::new_v4(), fetch_ticket: 0, key_unread: false,
        provider_id: "p".into(),
        preset_id: AiProviderId::OpenAi,
        sponsor_id: None,
        style: None,
        openai_api: OpenAiApiFormat::Chat,
        icon_id: String::new(),
        icon_data_url: String::new(),
        tls_base: None,
        model_context_windows: BTreeMap::new(),
        reasoning_effort: String::new(),
        header_rows: Vec::new(),
        headers_loading: false,
        headers_load_error: false,
        headers_source_version: 0,
        api_key_source_version: 0,
        is_decrypting: false,
        is_saving: false,
        save_error: None,
        context_window_error: None,
        icon_error: None,
        show_icon_picker: false,
        show_advanced: false,
        is_testing: false,
        probe_request_id: 0,
        probe_fingerprint: String::new(),
        probe_result: None,
        metadata_source_key: String::new(),
        discovery: ModelDiscoveryState {
            has_fetched: true,
            models: vec![
                FetchedModel { id: "other-model".into(), name: None, context_window: None },
                FetchedModel { id: "kimi-k2".into(), name: Some("Kimi".into()), context_window: Some(8) },
            ],
            is_open: true,
            ..ModelDiscoveryState::default()
        },
    };
    assert_eq!(model_selector_key_action(&mut editor, "enter", "kimi").as_deref(), Some("kimi-k2"));
    assert!(!editor.discovery.is_open);
    assert_eq!(editor.model_context_windows.get("kimi-k2"), Some(&8));
}

// ------------------------------------------------------------------------
// Port of `ProviderConfigForm.headers.test.tsx` + `providerHeaderCredentials.ts`
// (settings-732, settings-735, settings-748)
// ------------------------------------------------------------------------
#[test]
fn provider_headers_validation_encryption_decryption_and_no_plaintext_fallback() {
    let store = MemorySecretStore::default();
    let rows = vec![HeaderRow {
        name: "X-Tenant".into(),
        value: "tenant-secret".into(),
    }];
    let parsed = parse_provider_header_rows(&rows).expect("valid header");
    assert_eq!(parsed.get("X-Tenant").map(String::as_str), Some("tenant-secret"));

    let encrypted = encrypt_provider_headers_with_store(&parsed, &store).expect("encrypt");
    let sealed = encrypted.get("X-Tenant").unwrap();
    assert!(sealed.starts_with(CREDENTIAL_ENC_PREFIX));
    assert_ne!(sealed, "tenant-secret");

    let decrypted = decrypt_provider_headers_with_store(&encrypted, &store).expect("decrypt");
    assert_eq!(
        decrypted.get("X-Tenant").map(String::as_str),
        Some("tenant-secret")
    );

    // Removing all rows persists empty map `{}`
    let empty = parse_provider_header_rows(&[]).expect("empty ok");
    assert!(empty.is_empty());
    assert!(encrypt_provider_headers_with_store(&empty, &store)
        .unwrap()
        .is_empty());

    // Refuses plaintext fallback when secure storage is unavailable
    let err = encrypt_provider_headers_with_store(&parsed, &FailingSecretStore)
        .expect_err("must refuse plaintext fallback");
    assert!(err.contains("unavailable"));

    // Rejects forbidden headers, duplicates (case-insensitive), and invalid chars
    assert!(parse_provider_header_rows(&[HeaderRow {
        name: "Content-Length".into(),
        value: "123".into(),
    }])
    .is_err());
    assert!(parse_provider_header_rows(&[HeaderRow {
        name: "Transfer-Encoding".into(),
        value: "chunked".into(),
    }])
    .is_err());
    assert!(parse_provider_header_rows(&[
        HeaderRow {
            name: "X-Foo".into(),
            value: "1".into(),
        },
        HeaderRow {
            name: "x-foo".into(),
            value: "2".into(),
        },
    ])
    .is_err());
    assert!(parse_provider_header_rows(&[HeaderRow {
        name: "Bad Header".into(),
        value: "1".into(),
    }])
    .is_err());
    assert!(parse_provider_header_rows(&[HeaderRow {
        name: "X-Line".into(),
        value: "bad\r\nvalue".into(),
    }])
    .is_err());
}

// ------------------------------------------------------------------------
// 16-Provider Catalog, Mutual Exclusion, OpenCode Go, Ollama URL, Probe
// (settings-637, 639, 683, 730, 741)
// ------------------------------------------------------------------------
#[test]
fn provider_catalog_has_all_16_presets_search_grouping_and_counts() {
    assert_eq!(AiProviderId::ALL.len(), 16);

    let all_counts = count_provider_catalog_by_tab(&filter_provider_catalog("", netcatty_ui::i18n::Messages::for_locale("en")));
    assert_eq!(all_counts[&ProviderPickerTab::All], 16);
    assert_eq!(all_counts[&ProviderPickerTab::Sponsor], 3);
    assert_eq!(all_counts[&ProviderPickerTab::Official], 3);
    assert_eq!(all_counts[&ProviderPickerTab::Gateway], 2);
    assert_eq!(all_counts[&ProviderPickerTab::Cn], 6);
    assert_eq!(all_counts[&ProviderPickerTab::LocalCustom], 2);

    // Multi-token search across aliases & domain
    let hits = filter_provider_catalog("moonshot k2", netcatty_ui::i18n::Messages::for_locale("en"));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].provider_id, AiProviderId::Kimi);

    let sections = group_provider_catalog(&filter_provider_catalog("", netcatty_ui::i18n::Messages::for_locale("en")));
    let order: Vec<ProviderCatalogCategory> = sections.iter().map(|s| s.category).collect();
    assert_eq!(order, PROVIDER_CATALOG_CATEGORY_ORDER);
}

#[test]
fn mutually_exclusive_provider_toggle_updates_active_ids() {
    let mut p1 = ProviderConfig::from_preset("p1".into(), AiProviderId::OpenAi);
    p1.default_model = Some("gpt-4.1".into());
    let mut p2 = ProviderConfig::from_preset("p2".into(), AiProviderId::Anthropic);
    p2.default_model = Some("claude-sonnet-4-6".into());
    assert!(!p1.enabled);
    assert!(!p2.enabled);

    let mut list = vec![p1, p2];
    let mut active_pid = String::new();
    let mut active_mid = String::new();

    toggle_provider_enabled_mutually_exclusive(
        &mut list,
        &mut active_pid,
        &mut active_mid,
        "p1",
        true,
    );
    assert!(list[0].enabled && !list[1].enabled);
    assert_eq!(active_pid, "p1");
    assert_eq!(active_mid, "gpt-4.1");

    // Enabling p2 disables p1
    toggle_provider_enabled_mutually_exclusive(
        &mut list,
        &mut active_pid,
        &mut active_mid,
        "p2",
        true,
    );
    assert!(!list[0].enabled && list[1].enabled);
    assert_eq!(active_pid, "p2");
    assert_eq!(active_mid, "claude-sonnet-4-6");

    // Disabling active p2 clears activeProviderId and activeModelId
    toggle_provider_enabled_mutually_exclusive(
        &mut list,
        &mut active_pid,
        &mut active_mid,
        "p2",
        false,
    );
    assert!(!list[1].enabled);
    assert!(active_pid.is_empty());
    assert!(active_mid.is_empty());
}

#[test]
fn probe_url_headers_classification_and_ollama_opencode_rules() {
    // Dedup /v1 for Anthropic-compat
    assert_eq!(
        build_provider_probe_url("https://relay.example.com/v1", "/v1/models"),
        "https://relay.example.com/v1/models"
    );
    assert_eq!(
        build_provider_probe_url("https://api.anthropic.com", "/v1/models"),
        "https://api.anthropic.com/v1/models"
    );
    assert_eq!(
        normalize_ollama_sdk_base_url("https://ollama.com"),
        "https://ollama.com/v1"
    );
    assert_eq!(
        normalize_ollama_sdk_base_url("https://ollama.com/api"),
        "https://ollama.com/v1"
    );

    // Auth header dialects + custom header override
    let custom = BTreeMap::from([("authorization".to_string(), "Custom tok".to_string())]);
    let anth_official = build_model_discovery_headers(
        ProviderStyle::Anthropic,
        Some("sk-ant"),
        &BTreeMap::new(),
        Some("https://api.anthropic.com"),
    );
    assert_eq!(anth_official.get("x-api-key").map(String::as_str), Some("sk-ant"));
    assert!(!anth_official.contains_key("Authorization"));

    let anth_custom = build_model_discovery_headers(
        ProviderStyle::Anthropic,
        Some("sk-ant"),
        &BTreeMap::new(),
        Some("https://relay.example.com/v1"),
    );
    assert_eq!(
        anth_custom.get("Authorization").map(String::as_str),
        Some("Bearer sk-ant")
    );

    let overridden = build_model_discovery_headers(
        ProviderStyle::OpenAi,
        Some("sk-1"),
        &custom,
        Some("https://api.openai.com/v1"),
    );
    assert!(!overridden.contains_key("Authorization"));
    assert_eq!(
        overridden.get("authorization").map(String::as_str),
        Some("Custom tok")
    );

    // Ollama exempt from API key requirement
    assert!(validate_provider_probe_inputs("http://localhost:11434/v1", "", AiProviderId::Ollama).is_ok());
    assert_eq!(
        validate_provider_probe_inputs("https://api.openai.com/v1", "", AiProviderId::OpenAi),
        Err(ProviderProbeInputIssue::MissingApiKey)
    );

    // Probe classification: ok, warn (404/empty/slow), error
    let ok = classify_provider_probe_response(
        true,
        200,
        120,
        Some(r#"{"data":[{"id":"gpt-4.1"}]}"#),
        None,
        Some(3000),
    );
    assert_eq!(ok.health, ProviderProbeHealth::Ok);
    assert_eq!(ok.model_count, Some(1));

    let warn_404 = classify_provider_probe_response(false, 404, 80, Some("{}"), None, None);
    assert_eq!(warn_404.health, ProviderProbeHealth::Warn);

    let warn_slow = classify_provider_probe_response(
        true,
        200,
        3500,
        Some(r#"{"data":[{"id":"m1"}]}"#),
        None,
        Some(3000),
    );
    assert_eq!(warn_slow.health, ProviderProbeHealth::Warn);

    let err_401 = classify_provider_probe_response(false, 401, 50, None, None, None);
    assert_eq!(err_401.health, ProviderProbeHealth::Error);

    // OpenCode Go auto-model and auto-activate
    let existing = ProviderConfig::from_preset("og-1".into(), AiProviderId::OpencodeGo);
    let mut updated = existing.clone();
    updated.api_key = Some("enc:v1:abc".into());
    with_opencode_go_auto_configured_model(&existing, &mut updated);
    assert_eq!(updated.default_model.as_deref(), Some(OPENCODE_GO_DEFAULT_MODEL));
    assert!(should_auto_activate_opencode_go(&existing, false, true));
    assert!(!should_auto_activate_opencode_go(&existing, true, true));
}

#[test]
fn live_loopback_http_model_discovery_and_probe_end_to_end() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let req = String::from_utf8_lossy(&buf);
                assert!(req.contains("GET /v1/models "));
                assert!(req.contains("Authorization: Bearer test-token-123"));
                let body = r#"{"data":[{"id":"gpt-4.1","context_window":1047576}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let url = build_provider_probe_url(&format!("http://{addr}/v1"), "/models");
        let headers = build_model_discovery_headers(
            ProviderStyle::OpenAi,
            Some("test-token-123"),
            &BTreeMap::new(),
            None,
        );
        let resp = http_get_with_headers(url, headers, false).await;
        assert!(resp.ok, "unexpected error: {:?}", resp.error);
        assert_eq!(resp.status, 200);
        let models = parse_fetched_models(&serde_json::from_str::<Value>(&resp.data).unwrap());
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-4.1");
        assert_eq!(models[0].context_window, Some(1_047_576));
    });
}

#[test]
fn catalog_presets_and_discovered_limits_match_electron() {
    for (id, host, first) in [
        ("zhenapi", "api.zhenapi.ai", "gpt-6.2-sol"),
        ("marucode", "api.muteki.site", "gpt-6.3-astra"),
    ] {
        let pid = AiProviderId::from_wire(id);
        assert_eq!(pid.as_str(), id);
        let preset = provider_preset(pid);
        assert_eq!(preset.default_base_url, format!("https://{host}/v1"));
        assert_eq!(preset.default_models[0], first);
        assert_eq!(preset.models_endpoint, Some("/models"));
        assert!(find_builtin_provider_icon(id).is_some());
        assert_eq!(filter_provider_catalog(host, netcatty_ui::i18n::Messages::for_locale("en"))[0].provider_id, pid);
    }
    let rows = parse_fetched_models(&json!({"models":[
        {"id":"  ", "slug":" codex ", "display_name":"Codex", "max_context_window":272000},
        {"id":"claude-demo","type":"model","max_input_tokens":"500000","maxContextWindow":600000},
        {"id":"non-claude","context_length":1.5,"max_input_tokens":512,"max_tokens":42},
        {"slug":"test","context_window":0,"limit":{"context":64000},"maxContextWindow":100000},
    ]}));
    assert_eq!(rows[0].id, "codex");
    assert_eq!(rows[0].name.as_deref(), Some("Codex"));
    assert_eq!(rows.iter().map(|r|r.context_window).collect::<Vec<_>>(),
        [Some(272000), Some(500000), None, Some(64000)]);
}

#[test]
fn proxy_routes_catalog_and_release_requests_and_bypasses_local_targets() {
    use netcatty_transport::http_proxy::HttpNetworkProxyConfig;
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = origin.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}/models");
        let mut config = HttpNetworkProxyConfig::from_wire("custom", format!("http://{}", proxy.local_addr().unwrap()), "<local>");
        let serve = |listener: TcpListener, count| tokio::spawn(async move {
            let mut lines = Vec::new();
            for _ in 0..count {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let n = socket.read(&mut buf).await.unwrap();
                lines.push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap().to_owned());
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
            }
            lines
        });
        let proxied = serve(proxy, 1);
        let bypassed = serve(origin, 3);
        for (target,rule) in [(url.clone(),"<-loopback>"), (url.clone(),"<-loopback>;example.test;127.0.0.1"),
                              (format!("http://localhost:{port}/models"),"<local>"),(url.clone(),"direct")] {
            config.bypass = rule.into();
            if rule == "direct" { config.mode = netcatty_transport::http_proxy::HttpNetworkProxyMode::Direct; }
            let response = get_with_proxy(target, BTreeMap::new(), false, &config).await;
            assert!(response.ok, "{:?}", response.error);
        }
        assert_eq!(proxied.await.unwrap(), [format!("GET {url} HTTP/1.1")]);
        assert_eq!(bypassed.await.unwrap(), ["GET /models HTTP/1.1"; 3]);
    });
}

#[test]
fn add_toggle_and_stale_save_preserve_current_provider_records() {
    use super::provider_changes::apply_change;
    let mut ai = netcatty_domain::models::settings::AiSettings::default();
    let first = ProviderConfig::from_preset("one".into(), AiProviderId::OpenAi);
    let mut second = ProviderConfig::from_preset("two".into(), AiProviderId::Ollama);
    second.default_model = Some("demo".into());
    let mut raw = first.to_json();
    raw["enabled"] = json!(true);
    raw["newField"] = json!({"future":true});
    ai.providers.push(raw.clone());
    ai.active_provider_id = Some(first.id.clone());
    assert!(apply_change(&mut ai, ProviderChange::Add(&second, &second)));
    assert_eq!(ai.providers[0],raw);
    assert!(!apply_change(&mut ai, ProviderChange::Add(&second, &second)));
    assert!(apply_change(&mut ai, ProviderChange::Toggle("two",true)));
    raw["enabled"] = json!(false);
    assert_eq!(ai.providers[0],raw);
    assert_eq!(ai.active_model_id.as_deref(),Some("demo"));
    assert_eq!(ai.active_provider_id.as_deref(),Some("two"));
    ai.providers[0]["name"] = json!("another edit");
    let snapshot = ai.clone();
    assert!(!apply_change(&mut ai, ProviderChange::Save(&first,&first)));
    assert_eq!(ai,snapshot);
}
