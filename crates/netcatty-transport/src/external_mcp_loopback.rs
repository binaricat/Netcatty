//! Streamable HTTP External MCP server (`POST`/`DELETE /mcp`) with constant-time Bearer
//! authentication, token rotation, `Host`/`Origin`/`allowCustomBind` guards, progressive toolsets
//! (14 core + 10 deferred incl. `terminal_bulk`), fail-closed live AI privacy redaction, and
//! temporary/session idle timeouts.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use netcatty_domain::ai_privacy::AiPrivacyConfig;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub mod cli;
#[cfg(unix)]
mod discovery;
pub mod skills;
pub mod http_security;
mod http_transport;
mod public_http;
pub use public_http::HttpPreferences;
pub(crate) mod privacy;
pub mod progressive;

use http_security::{
    generate_bearer_token, resolve_effective_listen_address, DEFAULT_EXTERNAL_MCP_HTTP_HOST,
    EXTERNAL_MCP_HTTP_PATH,
};
use http_transport::{serve_http_connection, HttpServerState, McpHttpSession};
use privacy::Policy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExternalMcpMode {
    #[default]
    Temporary,
    Persistent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalMcpConfig {
    /// Listening port (`0` binds an ephemeral port; production default is `47391`).
    pub port: u16,
    pub allow_custom_bind: bool,
    pub listen_address: String,
    pub mode: ExternalMcpMode,
    /// Server auto-stop timeout in `Temporary` mode (`0` disables). Default: 30 minutes.
    pub idle_timeout_ms: u64,
    /// Per-HTTP-session idle expiry (`0` disables). Default: 15 minutes.
    pub session_idle_ms: u64,
    pub silent_sessions: bool,
}

impl Default for ExternalMcpConfig {
    fn default() -> Self {
        Self {
            port: 0,
            allow_custom_bind: false,
            listen_address: DEFAULT_EXTERNAL_MCP_HTTP_HOST.to_string(),
            mode: ExternalMcpMode::Temporary,
            idle_timeout_ms: 30 * 60 * 1000,
            session_idle_ms: 15 * 60 * 1000,
            silent_sessions: false,
        }
    }
}

/// Host-provided scoped tool dispatcher wired by `NetcattyShell` (`ReadToolBridge`).
#[async_trait]
pub trait ExternalMcpToolDispatcher: Send + Sync {
    fn supports_chat_controls(&self) -> bool { false }
    async fn call_tool(
        &self,
        mcp_session_id: &str,
        name: &str,
        arguments: Value,
    ) -> Result<Value, String>;
}

#[derive(Clone)]
pub struct ExternalMcpLoopback {
    // A stop invalidates binds in progress. Never hold this guard across await.
    lifecycle: Arc<parking_lot::Mutex<u64>>,
    #[cfg(unix)]
    registration: Arc<RwLock<Option<discovery::Registration>>>,
    addr: Arc<RwLock<Option<SocketAddr>>>,
    server_idle: Arc<RwLock<Option<Duration>>>,
    http_listener: Arc<RwLock<Option<(SocketAddr, CancellationToken)>>>,
    enabled: Arc<AtomicBool>,
    token: Arc<RwLock<Zeroizing<String>>>,
    privacy: Arc<RwLock<Arc<Policy>>>,
    session_cancel: Arc<RwLock<CancellationToken>>,
    sessions: Arc<RwLock<HashMap<String, McpHttpSession>>>,
    dispatcher: Arc<RwLock<Option<Arc<dyn ExternalMcpToolDispatcher>>>>,
    on_idle_shutdown: Arc<RwLock<Option<Arc<dyn Fn() + Send + Sync>>>>,
    last_activity: Arc<RwLock<Instant>>,
    in_flight: Arc<AtomicUsize>,
}

impl ExternalMcpLoopback {
    pub fn new() -> Self {
        Self {
            lifecycle: Default::default(),
            #[cfg(unix)]
            registration: Default::default(),
            addr: Arc::new(RwLock::new(None)),
            server_idle: Arc::new(RwLock::new(None)),
            http_listener: Arc::new(RwLock::new(None)),
            enabled: Arc::new(AtomicBool::new(false)),
            token: Arc::new(RwLock::new(Zeroizing::new(generate_bearer_token()))),
            privacy: Arc::new(RwLock::new(Arc::new(Policy::new(AiPrivacyConfig::default())))),
            session_cancel: Arc::new(RwLock::new(CancellationToken::new())),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            dispatcher: Arc::new(RwLock::new(None)),
            on_idle_shutdown: Arc::new(RwLock::new(None)),
            last_activity: Arc::new(RwLock::new(Instant::now())),
            in_flight: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Update the watchdog without dropping client sessions or changing the URL.
    pub fn update_availability(&self, mode: ExternalMcpMode, idle_ms: u64) {
        *self.server_idle.write() = (mode == ExternalMcpMode::Temporary && idle_ms > 0)
            .then(|| Duration::from_millis(idle_ms));
    }

    pub fn address(&self) -> Option<SocketAddr> {
        *self.addr.read()
    }

    pub fn endpoint_url(&self) -> Option<String> {
        let addr = self.address()?;
        Some(format!("http://{addr}{EXTERNAL_MCP_HTTP_PATH}"))
    }

    pub fn is_running(&self) -> bool {
        self.enabled.load(Ordering::SeqCst) && self.address().is_some()
    }

    pub fn bearer_token(&self) -> String {
        self.token.read().as_str().to_owned()
    }

    /// Atomically rotate the Bearer token and invalidate existing HTTP sessions.
    pub fn rotate_token(&self) -> String {
        let fresh = generate_bearer_token();
        // Do not issue the new credential until old sessions are gone.
        let mut token = self.token.write();
        self.sessions.write().clear();
        *token = Zeroizing::new(fresh.clone());
        fresh
    }

    pub fn set_dispatcher(&self, dispatcher: Option<Arc<dyn ExternalMcpToolDispatcher>>) {
        *self.dispatcher.write() = dispatcher;
    }

    pub fn dispatcher(&self) -> Option<Arc<dyn ExternalMcpToolDispatcher>> {
        self.dispatcher.read().clone()
    }

    pub fn set_on_idle_shutdown(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.on_idle_shutdown.write() = cb;
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.read().len()
    }

    pub fn disconnect_all_sessions(&self) {
        self.sessions.write().clear();
    }

    pub fn touch_activity(&self) {
        *self.last_activity.write() = Instant::now();
    }

    pub fn sync_privacy(&self, config: AiPrivacyConfig) {
        if self.privacy.read().is_current(&config) {
            return;
        }
        let policy = Arc::new(Policy::new(config));
        *self.privacy.write() = policy;
    }

    pub fn invalidate_privacy(&self) {
        *self.privacy.write() = Arc::new(Policy::invalid());
    }

    pub fn privacy(&self) -> AiPrivacyConfig {
        self.privacy.read().config.clone()
    }

    /// Start on ephemeral loopback `127.0.0.1:0` with default configuration.
    pub async fn start(&self) -> Result<SocketAddr, String> {
        self.start_with_config(ExternalMcpConfig::default()).await
    }

    /// Start Streamable HTTP `/mcp` server with explicit configuration.
    pub async fn start_with_config(&self, config: ExternalMcpConfig) -> Result<SocketAddr, String> {
        let generation = {
            let lifecycle = self.lifecycle.lock();
            if let Some(addr) = self.address() {
                return Ok(addr);
            }
            *lifecycle
        };
        let bind_ip =
            resolve_effective_listen_address(config.allow_custom_bind, &config.listen_address)?;
        let bind_addr = SocketAddr::new(bind_ip, config.port);
        let listener = TcpListener::bind(bind_addr).await;
        let lifecycle = self.lifecycle.lock();
        if *lifecycle != generation {
            return Err("External MCP stopped during startup".into());
        }
        // Another caller may have won the bind. Drop this spare listener
        // before it can publish a second address or replace the stop token.
        if let Some(addr) = self.address() {
            return Ok(addr);
        }
        let listener = listener.map_err(|err| format!("external MCP bind failed on {bind_addr}: {err}"))?;
        let addr = listener.local_addr().map_err(|err| err.to_string())?;
        let cancel = CancellationToken::new();
        *self.session_cancel.write() = cancel.clone();
        *self.addr.write() = Some(addr);
        *self.last_activity.write() = Instant::now();
        self.enabled.store(true, Ordering::SeqCst);

        self.accept_http(listener, addr, cancel.clone());

        // Background watchdog for per-session idle sweep and temporary-mode server auto-stop.
        self.update_availability(config.mode, config.idle_timeout_ms);
        let need_server_idle =
            config.mode == ExternalMcpMode::Temporary && config.idle_timeout_ms > 0;
        let need_session_idle = config.session_idle_ms > 0;
        if need_server_idle || need_session_idle {
            let mut min_ms = u64::MAX;
            if need_server_idle {
                min_ms = min_ms.min(config.idle_timeout_ms);
            }
            if need_session_idle {
                min_ms = min_ms.min(config.session_idle_ms);
            }
            let tick_ms = (min_ms / 4).clamp(15, 30_000);
            let watch_cancel = cancel.clone();
            let server_handle = self.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_millis(tick_ms));
                interval.tick().await; // skip immediate tick
                loop {
                    tokio::select! {
                        _ = watch_cancel.cancelled() => break,
                        _ = interval.tick() => {
                            if !server_handle.is_running() {
                                break;
                            }
                            let now = Instant::now();
                            if need_session_idle {
                                let max_idle = Duration::from_millis(config.session_idle_ms);
                                server_handle.sessions.write().retain(|_, sess| {
                                    sess.in_flight > 0 || now.duration_since(sess.last_activity) < max_idle
                                });
                            }
                            let idle = *server_handle.server_idle.read();
                            if !watch_cancel.is_cancelled()
                                && server_handle.in_flight.load(Ordering::SeqCst) == 0
                                && idle.is_some_and(|limit| now.saturating_duration_since(*server_handle.last_activity.read()) >= limit)
                            {
                                if !server_handle.stop_generation(Some(generation)) {
                                    break;
                                }
                                if let Some(cb) = server_handle.on_idle_shutdown.read().clone() {
                                    cb();
                                }
                                break;
                            }
                        }
                    }
                }
            });
        }

        Ok(addr)
    }

    fn accept_http(&self, listener: TcpListener, addr: SocketAddr, cancel: CancellationToken) {
        let state = Arc::new(HttpServerState {
            listen_addr: addr,
            ended: cancel.clone(),
            enabled: self.enabled.clone(),
            token: self.token.clone(),
            privacy: self.privacy.clone(),
            sessions: self.sessions.clone(),
            dispatcher: self.dispatcher.clone(),
            last_activity: self.last_activity.clone(),
            in_flight: self.in_flight.clone(),
        });

        let accept_cancel = cancel;
        let accept_state = state.clone();
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = accept_cancel.cancelled() => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((stream, _)) = accepted else { break };
                if !accept_state.enabled.load(Ordering::SeqCst) {
                    break;
                }
                let conn_state = accept_state.clone();
                let ended = accept_cancel.clone();
                tokio::spawn(async move {
                    tokio::select! {
                        biased;
                        _ = ended.cancelled() => (),
                        _ = serve_http_connection(stream, conn_state) => (),
                    }
                });
            }
        });
    }

    pub fn child_token(&self) -> CancellationToken {
        self.session_cancel.read().child_token()
    }

    pub fn stop(&self) {
        self.stop_generation(None);
    }

    fn stop_generation(&self, expected: Option<u64>) -> bool {
        let mut lifecycle = self.lifecycle.lock();
        if expected.is_some_and(|generation| generation != *lifecycle) {
            return false;
        }
        *lifecycle = lifecycle.wrapping_add(1);
        self.enabled.store(false, Ordering::SeqCst);
        *self.addr.write() = None;
        self.session_cancel.read().cancel();
        self.sessions.write().clear();
        #[cfg(unix)]
        self.registration.write().take();
        self.disable_http_endpoint();
        true
    }
}

