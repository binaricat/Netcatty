use super::*;

/// Prepared loopback OAuth callback session (`electron/bridges/oauthBridge.cjs:348-441`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedOAuthCallback {
    pub session_id: String,
    pub port: u16,
    pub redirect_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthCallbackResult {
    pub code: String,
    pub state: Option<String>,
}

pub(super) struct ActiveOAuthSession {
    pub(super) session_id: String,
    pub(super) port: u16,
    pub(super) armed: bool,
    pub(super) expected_state: Option<String>,
    pub(super) result_tx: Option<tokio::sync::oneshot::Sender<Result<OAuthCallbackResult, TransportError>>>,
    pub(super) shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Loopback HTTP OAuth callback server (`electron/bridges/oauthBridge.cjs`):
/// prefers `127.0.0.1:45678`, falls back to ephemeral port `0` on `EADDRINUSE`/`EACCES`,
/// enforces `/oauth/callback` path, premature-callback ignore, CSRF `state`, error/missing code,
/// XSS-escaped HTML response, and clean cancellation releasing the port immediately.
pub struct OAuthLoopbackServer {
    pub(super) preferred_port: u16,
    pub(super) active: std::sync::Arc<Mutex<Option<ActiveOAuthSession>>>,
    pub(super) next_id: std::sync::atomic::AtomicU64,
}

impl OAuthLoopbackServer {
    pub const DEFAULT_PREFERRED_PORT: u16 = 45678;

    pub fn new() -> Self {
        Self::with_preferred_port(Self::DEFAULT_PREFERRED_PORT)
    }

    pub fn with_preferred_port(preferred_port: u16) -> Self {
        Self {
            preferred_port,
            active: std::sync::Arc::new(Mutex::new(None)),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn active_port(&self) -> Option<u16> {
        self.active.lock().as_ref().map(|s| s.port)
    }

    pub async fn prepare_callback(&self) -> Result<PreparedOAuthCallback, TransportError> {
        // Supersede any existing session cleanly before binding
        self.cancel_callback(None);

        let listener = match tokio::net::TcpListener::bind(("127.0.0.1", self.preferred_port)).await
        {
            Ok(l) => l,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                tokio::net::TcpListener::bind(("127.0.0.1", 0))
                    .await
                    .map_err(|e| TransportError::Connect(format!("OAuth loopback bind failed: {e}")))?
            }
            Err(err) => {
                return Err(TransportError::Connect(format!(
                    "OAuth loopback bind failed: {err}"
                )));
            }
        };
        let port = listener
            .local_addr()
            .map_err(|e| TransportError::Io(e.to_string()))?
            .port();
        let seq = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let session_id = format!("oauth-{seq}");
        let redirect_uri = format!("http://127.0.0.1:{port}/oauth/callback");
        let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel();

        *self.active.lock() = Some(ActiveOAuthSession {
            session_id: session_id.clone(),
            port,
            armed: false,
            expected_state: None,
            result_tx: None,
            shutdown_tx: Some(shutdown_tx),
        });

        // The listener must not keep its own shutdown sender alive after
        // the settings window drops the last server owner.
        let active_ref = std::sync::Arc::downgrade(&self.active);
        let task_session_id = session_id.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let accepted = tokio::select! {
                    _ = &mut shutdown_rx => break,
                    res = listener.accept() => res,
                };
                let Ok((mut stream, _)) = accepted else {
                    break;
                };
                let mut buf = vec![0u8; 8192];
                let n = tokio::select! {
                    _ = &mut shutdown_rx => break,
                    read = stream.read(&mut buf) => match read {
                        Ok(n) if n > 0 => n,
                        _ => continue,
                    },
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let target = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, body, finished) = {
                    let Some(active) = active_ref.upgrade() else { break };
                    Self::handle_request_target(&active, &task_session_id, target)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
                if finished {
                    break;
                }
            }
        });

        Ok(PreparedOAuthCallback {
            session_id,
            port,
            redirect_uri,
        })
    }

    pub(super) fn escape_html(input: &str) -> String {
        input
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    }

