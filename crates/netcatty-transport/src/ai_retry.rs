//! Retry only the provider's initial request, before any streamed content is consumed.
use crate::types::TransportError;
use reqwest::{header::HeaderMap, Client, Response, StatusCode};
use serde_json::Value;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn retryable(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 409 | 429 | 500..)
}

// The SDK uses JavaScript parseFloat, including numeric prefixes on provider headers.
fn header_number(value: &str) -> Option<f64> {
    static NUMBER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"^[+-]?(?:Infinity|(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)",
        )
        .unwrap()
    });
    NUMBER.find(value.trim_start())?.as_str().parse().ok()
}

fn retry_delay(headers: Option<&HeaderMap>, attempt: usize) -> Duration {
    let fallback = Duration::from_secs(if attempt == 0 { 2 } else { 4 });
    let Some(headers) = headers else {
        return fallback;
    };
    let header = |name| headers.get(name).and_then(|s| s.to_str().ok());
    let millis = header("retry-after-ms")
        .and_then(header_number)
        .or_else(|| {
            let value = header("retry-after")?.trim();
            if let Some(seconds) = header_number(value) {
                return Some(seconds * 1000.);
            }
            let date = chrono::DateTime::parse_from_rfc2822(value).ok()?;
            Some((date.timestamp_millis() - chrono::Utc::now().timestamp_millis()) as f64)
        });
    millis
        .filter(|ms| (0.0..60_000.0).contains(ms))
        .map(|ms| Duration::from_millis(ms as u64))
        .unwrap_or(fallback)
}

#[path = "ai_user_goal.rs"]
mod user_goal;

pub(super) fn context_text(req: &crate::AiTurnRequest) -> String {
    let mode = match req.permission_mode {
        crate::AiPermissionMode::Observer => "observer",
        crate::AiPermissionMode::Confirm => "confirm",
        crate::AiPermissionMode::Auto => "auto",
    };
    let mut text = format!("[Netcatty session context — preserved after compaction]\nPermission mode: {mode}");
    if let Some(goal) = req.user_goal.as_deref().filter(|s| !s.trim().is_empty()) {
        text.push_str("\nCurrent user goal: ");
        text.push_str(&user_goal::redacted_excerpt(goal, 1600));
    }
    text
}

/// A retry may already carry the context restored by pre-turn compaction.
pub(super) fn restore_chat_context(req: &mut crate::AiTurnRequest) {
    let text = context_text(req);
    if req.messages.first().is_some_and(|row| row.role == "user" && row.content == text) {
        return;
    }
    req.messages.insert(
        0,
        crate::types::AiMessage {
            role: "user".into(),
            content: text,
            files: Vec::new(),
            exchanges: Vec::new(),
            provider_continuation: None,
            name: None,
            tool_call_id: None,
        },
    );
}

