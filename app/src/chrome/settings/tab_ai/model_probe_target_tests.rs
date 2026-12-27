#[::core::prelude::v1::test]
fn chat_retry_replaces_only_the_token_limit_and_respects_custom_headers() {
    let custom = BTreeMap::from([
        ("AUTHORIZATION".into(), "custom".into()),
        ("content-type".into(), "custom-type".into()),
    ]);
    for retry in [false, true] {
        let (url, headers, body) = model_probe_target(
            AiProviderId::OpenAi,
            ProviderStyle::OpenAi,
            OpenAiApiFormat::Chat,
            "https://opencode.ai.example/v1/",
            " model ",
            "dummy",
            &custom,
            retry,
        );
        assert_eq!(url, "https://opencode.ai.example/v1/chat/completions");
        assert_eq!(headers, custom);
        let mut expected = json!({"model":"model","messages":[{"role":"user","content":"hi"}]});
        if retry {
            expected["max_completion_tokens"] = json!(16);
        } else {
            expected["max_tokens"] = json!(1);
        }
        assert_eq!(body, expected);
    }
}

#[::core::prelude::v1::test]
fn fixed_opencode_routes_override_stale_style_and_format() {
    let probe = |model| {
        model_probe_target(
            AiProviderId::OpencodeGo,
            ProviderStyle::Google,
            OpenAiApiFormat::Responses,
            "https://example.invalid/",
            model,
            "dummy",
            &BTreeMap::new(),
            false,
        )
    };
    let (url, headers, body) = probe("grok-4.7");
    assert_eq!(url, "https://opencode.ai/inference/go/openai/v1/responses");
    assert_eq!(
        body,
        json!({"model":"grok-4.7","input":"hi","max_output_tokens":16})
    );
    assert_eq!(headers["x-opencode-session"], "netcatty-connection-probe");
    assert_eq!(headers["User-Agent"], "Netcatty-AI/1.0");
    assert_eq!(headers["Authorization"], "Bearer dummy");
    assert!(probe("other").0.ends_with("/openai/v1/chat/completions"));
    let (url, headers, body) = probe("minimax-m3");
    assert!(url.ends_with("/anthropic/v1/messages"));
    assert_eq!(headers["x-api-key"], "dummy");
    assert_eq!(headers["Authorization"], "Bearer dummy");
    assert_eq!(body["max_tokens"], 1);
    let (url, headers, body) = probe("gemini-4-argon");
    assert!(url.ends_with("/google/v1beta/models/gemini-4-argon"));
    assert_eq!(headers["x-goog-api-key"], "dummy");
    assert!(body.is_null());
}

#[::core::prelude::v1::test]
fn metadata_probes_avoid_inference() {
    for suffix in ["", "/api/", "/v1", "/V1/"] {
        let (url, headers, body) = model_probe_target(
            AiProviderId::Ollama,
            ProviderStyle::OpenAi,
            OpenAiApiFormat::Chat,
            &format!("https://example.invalid/local{suffix}"),
            "test:latest",
            "",
            &BTreeMap::new(),
            false,
        );
        assert_eq!(url, "https://example.invalid/local/api/show");
        assert_eq!(body, json!({"name":"test:latest"}));
        assert_eq!(headers.len(), 1);
        assert_eq!(headers["Content-Type"], "application/json");
    }
    let (url, headers, body) = model_probe_target(
        AiProviderId::Google,
        ProviderStyle::Google,
        OpenAiApiFormat::Chat,
        "https://example.invalid/v1beta/",
        "models/猫/a +?",
        "dummy",
        &BTreeMap::new(),
        false,
    );
    assert_eq!(
        url,
        "https://example.invalid/v1beta/models/%E7%8C%AB%2Fa%20%2B%3F"
    );
    assert_eq!(headers.len(), 1);
    assert_eq!(headers["x-goog-api-key"], "dummy");
    assert!(body.is_null());
}

#[::core::prelude::v1::test]
fn anthropic_keeps_proxy_prefix_and_official_auth() {
    for (base, expected) in [
        (
            "https://api.anthropic.com/",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://api.anthropic.com/v1",
            "https://api.anthropic.com/v1/messages",
        ),
        (
            "https://example.invalid/custom",
            "https://example.invalid/custom/messages",
        ),
        (
            "https://ark.cn-beijing.volces.com/api/plan",
            "https://ark.cn-beijing.volces.com/api/plan/v1/messages",
        ),
    ] {
        let (url, headers, body) = model_probe_target(
            AiProviderId::Anthropic,
            ProviderStyle::Anthropic,
            OpenAiApiFormat::Responses,
            base,
            "m",
            "dummy",
            &BTreeMap::new(),
            false,
        );
        assert_eq!(url, expected);
        assert_eq!(
            headers.contains_key("Authorization"),
            !base.starts_with("https://api.anthropic.com/")
        );
        assert_eq!(headers["anthropic-version"], "2023-06-01");
        assert_eq!(headers["x-api-key"], "dummy");
        assert_eq!(body["max_tokens"], 1);
    }
}