    pub(super) fn handle_request_target(
        active_ref: &Mutex<Option<ActiveOAuthSession>>,
        session_id: &str,
        target: &str,
    ) -> (&'static str, String, bool) {
        let Ok(parsed) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
            return ("400 Bad Request", "<html><body>Invalid request</body></html>".into(), false);
        };
        if parsed.path() != "/oauth/callback" {
            return ("404 Not Found", "<html><body>Not found</body></html>".into(), false);
        }
        let mut guard = active_ref.lock();
        let Some(session) = guard.as_mut() else {
            return ("404 Not Found", "<html><body>No active OAuth session</body></html>".into(), true);
        };
        if session.session_id != session_id || !session.armed {
            // Premature callback before awaitOAuthCallback arms the session: ignore without settling
            return (
                "200 OK",
                "<html><body>OAuth session not ready yet.</body></html>".into(),
                false,
            );
        }
        let mut code: Option<String> = None;
        let mut state: Option<String> = None;
        let mut error: Option<String> = None;
        let mut error_description: Option<String> = None;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error" => error = Some(v.into_owned()),
                "error_description" => error_description = Some(v.into_owned()),
                _ => {}
            }
        }
        let outcome = if let Some(err_code) = error {
            let msg = error_description.unwrap_or(err_code);
            Err(TransportError::Auth(format!("OAuth error: {msg}")))
        } else if let Some(ref expected) = session.expected_state {
            if state.as_deref() != Some(expected.as_str()) {
                Err(TransportError::Auth(
                    "State mismatch - possible CSRF attack".into(),
                ))
            } else if let Some(code) = code.filter(|c| !c.is_empty()) {
                Ok(OAuthCallbackResult { code, state })
            } else {
                Err(TransportError::Auth("Missing authorization code".into()))
            }
        } else if let Some(code) = code.filter(|c| !c.is_empty()) {
            Ok(OAuthCallbackResult { code, state })
        } else {
            Err(TransportError::Auth("Missing authorization code".into()))
        };

        let (status, html) = match &outcome {
            Ok(_) => (
                "200 OK",
                "<!doctype html><html><body><h1>Authorization complete</h1><p>You can close this window.</p></body></html>".to_string(),
            ),
            Err(e) => (
                "400 Bad Request",
                format!(
                    "<!doctype html><html><body><h1>Authorization failed</h1><p>{}</p></body></html>",
                    Self::escape_html(&e.to_string())
                ),
            ),
        };
        if let Some(tx) = session.result_tx.take() {
            let _ = tx.send(outcome);
        }
        *guard = None;
        (status, html, true)
    }

    pub async fn await_callback(
        &self,
        session_id: &str,
        expected_state: Option<String>,
        timeout: Duration,
    ) -> Result<OAuthCallbackResult, TransportError> {
        let rx = {
            let mut guard = self.active.lock();
            let Some(session) = guard.as_mut() else {
                return Err(TransportError::Protocol(
                    "OAuth callback server is not prepared".into(),
                ));
            };
            if session.session_id != session_id {
                return Err(TransportError::Protocol(
                    "OAuth callback session mismatch".into(),
                ));
            }
            if session.armed {
                return Err(TransportError::Protocol(
                    "OAuth callback is already awaiting".into(),
                ));
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            session.armed = true;
            session.expected_state = expected_state;
            session.result_tx = Some(tx);
            rx
        };

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(TransportError::Auth("OAuth authorization cancelled".into())),
            Err(_) => {
                self.cancel_callback(Some(session_id));
                Err(TransportError::Timeout("OAuth authorization timed out".into()))
            }
        }
    }

    pub fn cancel_callback(&self, session_id: Option<&str>) {
        let mut guard = self.active.lock();
        let should_clear = match (guard.as_ref(), session_id) {
            (Some(s), Some(id)) => s.session_id == id,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if should_clear {
            if let Some(mut session) = guard.take() {
                if let Some(tx) = session.result_tx.take() {
                    let _ = tx.send(Err(TransportError::Auth(
                        "OAuth authorization cancelled".into(),
                    )));
                }
                if let Some(shutdown) = session.shutdown_tx.take() {
                    let _ = shutdown.send(());
                }
            }
        }
    }
}

pub(super) type HmacSha256 = Hmac<Sha256>;

pub(super) fn http_client_builder() -> reqwest::ClientBuilder {
    Client::builder().timeout(Duration::from_secs(30)).user_agent("Netcatty-GPUI/1.0")
}