pub(super) async fn post(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    body: &Value,
    idle_timeout: Duration,
    cancel: &CancellationToken,
    retries: usize,
    current: impl Fn() -> bool,
) -> Result<Response, TransportError> {
    #[cfg(feature = "ollama-test")]
    if let Some(gate) = super::ollama_test::GATE.get() {
        return gate.post(url, headers, body).await;
    }
    for attempt in 0..=retries {
        if cancel.is_cancelled() || !current() {
            return Err(TransportError::Cancelled);
        }
        let result = tokio::select! {
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            response = tokio::time::timeout(idle_timeout, client.post(url).headers(headers.clone()).json(body).send()) =>
                response.map_err(|_| TransportError::Timeout("AI stream idle timeout".into()))?,
        };
        let delay = match result {
            Ok(response) if attempt < retries && retryable(response.status()) => {
                retry_delay(Some(response.headers()), attempt)
            }
            Ok(response) => return Ok(response),
            Err(error)
                if attempt < retries
                    && (error.is_connect() || error.is_request() && !error.is_builder()) =>
            {
                retry_delay(None, attempt)
            }
            Err(error) => return Err(TransportError::Connect(error.to_string())),
        };
        tokio::select! {
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            _ = tokio::time::sleep(delay) => {}
        }
    }
    unreachable!("the final attempt returns its response or error")
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn honours_retry_headers_and_sdk_limit() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("0.125"));
        assert_eq!(retry_delay(Some(&headers), 0), Duration::from_millis(125));
        headers.insert("retry-after-ms", HeaderValue::from_static("9"));
        assert_eq!(retry_delay(Some(&headers), 1), Duration::from_millis(9));
        headers.insert("retry-after-ms", HeaderValue::from_static("60000"));
        assert_eq!(retry_delay(Some(&headers), 1), Duration::from_secs(4));
        headers.insert("retry-after-ms", HeaderValue::from_static("NaN"));
        assert_eq!(retry_delay(Some(&headers), 0), Duration::from_millis(125));
        headers.insert("retry-after-ms", HeaderValue::from_static("10.5ms"));
        assert_eq!(retry_delay(Some(&headers), 0), Duration::from_millis(10));
        assert!(!retryable(StatusCode::UNAUTHORIZED));
        assert!(!retryable(StatusCode::PAYLOAD_TOO_LARGE));
        assert!(retryable(StatusCode::CONFLICT));
        // HTTP-date, not only delta seconds: keep the native provider's wait.
        let date = (chrono::Utc::now() + chrono::Duration::seconds(20))
            .format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        headers.remove("retry-after-ms");
        headers.insert("retry-after", HeaderValue::from_str(&date).unwrap());
        let delay = retry_delay(Some(&headers), 0);
        assert!((Duration::from_secs(10)..=Duration::from_secs(20)).contains(&delay));
    }
    // Electron #4950 dropped the provider's real retry delay across its IPC
    // bridge. Native requests have no such bridge, but test the live HTTP
    // boundary: retrying a 429 must wait and not replay a successful stream.
    #[tokio::test]
    async fn initial_rate_limit_waits_for_provider_then_retries_once() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use tokio::time::Instant;
        crate::init_tls_crypto_provider();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let request = tokio::spawn(async move {
            post(&Client::new(), &endpoint, &HeaderMap::new(), &serde_json::json!({"stream":true}),
                Duration::from_secs(3), &CancellationToken::new(), 2, || true).await
        });
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept()).await.unwrap().unwrap();
        let mut buf = [0; 1024];
        assert!(stream.read(&mut buf).await.unwrap() > 0);
        let rate_limit = Instant::now();
        stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After-Ms: 160\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        stream.shutdown().await.unwrap();
        let (mut retry, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept()).await.unwrap().unwrap();
        assert!(rate_limit.elapsed() >= Duration::from_millis(150));
        assert!(retry.read(&mut buf).await.unwrap() > 0);
        retry.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        retry.shutdown().await.unwrap();
        let response = tokio::time::timeout(Duration::from_secs(3), request).await.unwrap().unwrap().unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(tokio::time::timeout(Duration::from_millis(200), listener.accept()).await.is_err());
    }

    #[tokio::test]
    async fn cancelling_the_backoff_prevents_a_second_http_request() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        crate::init_tls_crypto_provider();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let request = tokio::spawn(async move {
            post(
                &Client::new(),
                &endpoint,
                &HeaderMap::new(),
                &Value::Null,
                Duration::from_secs(3),
                &token,
                2,
                || true,
            )
            .await
        });
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = [0; 512];
        assert!(stream.read(&mut buf).await.unwrap() > 0);
        stream.write_all(b"HTTP/1.1 429 Busy\r\nRetry-After-Ms: 180\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        stream.shutdown().await.unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        cancel.cancel();
        assert!(matches!(
            request.await.unwrap(),
            Err(TransportError::Cancelled)
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(220), listener.accept())
                .await
                .is_err()
        );
    }
    #[tokio::test]
    async fn title_request_does_not_repeat_after_rate_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        crate::init_tls_crypto_provider();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let request = tokio::spawn(async move {
            post(&Client::new(), &endpoint, &HeaderMap::new(), &Value::Null,
                Duration::from_secs(3), &CancellationToken::new(), 0, || true).await
        });
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept()).await.unwrap().unwrap();
        let mut buf = [0; 512];
        assert!(stream.read(&mut buf).await.unwrap() > 0);
        stream.write_all(b"HTTP/1.1 429 Busy\r\nRetry-After-Ms: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        stream.shutdown().await.unwrap();
        let response = tokio::time::timeout(Duration::from_secs(2), request).await.unwrap().unwrap().unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }

}
