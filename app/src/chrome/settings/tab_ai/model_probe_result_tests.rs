use super::*;

fn response(status: u16, body: &str) -> HttpGetResponse {
    HttpGetResponse {
        ok: (200..300).contains(&status),
        status,
        data: body.into(),
        error: None,
    }
}

#[::core::prelude::v1::test]
fn catalog_prefers_ids_counts_valid_entries_and_normalizes_only_google() {
    use ProviderStyle::*;
    let data = r#"{"data":[null,4,{"id":" "},{"id":"  a  ","name":"display"},{"id":"  ","name":"models/b"},{"id":"a"}],"models":[{"id":"other"}]}"#;
    for (style, id, found) in [
        (OpenAi, " a ", true),
        (Anthropic, "A", false),
        (OpenAi, "display", false),
        (OpenAi, "other", false),
        (Google, "b", true),
        (Google, "models/a", true),
        (Google, "models/", false),
        (OpenAi, "b", false),
    ] {
        assert_eq!(catalog_match(data, id, style), (found, Some(3)), "{id}");
    }
    assert_eq!(
        catalog_match(r#"{"models":[]}"#, "a", Google),
        (false, Some(0))
    );
    for bad in ["", "not json", "null", "[]", r#"{"models":false}"#] {
        assert_eq!(catalog_match(bad, "a", OpenAi), (false, None));
    }
}

#[::core::prelude::v1::test]
fn model_probe_detects_error_pages_and_embedded_errors_in_successes() {
    for (body, expected) in [
        ("  <!DOCTYPE HTML>", "Unexpected HTML response"),
        ("<BODY>proxy", "Unexpected HTML response"),
        (
            r#"{"error":{"type":"billing","detail":"out of   credit"}}"#,
            "out of credit",
        ),
        (r#"{"error":"  model missing "}"#, "model missing"),
    ] {
        let result = model_result(&response(200, body), 3500, Some(2));
        assert_eq!(result.health, ProviderProbeHealth::Error);
        assert_eq!(result.error.as_deref(), Some(expected));
        assert_eq!(result.model_count, Some(2));
    }
    assert!(has_embedded_error(r#"{"error":{"type":"missing"}}"#));
    for data in [r#"{"message":"normal"}"#, r#"{"error":null}"#, "<head>"] {
        assert!(!has_embedded_error(data));
    }
    let ok = response(200, r#"{"message":"normal"}"#);
    let result = model_result(&ok, 2999, Some(0));
    assert_eq!(result.health, ProviderProbeHealth::Ok);
    assert_eq!(result.model_count, None);
    assert_eq!(
        model_result(&ok, 3000, None).health,
        ProviderProbeHealth::Warn
    );
}

#[::core::prelude::v1::test]
fn model_probe_error_detail_prefers_transport_and_limits_proxy_text() {
    for (status, data, expected) in [
        (0, "", "Request failed"),
        (
            401,
            r#"{"message":{"detail":"invalid key"}}"#,
            "invalid key",
        ),
        (403, " <HTML>hidden", "HTTP 403"),
        (429, "Slow\n  down", "HTTP 429: Slow down"),
        (502, "502 gateway", "502 gateway"),
    ] {
        let result = model_result(&response(status, data), 8, None);
        assert_eq!(result.health, ProviderProbeHealth::Error);
        assert_eq!(result.error.as_deref(), Some(expected));
        assert_eq!(result.status_code, status);
        assert_eq!(result.latency_ms, 8);
    }
    let mut failed = response(400, r#"{"error":"ignored"}"#);
    failed.error = Some("🔴".repeat(81));
    assert_eq!(
        model_result(&failed, 0, None).error,
        Some(format!("{}...", "🔴".repeat(78)))
    );
}

#[::core::prelude::v1::test]
fn model_probe_retry_excludes_model_errors_and_unrelated_parameters() {
    for (body, retry) in [
        ("MAX_TOKENS not supported", true),
        ("max_tokens: use max_completion_tokens", true),
        ("invalid max_tokens: model x does not exist", false),
        ("invalid max_tokens: model 不存在 not found", false),
        ("model_not_found: unsupported max_tokens", false),
        ("invalid custom_max_tokens", false),
        ("unrecognized max_completion_tokens", false),
    ] {
        assert_eq!(unsupported_tokens(&response(400, body)), retry, "{body}");
    }
    let mut split = response(400, "max_tokens");
    split.error = Some("Unrecognized".into());
    assert!(unsupported_tokens(&split));
}