pub(super) fn build_http_client_with_tls(
    allow_insecure: bool,
    no_redirect: bool,
    no_retry: bool,
) -> Result<Client, TransportError> {
    let mut builder = http_client_builder().danger_accept_invalid_certs(allow_insecure);
    if no_redirect {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if no_retry {
        builder = builder.retry(reqwest::retry::never());
    }
    crate::http_proxy::apply_http_network_proxy(builder)?
        .build()
        .map_err(|e| TransportError::Connect(format!("failed to build HTTP client: {e}")))
}

pub(super) fn build_http_client() -> Result<Client, TransportError> {
    build_http_client_with_tls(false, false, false)
}

pub(super) fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(super) fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
}

// ---------------------------------------------------------------------------
// 1. GitHub Gist Sync Provider
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GistChangeStats {
    pub total: u64,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GistRevisionSummary {
    pub version: String,
    pub committed_at: String,
    pub change_stats: Option<GistChangeStats>,
}

pub struct GithubGistSyncProvider {
    pub(super) client: Client,
    pub(super) token: String,
    pub(super) gist_id: Mutex<Option<String>>,
    pub(super) filename: String,
    pub(super) api_base: String,
    pub(super) raw_origin_override: Option<String>,
}

impl GithubGistSyncProvider {
    pub fn new(token: String, gist_id: Option<String>, filename: Option<String>) -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client()?,
            token,
            gist_id: Mutex::new(gist_id.filter(|s| !s.is_empty())),
            filename: filename.unwrap_or_else(|| "netcatty-vault.json".into()),
            api_base: "https://api.github.com".into(),
            raw_origin_override: None,
        })
    }

    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_raw_origin_override(mut self, origin: impl Into<String>) -> Self {
        self.raw_origin_override = Some(origin.into());
        self
    }

    /// List commit revisions for the configured sync Gist (`GET {api_base}/gists/{id}`, SYNC-03).
    pub async fn get_gist_history(&self) -> Result<Vec<GistRevisionSummary>, TransportError> {
        let Some(gist_id) = self.gist_id.lock().clone() else {
            return Ok(Vec::new());
        };
        let url = format!("{}/gists/{gist_id}", self.api_base);
        let resp = self
            .client
            .get(&url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist history failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let history = body
            .get("history")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut revisions = Vec::with_capacity(history.len());
        for item in history {
            let Some(version) = item.get("version").and_then(Value::as_str) else {
                continue;
            };
            let committed_at = item
                .get("committed_at")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let change_stats = item.get("change_status").and_then(|cs| {
                Some(GistChangeStats {
                    total: cs.get("total")?.as_u64()?,
                    additions: cs.get("additions").and_then(Value::as_u64).unwrap_or(0),
                    deletions: cs.get("deletions").and_then(Value::as_u64).unwrap_or(0),
                })
            });
            revisions.push(GistRevisionSummary {
                version: version.to_string(),
                committed_at,
                change_stats,
            });
        }
        Ok(revisions)
    }

    /// Download a specific historical Gist revision (`GET {api_base}/gists/{id}/{sha}`, SYNC-03).
    pub async fn download_gist_revision(
        &self,
        sha: &str,
    ) -> Result<Option<SyncedFile>, TransportError> {
        let sha = sha.trim();
        if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(TransportError::Protocol("Invalid Gist revision SHA".into()));
        }
        let Some(gist_id) = self.gist_id.lock().clone() else {
            return Ok(None);
        };
        let url = format!("{}/gists/{gist_id}/{sha}", self.api_base);
        let resp = self
            .client
            .get(&url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist revision download failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let Some(file) = body.get("files").and_then(|f| f.get(&self.filename)) else {
            return Ok(None);
        };
        let truncated = file
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let content = if truncated {
            let raw_url = file
                .get("raw_url")
                .and_then(Value::as_str)
                .ok_or_else(|| TransportError::Protocol("Truncated Gist revision missing raw_url".into()))?;
            self.download_gist_raw_content(raw_url).await?
        } else {
            file.get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let synced: SyncedFile = serde_json::from_str(&content).map_err(|e| {
            TransportError::Protocol(format!("Invalid SyncedFile in Gist revision {sha}: {e}"))
        })?;
        Ok(Some(synced))
    }

    /// Download full Gist file body via `raw_url` with origin validation and
    /// `Accept: application/vnd.github.raw` (`githubAuthBridge.cjs:100-117`).
    pub async fn download_gist_raw_content(&self, raw_url: &str) -> Result<String, TransportError> {
        if self.token.is_empty() {
            return Err(TransportError::Auth("Missing GitHub access token".into()));
        }
        let expected_origin = self
            .raw_origin_override
            .as_deref()
            .unwrap_or(GITHUB_GIST_RAW_ORIGIN);
        let normalized = normalize_gist_raw_url_with_origin(raw_url, expected_origin)?;
        let resp = self
            .client
            .get(&normalized)
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(ACCEPT, "application/vnd.github.raw")
            .header(USER_AGENT, "Netcatty-GPUI")
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            let preview: String = text.chars().take(200).collect();
            return Err(TransportError::Io(format!(
                "Failed to download full gist content: {} - {preview}",
                status.as_u16()
            )));
        }
        Ok(text)
    }

    /// Locate an existing Netcatty sync gist (`per_page=100`, matching description and filename).
    pub async fn find_sync_gist(&self) -> Result<Option<String>, TransportError> {
        let resp = self
            .client
            .get(format!("{}/gists?per_page=100", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist list failed: HTTP {}",
                resp.status()
            )));
        }
        let items: Vec<Value> = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        // Prefer the existing 2.0 destination even if a 1.x backup was updated
        // more recently. Electron used a different, exact description.
        let find = |description: &str| {
            items.iter().find_map(|gist| {
                if gist.get("description")?.as_str()? != description {
                    return None;
                }
                gist.get("files")?.get(&self.filename)?.as_object()?;
                gist.get("id")?.as_str().map(str::to_owned)
            })
        };
        let found = find(GITHUB_GIST_DESCRIPTION)
            .or_else(|| find(netcatty_domain::models::SyncConstants::GIST_DESCRIPTION));
        if let Some(ref id) = found {
            *self.gist_id.lock() = Some(id.clone());
        }
        Ok(found)
    }

    pub(super) fn auth_headers(&self) -> Result<HeaderMap, TransportError> {
        let mut h = HeaderMap::new();
        let val = HeaderValue::from_str(&format!("Bearer {}", self.token))
            .map_err(|e| TransportError::Auth(e.to_string()))?;
        h.insert(AUTHORIZATION, val);
        h.insert(
            "Accept",
            HeaderValue::from_static("application/vnd.github+json"),
        );
        h.insert(USER_AGENT, HeaderValue::from_static("Netcatty-GPUI"));
        Ok(h)
    }
}