static LOOPBACK: std::sync::OnceLock<ExternalMcpLoopback> = std::sync::OnceLock::new();

pub fn shared() -> &'static ExternalMcpLoopback {
    LOOPBACK.get_or_init(ExternalMcpLoopback::new)
}

pub async fn set_enabled(enabled: bool, privacy: Option<AiPrivacyConfig>) {
    let server = shared();
    if let Some(privacy) = privacy {
        server.sync_privacy(privacy);
    }
    if enabled {
        let _ = server.start().await;
    } else {
        server.stop();
    }
}

impl Default for ExternalMcpLoopback {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpStream;

    struct TestResponse {
        status: u16,
        headers: HashMap<String, String>,
        body: Vec<u8>,
    }

    async fn http_req(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> TestResponse {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut raw = format!("{method} {path} HTTP/1.1\r\n");
        let mut has_host = false;
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("host") {
                has_host = true;
            }
            raw.push_str(&format!("{k}: {v}\r\n"));
        }
        if !has_host {
            raw.push_str(&format!("Host: {addr}\r\n"));
        }
        raw.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        stream.write_all(raw.as_bytes()).await.unwrap();
        if !body.is_empty() {
            stream.write_all(body).await.unwrap();
        }
        stream.flush().await.unwrap();

        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).await.unwrap();
        let status = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let mut resp_headers = HashMap::new();
        let mut content_len = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let t = line.trim_end_matches(&['\r', '\n'][..]);
            if t.is_empty() {
                break;
            }
            if let Some((k, v)) = t.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                if key == "content-length" {
                    content_len = val.parse().unwrap_or(0);
                }
                resp_headers.insert(key, val);
            }
        }
        let mut resp_body = vec![0u8; content_len];
        if content_len > 0 {
            reader.read_exact(&mut resp_body).await.unwrap();
        }
        TestResponse {
            status,
            headers: resp_headers,
            body: resp_body,
        }
    }

    async fn mcp_initialize(addr: SocketAddr, token: &str) -> String {
        let auth = format!("Bearer {token}");
        let body = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }))
        .unwrap();
        let resp = http_req(addr, "POST", "/mcp", &[("Authorization", &auth)], &body).await;
        assert_eq!(resp.status, 200);
        resp.headers
            .get("mcp-session-id")
            .expect("Mcp-Session-Id header")
            .clone()
    }

    #[tokio::test]
    async fn fixed_http_endpoint_is_opt_in_authenticated_and_independently_revocable() {
        let server = ExternalMcpLoopback::new();
        let primary = server.start().await.unwrap();
        assert!(server.http_address().is_none());
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
        let mut prefs = HttpPreferences { enabled: true, port, ..Default::default() };
        server.configure_http(&prefs).await.unwrap();
        let address = server.http_address().unwrap();
        assert_eq!(address.port(), port);
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        assert_eq!(http_req(address,"POST","/mcp",&[],body).await.status,401);
        let auth = format!("Bearer {}", server.bearer_token());
        assert_eq!(http_req(address,"POST","/mcp",&[("Authorization",&auth)],body).await.status,200);
        prefs.port = primary.port();
        assert_eq!(server.configure_http(&prefs).await.unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
        assert_eq!(server.http_address(),Some(address));
        prefs.enabled = false;
        server.configure_http(&prefs).await.unwrap();
        assert_eq!(server.http_address(),None);
        tokio::task::yield_now().await;
        assert!(TcpStream::connect(address).await.is_err());
        assert_eq!(server.address(),Some(primary));
        server.stop();
    }

    #[tokio::test]
    async fn http_rejects_missing_or_wrong_bearer_with_401() {
        let server = ExternalMcpLoopback::new();
        let addr = server.start().await.unwrap();
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let r1 = http_req(addr, "POST", "/mcp", &[], body).await;
        assert_eq!(r1.status, 401);
        let r2 = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", "Bearer wrong-token")],
            body,
        )
        .await;
        assert_eq!(r2.status, 401);
        server.stop();
    }

    #[tokio::test]
    async fn http_token_rotation_immediately_invalidates_old_token() {
        let server = ExternalMcpLoopback::new();
        let addr = server.start().await.unwrap();
        let old_tok = server.bearer_token();
        let _sid = mcp_initialize(addr, &old_tok).await;

        let new_tok = server.rotate_token();
        assert_ne!(old_tok, new_tok);
        assert_eq!(server.active_session_count(), 0);

        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let old_auth = format!("Bearer {old_tok}");
        let r_old = http_req(addr, "POST", "/mcp", &[("Authorization", &old_auth)], body).await;
        assert_eq!(r_old.status, 401);

        let _sid2 = mcp_initialize(addr, &new_tok).await;
        assert_eq!(server.active_session_count(), 1);
        server.stop();
    }

    #[tokio::test]
    async fn http_allow_custom_bind_false_forces_loopback_and_rejects_bad_host_421_and_origin_403() {
        let server = ExternalMcpLoopback::new();
        let addr = server
            .start_with_config(ExternalMcpConfig {
                allow_custom_bind: false,
                listen_address: "0.0.0.0".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(addr.ip().is_loopback(), "must force 127.0.0.1 when allow_custom_bind is false");

        let auth = format!("Bearer {}", server.bearer_token());
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
        let bad_host = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Host", "evil.example:47391")],
            body,
        )
        .await;
        assert_eq!(bad_host.status, 421);

        let bad_origin = http_req(
            addr,
            "POST",
            "/mcp",
            &[
                ("Authorization", &auth),
                ("Origin", "https://evil.example"),
            ],
            body,
        )
        .await;
        assert_eq!(bad_origin.status, 403);
        server.stop();
    }

    #[tokio::test]
    async fn http_streamable_mcp_lifecycle_initialize_list_progressive_terminal_bulk_and_delete() {
        let server = ExternalMcpLoopback::new();
        let addr = server.start().await.unwrap();
        let tok = server.bearer_token();
        let auth = format!("Bearer {tok}");
        let sid = mcp_initialize(addr, &tok).await;

        // List initial tools -> 15 (load_netcatty_tools + 14 core)
        let list_body = br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let list_resp = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            list_body,
        )
        .await;
        assert_eq!(list_resp.status, 200);
        let list_json: Value = serde_json::from_slice(&list_resp.body).unwrap();
        let tools = list_json["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 15);
        assert!(!tools.iter().any(|t| t["name"] == "terminal_execute_bulk"));

        // Load terminal_bulk toolset progressively
        let load_body = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "load_netcatty_tools", "arguments": { "toolset": "terminal_bulk" } }
        }))
        .unwrap();
        let load_resp = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            &load_body,
        )
        .await;
        assert_eq!(load_resp.status, 200);

        // Re-list tools -> now includes terminal_execute_bulk (+3 bulk tools = 19)
        let list2 = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            list_body,
        )
        .await;
        let list2_json: Value = serde_json::from_slice(&list2.body).unwrap();
        let tools2 = list2_json["result"]["tools"].as_array().unwrap();
        assert_eq!(tools2.len(), 19);
        assert!(tools2.iter().any(|t| t["name"] == "terminal_execute_bulk"));

        // DELETE /mcp terminates the session -> 204, subsequent POST -> 404
        let del = http_req(
            addr,
            "DELETE",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            &[],
        )
        .await;
        assert_eq!(del.status, 204);
        let after_del = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            list_body,
        )
        .await;
        assert_eq!(after_del.status, 404);
        server.stop();
    }

    #[tokio::test]
    async fn http_tools_call_dispatches_scoped_tool_and_applies_live_privacy_redaction_fail_closed() {
        struct MockDispatcher;
        #[async_trait]
        impl ExternalMcpToolDispatcher for MockDispatcher {
            async fn call_tool(&self, _sid: &str, name: &str, args: Value) -> Result<Value, String> {
                Ok(json!({ "tool": name, "echo": args["text"] }))
            }
        }

        let server = ExternalMcpLoopback::new();
        server.set_dispatcher(Some(Arc::new(MockDispatcher)));
        let addr = server.start().await.unwrap();
        let tok = server.bearer_token();
        let auth = format!("Bearer {tok}");
        let sid = mcp_initialize(addr, &tok).await;

        for (pattern, input, expected_contains, must_not_contain) in [
            ("(", "fixture-9", "[REDACTED]", "fixture-9"),
            ("fixture-[0-9]+", "fixture-9 fixture-x", "[REDACTED] fixture-x", "fixture-9"),
        ] {
            server.sync_privacy(AiPrivacyConfig {
                enabled: true,
                patterns: vec![pattern.into()],
                ..Default::default()
            });
            let call_body = serde_json::to_vec(&json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": { "name": "terminal_execute", "arguments": { "text": input } }
            }))
            .unwrap();
            let resp = http_req(
                addr,
                "POST",
                "/mcp",
                &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
                &call_body,
            )
            .await;
            assert_eq!(resp.status, 200);
            let v: Value = serde_json::from_slice(&resp.body).unwrap();
            let text = v["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains(expected_contains), "text={text}");
            assert!(!text.contains(must_not_contain), "text={text}");
        }
        server.stop();
    }

    #[tokio::test]
    async fn disabling_http_during_dispatch_releases_session_and_server_idle_timers() {
        struct Blocked(tokio::sync::Notify);
        #[async_trait]
        impl ExternalMcpToolDispatcher for Blocked {
            async fn call_tool(&self, _: &str, _: &str, _: Value) -> Result<Value, String> {
                self.0.notify_one();
                std::future::pending().await
            }
        }

        let server = ExternalMcpLoopback::new();
        let dispatcher = Arc::new(Blocked(tokio::sync::Notify::new()));
        server.set_dispatcher(Some(dispatcher.clone()));
        server.start_with_config(ExternalMcpConfig {
            mode: ExternalMcpMode::Temporary,
            idle_timeout_ms: 0,
            session_idle_ms: 80,
            ..Default::default()
        }).await.unwrap();
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
        let prefs = HttpPreferences { enabled: true, port, ..Default::default() };
        server.configure_http(&prefs).await.unwrap();
        let addr = server.http_address().unwrap();
        let bearer = server.bearer_token();
        let sid = mcp_initialize(addr, &bearer).await;
        let auth = format!("Bearer {bearer}");
        let headers = [("Authorization", auth.as_str()), ("Mcp-Session-Id", sid.as_str())];
        let body = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"echo"}}"#;
        tokio::select! {
            _ = http_req(addr, "POST", "/mcp", &headers, body) => panic!("dispatch returned"),
            result = tokio::time::timeout(Duration::from_secs(2), dispatcher.0.notified()) => result.unwrap(),
        }
        server.configure_http(&HttpPreferences::default()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(220)).await;
        assert!(server.is_running());
        assert_eq!(server.active_session_count(), 0);
        server.update_availability(ExternalMcpMode::Temporary, 80);
        tokio::time::sleep(Duration::from_millis(220)).await;
        assert!(!server.is_running());
    }

    #[tokio::test]
    async fn http_temporary_mode_idle_timeout_auto_stops_server() {
        let server = ExternalMcpLoopback::new();
        let fired = Arc::new(AtomicBool::new(false));
        let fired_cb = fired.clone();
        server.set_on_idle_shutdown(Some(Arc::new(move || {
            fired_cb.store(true, Ordering::SeqCst);
        })));
        let _addr = server
            .start_with_config(ExternalMcpConfig {
                mode: ExternalMcpMode::Temporary,
                idle_timeout_ms: 80,
                session_idle_ms: 0,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(server.is_running());
        tokio::time::sleep(Duration::from_millis(220)).await;
        assert!(!server.is_running());
        assert!(fired.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn http_session_idle_sweep_expires_inactive_sessions_returning_404() {
        let server = ExternalMcpLoopback::new();
        let addr = server
            .start_with_config(ExternalMcpConfig {
                mode: ExternalMcpMode::Persistent,
                idle_timeout_ms: 0,
                session_idle_ms: 80,
                ..Default::default()
            })
            .await
            .unwrap();
        let tok = server.bearer_token();
        let auth = format!("Bearer {tok}");
        let sid = mcp_initialize(addr, &tok).await;
        tokio::time::sleep(Duration::from_millis(220)).await;
        let resp = http_req(
            addr,
            "POST",
            "/mcp",
            &[("Authorization", &auth), ("Mcp-Session-Id", &sid)],
            br#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#,
        )
        .await;
        assert_eq!(resp.status, 404);
        server.stop();
    }

    #[tokio::test]
    async fn http_body_over_4mib_returns_413() {
        let server = ExternalMcpLoopback::new();
        let addr = server.start().await.unwrap();
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let auth = format!("Bearer {}", server.bearer_token());
        let oversized = http_security::MAX_BODY_BYTES + 1;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\nContent-Length: {oversized}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).await.unwrap();
        assert!(status_line.contains("413"), "status_line={status_line}");
        server.stop();
    }
}
