//! Process-wide HTTP network proxy configuration for outbound `reqwest` clients (`SSH-02`).
//!
//! Mirrors Electron `electron/bridges/httpNetworkProxyBridge.cjs` & `domain/httpNetworkProxy.ts`:
//! - `System`: use OS / environment proxy settings (reqwest default).
//! - `Direct`: call `.no_proxy()` to bypass inherited `HTTP_PROXY`/`HTTPS_PROXY` env vars.
//! - `Custom`: honor Chromium's `<local>` alongside ordinary no-proxy entries.

use std::sync::LazyLock;

use parking_lot::RwLock;

use crate::types::TransportError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HttpNetworkProxyMode {
    #[default]
    System,
    Direct,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpNetworkProxyConfig {
    pub mode: HttpNetworkProxyMode,
    pub url: String,
    pub bypass: String,
}

impl HttpNetworkProxyConfig {
    pub fn from_wire(mode: &str, url: impl Into<String>, bypass: impl Into<String>) -> Self {
        let parsed_mode = match mode.trim() {
            "direct" | "Direct connection" => HttpNetworkProxyMode::Direct,
            "custom" | "Custom proxy" => HttpNetworkProxyMode::Custom,
            _ => HttpNetworkProxyMode::System,
        };
        Self {
            mode: parsed_mode,
            url: url.into().trim().to_string(),
            bypass: bypass.into().trim().to_string(),
        }
    }
}

static GLOBAL_HTTP_PROXY: LazyLock<RwLock<HttpNetworkProxyConfig>> =
    LazyLock::new(|| RwLock::new(HttpNetworkProxyConfig::default()));

/// Update the process-wide HTTP network proxy configuration used by all outbound `reqwest` clients.
pub fn set_global_http_proxy(config: HttpNetworkProxyConfig) {
    *GLOBAL_HTTP_PROXY.write() = config;
}

/// Snapshot the current process-wide HTTP network proxy configuration.
pub fn global_http_proxy() -> HttpNetworkProxyConfig {
    GLOBAL_HTTP_PROXY.read().clone()
}

/// Apply the process-wide HTTP network proxy configuration to a `reqwest::ClientBuilder`.
pub fn apply_http_network_proxy(
    builder: reqwest::ClientBuilder,
) -> Result<reqwest::ClientBuilder, TransportError> {
    let cfg = global_http_proxy();
    apply_http_network_proxy_config(builder, &cfg)
}

/// Apply a specific [`HttpNetworkProxyConfig`] to a `reqwest::ClientBuilder`.
pub fn apply_http_network_proxy_config(
    builder: reqwest::ClientBuilder,
    config: &HttpNetworkProxyConfig,
) -> Result<reqwest::ClientBuilder, TransportError> {
    crate::init_tls_crypto_provider();
    match config.mode {
        HttpNetworkProxyMode::System => Ok(builder),
        HttpNetworkProxyMode::Direct => Ok(builder.no_proxy()),
        HttpNetworkProxyMode::Custom => {
            let trimmed_url = config.url.trim();
            if trimmed_url.is_empty() {
                // Electron keeps an unfinished custom URL in the form but uses system routing.
                return Ok(builder);
            }
            let mut proxy = reqwest::Proxy::all(trimmed_url).map_err(|e| {
                TransportError::Connect(format!("Invalid HTTP network proxy URL '{trimmed_url}': {e}"))
            })?;
            let bypass = config.bypass.trim().replace(';', ",");
            if bypass.split(',').any(|part| part.trim().eq_ignore_ascii_case("<local>")) {
                // reqwest's custom callback doesn't apply NoProxy. Use its own
                // underlying matcher for the remaining domains, IPs and CIDRs.
                // Proxy::all accepts scheme-less addresses and Unicode hosts,
                // whereas the matcher expects an absolute ASCII URI.
                let address = reqwest::Url::parse(trimmed_url).ok().filter(|u| u.has_host())
                    .map(Ok).unwrap_or_else(|| reqwest::Url::parse(&format!("http://{trimmed_url}")))
                    .map_err(|e| TransportError::Connect(e.to_string()))?;
                let matcher = hyper_util::client::proxy::matcher::Matcher::builder()
                    .all(address.as_str()).no(&bypass).build();
                proxy = reqwest::Proxy::custom(move |url| {
                    if url.domain().is_some_and(|host| !host.contains('.')) {
                        return None;
                    }
                    matcher.intercept(&url.as_str().parse().ok()?).map(|_| address.clone())
                });
            } else if !bypass.is_empty() {
                proxy = proxy.no_proxy(reqwest::NoProxy::from_string(&bypass));
            }
            Ok(builder.no_proxy().proxy(proxy))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_simple_http_server(
        body: &'static str,
        hits: Arc<AtomicUsize>,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let hits = Arc::clone(&hits);
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    hits.fetch_add(1, Ordering::SeqCst);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (port, handle)
    }

    #[tokio::test]
    async fn custom_proxy_routes_through_loopback_proxy_and_respects_bypass_rules() {
        let proxy_hits = Arc::new(AtomicUsize::new(0));
        let direct_hits = Arc::new(AtomicUsize::new(0));
        let (proxy_port, _proxy_srv) =
            spawn_simple_http_server("via-proxy", Arc::clone(&proxy_hits)).await;
        let (target_port, _target_srv) =
            spawn_simple_http_server("direct-target", Arc::clone(&direct_hits)).await;

        let cfg = HttpNetworkProxyConfig::from_wire(
            "custom",
            format!("http://127.0.0.1:{proxy_port}"),
            "127.0.0.1,localhost",
        );
        let client = apply_http_network_proxy_config(
            reqwest::Client::builder().timeout(Duration::from_secs(5)),
            &cfg,
        )
        .unwrap()
        .build()
        .unwrap();

        // 1. Non-bypassed host routes through the loopback HTTP proxy
        let proxied_body = client
            .get("http://example.invalid/check")
            .send()
            .await
            .expect("proxied request must succeed via loopback proxy")
            .text()
            .await
            .unwrap();
        assert_eq!(proxied_body, "via-proxy");
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 1);
        assert_eq!(direct_hits.load(Ordering::SeqCst), 0);

        // 2. Bypassed host (`127.0.0.1`) skips the proxy and connects directly
        let direct_body = client
            .get(format!("http://127.0.0.1:{target_port}/direct"))
            .send()
            .await
            .expect("bypassed request must connect directly")
            .text()
            .await
            .unwrap();
        assert_eq!(direct_body, "direct-target");
        assert_eq!(proxy_hits.load(Ordering::SeqCst), 1);
        assert_eq!(direct_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn empty_custom_keeps_inherited_proxy_and_local_bypasses_single_label_hosts() {
        let (proxy, _) = spawn_simple_http_server("proxy", Arc::default()).await;
        let (origin, _) = spawn_simple_http_server("origin", Arc::default()).await;
        let url = format!("http://127.0.0.1:{proxy}");
        let bare = format!("127.0.0.1:{proxy}/");
        let mixed = "<local>;example.org,127.0.0.0/8";
        for (mode, address, bypass, host, expected) in [
            ("custom", "", "<local>", "intranet", "proxy"),
            ("direct", "", "", "intranet", "origin"),
            ("custom", url.as_str(), mixed, "intranet", "origin"),
            ("custom", url.as_str(), mixed, "example.org", "origin"),
            ("custom", url.as_str(), mixed, "127.0.0.1", "origin"),
            ("custom", url.as_str(), mixed, "lab.invalid", "proxy"),
            ("custom", bare.as_str(), mixed, "lab.invalid", "proxy"),
            ("custom", url.as_str(), "example.org", "intranet", "proxy"),
        ] {
            let builder = reqwest::Client::builder()
                .resolve(host, ([127, 0, 0, 1], origin).into())
                .proxy(reqwest::Proxy::all(&url).unwrap());
            let cfg = HttpNetworkProxyConfig::from_wire(mode, address, bypass);
            let client = apply_http_network_proxy_config(builder, &cfg).unwrap().build().unwrap();
            let body = client.get(format!("http://{host}:{origin}/ping"))
                .send().await.unwrap().text().await.unwrap();
            assert_eq!(body, expected, "{host} {cfg:?}");
        }
    }

    #[tokio::test]
    async fn direct_mode_and_global_proxy_config_work_and_reject_invalid_url() {
        let direct_hits = Arc::new(AtomicUsize::new(0));
        let (target_port, _target_srv) =
            spawn_simple_http_server("direct-ok", Arc::clone(&direct_hits)).await;

        let direct_cfg = HttpNetworkProxyConfig::from_wire("Direct connection", "", "");
        assert_eq!(direct_cfg.mode, HttpNetworkProxyMode::Direct);
        let client = apply_http_network_proxy_config(
            reqwest::Client::builder().timeout(Duration::from_secs(5)),
            &direct_cfg,
        )
        .unwrap()
        .build()
        .unwrap();
        let text = client
            .get(format!("http://127.0.0.1:{target_port}/ping"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(text, "direct-ok");

        // Invalid custom proxy URL returns a clear Connect error
        let bad_cfg = HttpNetworkProxyConfig::from_wire("custom", "://not a valid url", "");
        let err = apply_http_network_proxy_config(reqwest::Client::builder(), &bad_cfg)
            .err()
            .expect("invalid proxy URL must fail");
        assert!(matches!(err, TransportError::Connect(_)));
    }
}