fn gist_revision(body: &Value) -> Option<String> {
    body.pointer("/history/0/version")
        .and_then(Value::as_str)
        .or_else(|| body.get("updated_at").and_then(Value::as_str))
        .map(str::to_owned)
}

impl GithubGistSyncProvider {
    async fn fetch_gist(&self, id: &str) -> Result<Option<Value>, TransportError> {
        let resp = self
            .client
            .get(format!("{}/gists/{id}", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist pull failed: HTTP {}",
                resp.status()
            )));
        }
        resp.json().await
            .map(Some)
            .map_err(|e| TransportError::Protocol(e.to_string()))
    }

    async fn fetch_gist_revision(&self, id: &str) -> Result<Option<String>, TransportError> {
        Ok(self.fetch_gist(id).await?.as_ref().and_then(gist_revision))
    }

    async fn parse_gist_body(&self, body: &Value) -> Result<Option<SyncedFile>, TransportError> {
        let Some(file_obj) = body.get("files").and_then(|f| f.get(&self.filename)) else {
            return Ok(None);
        };
        let raw_url = file_obj.get("raw_url").and_then(Value::as_str);
        if gist_file_needs_raw_fetch(file_obj) {
            let Some(url) = raw_url else {
                return Err(TransportError::Protocol(
                    "Truncated GitHub Gist file missing raw_url".into(),
                ));
            };
            let full = self.download_gist_raw_content(url).await?;
            let file: SyncedFile = serde_json::from_str(&full)
                .map_err(|e| TransportError::Protocol(format!("invalid SyncedFile JSON: {e}")))?;
            return Ok(Some(file));
        }
        let Some(content) = file_obj.get("content").and_then(Value::as_str) else {
            return Ok(None);
        };
        match serde_json::from_str::<SyncedFile>(content) {
            Ok(file) => Ok(Some(file)),
            Err(err) => {
                if let Some(url) = raw_url {
                    let full = self.download_gist_raw_content(url).await?;
                    let file: SyncedFile = serde_json::from_str(&full).map_err(|e| {
                        TransportError::Protocol(format!("invalid SyncedFile JSON: {e}"))
                    })?;
                    Ok(Some(file))
                } else {
                    Err(TransportError::Protocol(format!(
                        "invalid SyncedFile JSON: {err}"
                    )))
                }
            }
        }
    }

    async fn pull_with_condition(
        &self,
    ) -> Result<(Option<SyncedFile>, Option<String>, Option<String>), TransportError> {
        let existing_gist_id = self.gist_id.lock().clone();
        let gist_id = match existing_gist_id {
            Some(id) => Some(id),
            None => self.find_sync_gist().await?,
        };
        let Some(id) = gist_id else {
            return Ok((None, None, None));
        };
        let Some(body) = self.fetch_gist(&id).await? else {
            return Ok((None, Some(id), None));
        };
        let revision = gist_revision(&body);
        let file = self.parse_gist_body(&body).await?;
        Ok((file, Some(id), revision))
    }

    async fn fetch_revision_content(&self, id: &str, sha: &str) -> Result<String, TransportError> {
        if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(TransportError::Protocol("Invalid Gist revision SHA".into()));
        }
        let resp = self
            .client
            .get(format!("{}/gists/{id}/{sha}", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist revision download failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp.json().await.map_err(|e| TransportError::Protocol(e.to_string()))?;
        let Some(file) = body.get("files").and_then(|f| f.get(&self.filename)) else {
            return Err(TransportError::Protocol("Concurrent Gist revision missing sync file".into()));
        };
        if gist_file_needs_raw_fetch(file) {
            let url = file.get("raw_url").and_then(Value::as_str).ok_or_else(|| {
                TransportError::Protocol("Truncated Gist revision missing raw_url".into())
            })?;
            return self.download_gist_raw_content(url).await;
        }
        file.get("content").and_then(Value::as_str).map(str::to_owned).ok_or_else(|| {
            TransportError::Protocol("Concurrent Gist revision missing content".into())
        })
    }

    async fn patch_content(&self, id: &str, content: &str) -> Result<Value, TransportError> {
        // Preserve the description so Electron can still discover its own backup.
        let payload = json!({
            "public": false,
            "files": { &self.filename: { "content": content } }
        });
        let resp = self
            .client
            .patch(format!("{}/gists/{id}", self.api_base))
            .headers(self.auth_headers()?)
            .json(&payload)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if matches!(resp.status(), StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT) {
            return Err(TransportError::CloudConflict(resp.status().as_u16()));
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist push failed: HTTP {}",
                resp.status()
            )));
        }
        resp.json().await.map_err(|e| TransportError::Protocol(e.to_string()))
    }

    async fn restore_concurrent(&self, id: &str, new_version: Option<&str>, parent: &str) -> Result<bool, TransportError> {
        let Some(mut new_version) = new_version.map(str::to_owned) else {
            return Ok(false);
        };
        let mut parent = parent.to_owned();
        for _ in 0..3 {
            let Some(current) = self.fetch_gist(id).await? else {
                return Ok(false);
            };
            let latest = current.pointer("/history/0/version").and_then(Value::as_str);
            if latest != Some(new_version.as_str()) {
                // A newer writer already superseded our write; do not overwrite it.
                return Ok(false);
            }
            let content = self.fetch_revision_content(id, &parent).await?;
            let body = self.patch_content(id, &content).await?;
            if let Some(id) = body.get("id").and_then(Value::as_str) {
                *self.gist_id.lock() = Some(id.to_string());
            }
            let Some(restored_version) = body.pointer("/history/0/version").and_then(Value::as_str) else {
                return Ok(true);
            };
            let Some(actual_parent) = body.pointer("/history/1/version").and_then(Value::as_str) else {
                return Ok(true);
            };
            if actual_parent == new_version {
                return Ok(true);
            }
            // Another writer landed between our check and restore PATCH. Their
            // version is the parent of our restore commit; restore it next.
            new_version = restored_version.to_owned();
            parent = actual_parent.to_owned();
        }
        Ok(false)
    }

    async fn update_existing(&self, id: &str, content: &str, expected: Option<&str>) -> Result<String, TransportError> {
        let expected = match expected {
            Some(revision) => Some(revision.to_owned()),
            None => self.fetch_gist_revision(id).await?,
        };
        let body = self.patch_content(id, content).await?;
        let new_id = body
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing gist id in response".into()))?
            .to_string();
        *self.gist_id.lock() = Some(new_id.clone());
        if let Some(expected) = expected {
            if let Some(parent) = body.pointer("/history/1/version").and_then(Value::as_str) {
                if parent != expected {
                    let new_version = body.pointer("/history/0/version").and_then(Value::as_str);
                    if self.restore_concurrent(id, new_version, parent).await? {
                        return Err(TransportError::CloudConflict(409));
                    }
                    return Err(TransportError::Protocol(
                        "GitHub Gist changed during upload; concurrent version could not be restored. Review both copies.".into(),
                    ));
                }
            }
        }
        Ok(new_id)
    }

    async fn create_gist(&self, content: &str) -> Result<String, TransportError> {
        let payload = json!({
            "description": GITHUB_GIST_DESCRIPTION,
            "public": false,
            "files": { &self.filename: { "content": content } }
        });
        let resp = self
            .client
            .post(format!("{}/gists", self.api_base))
            .headers(self.auth_headers()?)
            .json(&payload)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist push failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp.json().await.map_err(|e| TransportError::Protocol(e.to_string()))?;
        let id = body
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing gist id in response".into()))?
            .to_string();
        *self.gist_id.lock() = Some(id.clone());
        Ok(id)
    }
}

