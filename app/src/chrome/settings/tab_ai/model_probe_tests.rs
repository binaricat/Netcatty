use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn exercise(
    id: AiProviderId,
    format: OpenAiApiFormat,
    responses: Vec<(u16, &'static str)>,
) -> (ProviderProbeClassification, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, data) in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            loop {
                let n = socket.read_buf(&mut request).await.unwrap();
                assert_ne!(n, 0);
                let text = std::str::from_utf8(&request).unwrap();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let size = head
                        .lines()
                        .find_map(|s| {
                            s.to_ascii_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap_or(0);
                    if body.len() >= size {
                        break;
                    }
                }
            }
            let text = String::from_utf8(request).unwrap();
            assert!(text.contains("X-Example: mock"));
            requests.push(text);
            let reply = format!(
                "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
                data.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        }
        requests
    });
    let probe = ProviderProbe {
        id,
        format,
        base,
        style: ProviderStyle::OpenAi,
        key: "synthetic".into(),
        endpoint: "/models".into(),
        model: "demo".into(),
        skip_tls: false,
        headers: BTreeMap::from([("X-Example".into(), "mock".into())]),
    };
    let proxy = HttpNetworkProxyConfig::from_wire("direct", "", "");
    let result = probe.run(&proxy).await;
    let requests = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    (result, requests)
}

#[::core::prelude::v1::test]
fn catalog_hit_or_auth_failure_never_requires_generation() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            for (status, data, expected) in [
                (200, r#"{"data":[{"id":"demo"}]}"#, ProviderProbeHealth::Ok),
                (
                    401,
                    r#"{"error":{"message":"denied"}}"#,
                    ProviderProbeHealth::Error,
                ),
                (429, "busy", ProviderProbeHealth::Error),
                (503, "unavailable", ProviderProbeHealth::Error),
            ] {
                let (r, log) = exercise(
                    AiProviderId::OpenAi,
                    OpenAiApiFormat::Chat,
                    vec![(status, data)],
                )
                .await;
                assert_eq!(r.health, expected);
                assert_eq!(r.status_code, status);
                assert!(log[0].starts_with("GET /v1/models "));
            }
        });
}

#[::core::prelude::v1::test]
fn fallback_uses_selected_format_bounded_retry_and_ollama_show() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let (r, log) = exercise(
                AiProviderId::OpenAi,
                OpenAiApiFormat::Responses,
                vec![
                    (200, r#"{"data":[{"id":"other"}]}"#),
                    (404, r#"{"error":{"message":"unknown model"}}"#),
                ],
            )
            .await;
            assert_eq!(r.health, ProviderProbeHealth::Error);
            assert_eq!(r.error.as_deref(), Some("unknown model"));
            assert!(log[1].starts_with("POST /v1/responses "));
            let (r, log) = exercise(
                AiProviderId::OpenAi,
                OpenAiApiFormat::Chat,
                vec![(405, ""), (400, "max_tokens unsupported"), (200, "{}")],
            )
            .await;
            assert_eq!(r.health, ProviderProbeHealth::Ok);
            assert!(log[1].starts_with("POST /v1/chat/completions "));
            assert!(log[1].contains("\"max_tokens\":1"));
            assert!(log[2].contains("\"max_completion_tokens\":16"));
            let (r, log) = exercise(
                AiProviderId::Ollama,
                OpenAiApiFormat::Chat,
                vec![(200, "{}"), (404, r#"{"error":"no such model"}"#)],
            )
            .await;
            assert!(log[1].starts_with("POST /api/show "));
            assert_eq!(r.error.as_deref(), Some("no such model"));
            let (r, log) = exercise(
                AiProviderId::Ollama,
                OpenAiApiFormat::Chat,
                vec![(404, ""), (405, ""), (200, "{}")],
            )
            .await;
            assert!(log[2].starts_with("POST /v1/chat/completions "));
            assert_eq!(r.health, ProviderProbeHealth::Ok);
        });
}

#[::core::prelude::v1::test]
fn probe_fingerprint_changes_with_model_and_format_and_urls_allow_unicode() {
    let fingerprint = |model, format| {
        compute_probe_fingerprint(
            "http://127.0.0.1:1",
            "",
            &BTreeMap::new(),
            ProviderStyle::OpenAi,
            false,
            None,
            model,
            format,
        )
    };
    let chat = fingerprint("a", OpenAiApiFormat::Chat);
    assert_ne!(chat, fingerprint("b", OpenAiApiFormat::Chat));
    assert_ne!(chat, fingerprint("a", OpenAiApiFormat::Responses));
    assert_eq!(
        build_provider_probe_url("https://example.test/路径é", "/é模型"),
        "https://example.test/路径é/é模型"
    );
    assert_eq!(
        build_provider_probe_url("https://example.test/v1", "/V1/models"),
        "https://example.test/v1/models"
    );
}