#[async_trait]
impl CloudSyncService for GithubGistSyncProvider {
    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::GithubGist
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let resp = self
            .client
            .get(format!("{}/user", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Auth(format!(
                "GitHub auth check failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        Ok(ProviderAccountInfo {
            provider: CloudProviderKind::GithubGist,
            account_name: body.get("login").and_then(Value::as_str).map(ToString::to_string),
            endpoint: Some(self.api_base.clone()),
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError> {
        Ok(self.pull_with_condition().await?.0)
    }

    async fn pull_for_write(&self) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        let (file, id, revision) = self.pull_with_condition().await?;
        let condition = match (&file, id, revision) {
            (Some(_), Some(id), Some(revision)) => Some(WebDavCondition::gist(id, revision)),
            _ => None,
        };
        Ok((file, condition))
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        let content = serde_json::to_string_pretty(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let existing = self.gist_id.lock().clone();
        match existing {
            Some(id) => self.update_existing(&id, &content, None).await,
            None => self.create_gist(&content).await,
        }
    }

    async fn push_checked(&self, file: &SyncedFile, condition: Option<&WebDavCondition>) -> Result<String, TransportError> {
        let content = serde_json::to_string_pretty(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let existing = self.gist_id.lock().clone();
        let Some(id) = existing else {
            if condition.is_some() {
                return Err(TransportError::Protocol("GitHub Gist condition does not match the target.".into()));
            }
            return self.create_gist(&content).await;
        };
        let expected = match condition {
            Some(c) if c.target == id => c.gist_revision.as_deref().ok_or_else(|| {
                TransportError::Protocol("GitHub Gist write requires a revision condition.".into())
            })?,
            Some(_) => return Err(TransportError::Protocol("GitHub Gist changed. Review again.".into())),
            None => return self.update_existing(&id, &content, None).await,
        };
        self.update_existing(&id, &content, Some(expected)).await
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let resp = self
            .client
            .get(format!("{}/gists", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "GitHub Gist list failed: HTTP {}",
                resp.status()
            )));
        }
        let items: Vec<Value> = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        Ok(items
            .into_iter()
            .filter_map(|g| {
                let id = g.get("id")?.as_str()?.to_string();
                let updated = g.get("updated_at").and_then(Value::as_str).map(ToString::to_string);
                Some(CloudSyncObjectInfo {
                    id,
                    name: self.filename.clone(),
                    etag: None,
                    size: None,
                    updated_at: updated,
                })
            })
            .collect())
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        let resp = self
            .client
            .delete(format!("{}/gists/{resource_id}", self.api_base))
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "GitHub Gist delete failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 2. WebDAV Sync Provider (Conditional ETag GET per #15 #4683)
// ---------------------------------------------------------------------------

