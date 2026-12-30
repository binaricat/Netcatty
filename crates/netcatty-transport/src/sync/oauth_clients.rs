use super::*;

pub const GITHUB_GIST_RAW_ORIGIN: &str = "https://gist.githubusercontent.com";
pub(super) const GITHUB_GIST_DESCRIPTION: &str = "Netcatty Encrypted Vault Sync";

/// Strictly validate a GitHub Gist raw content URL (`electron/bridges/githubAuthBridge.cjs:16-27`)
/// to prevent leaking Bearer tokens to untrusted origins.
pub fn normalize_gist_raw_url(raw_url: &str) -> Result<String, TransportError> {
    normalize_gist_raw_url_with_origin(raw_url, GITHUB_GIST_RAW_ORIGIN)
}

pub(super) fn normalize_gist_raw_url_with_origin(
    raw_url: &str,
    expected_origin: &str,
) -> Result<String, TransportError> {
    let url = url::Url::parse(raw_url)
        .map_err(|_| TransportError::Protocol("Invalid GitHub Gist raw URL".into()))?;
    let expected = url::Url::parse(expected_origin)
        .map_err(|_| TransportError::Protocol("Invalid expected Gist raw origin".into()))?;
    let same_origin = url.scheme() == expected.scheme()
        && url.host_str() == expected.host_str()
        && url.port_or_known_default() == expected.port_or_known_default();
    if !same_origin || (expected_origin == GITHUB_GIST_RAW_ORIGIN && url.scheme() != "https") {
        return Err(TransportError::Auth(
            "GitHub Gist raw URL must use gist.githubusercontent.com".into(),
        ));
    }
    Ok(url.into())
}

/// Official `GitHubAdapter.gistFileNeedsRawFetch` (`GitHubAdapter.ts:446-463`):
/// detects truncation via `file.truncated` OR UTF-8 byte length (`file.size > content.len()`).
pub fn gist_file_needs_raw_fetch(file: &Value) -> bool {
    if file.get("truncated").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let Some(content) = file.get("content").and_then(Value::as_str) else {
        return true;
    };
    if let Some(size) = file.get("size").and_then(Value::as_u64) {
        if size > content.len() as u64 {
            return true;
        }
    }
    false
}

/// Result of initiating RFC 8628 GitHub OAuth Device Flow (`githubAuthBridge.cjs:36-57`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubDeviceFlowStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at_ms: i64,
    pub interval_secs: u64,
}

/// Single poll outcome from GitHub Device Flow token endpoint (`githubAuthBridge.cjs:59-90`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubDeviceFlowPollOutcome {
    Authorized {
        access_token: String,
        token_type: Option<String>,
        scope: Option<String>,
    },
    AuthorizationPending,
    SlowDown {
        interval_secs: Option<u64>,
    },
    ExpiredToken,
    AccessDenied,
    Cancelled,
    Error {
        error: String,
        description: Option<String>,
    },
}

/// RFC 8628 GitHub Device Flow client with per-`pollId` cancellation (`githubAuthBridge.cjs:36-98`).
pub struct GithubDeviceFlowClient {
    pub(super) client: Client,
    pub(super) auth_base: String,
    pub(super) pending_polls: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
}

impl GithubDeviceFlowClient {
    pub fn new() -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client()?,
            auth_base: "https://github.com".into(),
            pending_polls: Mutex::new(HashMap::new()),
        })
    }

    pub fn with_auth_base(mut self, auth_base: impl Into<String>) -> Self {
        self.auth_base = auth_base.into().trim_end_matches('/').to_string();
        self
    }

    pub async fn start_device_flow(
        &self,
        client_id: &str,
        scope: Option<&str>,
    ) -> Result<GithubDeviceFlowStart, TransportError> {
        let scope = scope.filter(|s| !s.is_empty()).unwrap_or("gist read:user");
        let resp = self
            .client
            .post(format!("{}/login/device/code", self.auth_base))
            .header(ACCEPT, "application/json")
            .form(&[("client_id", client_id), ("scope", scope)])
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            return Err(TransportError::Auth(format!(
                "GitHub device flow failed: {} - {}",
                status.as_u16(),
                text
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid device flow JSON: {e}")))?;
        let device_code = data
            .get("device_code")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing device_code".into()))?
            .to_string();
        let user_code = data
            .get("user_code")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing user_code".into()))?
            .to_string();
        let verification_uri = data
            .get("verification_uri")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing verification_uri".into()))?
            .to_string();
        let expires_in = data.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        let interval = data.get("interval").and_then(Value::as_u64).unwrap_or(5);
        Ok(GithubDeviceFlowStart {
            device_code,
            user_code,
            verification_uri,
            expires_at_ms: Utc::now().timestamp_millis() + expires_in * 1000,
            interval_secs: interval.max(1),
        })
    }

    pub async fn poll_device_flow_once(
        &self,
        client_id: &str,
        device_code: &str,
        poll_id: Option<&str>,
    ) -> Result<GithubDeviceFlowPollOutcome, TransportError> {
        if device_code.is_empty() {
            return Err(TransportError::Protocol("Missing deviceCode".into()));
        }
        let cancel_rx = poll_id.map(|id| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.pending_polls.lock().insert(id.to_string(), tx);
            rx
        });
        let req_fut = self
            .client
            .post(format!("{}/login/oauth/access_token", self.auth_base))
            .header(ACCEPT, "application/json")
            .form(&[
                ("client_id", client_id),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send();

        let resp_res = if let Some(rx) = cancel_rx {
            tokio::select! {
                _ = rx => {
                    if let Some(id) = poll_id {
                        self.pending_polls.lock().remove(id);
                    }
                    return Ok(GithubDeviceFlowPollOutcome::Cancelled);
                }
                res = req_fut => res,
            }
        } else {
            req_fut.await
        };
        if let Some(id) = poll_id {
            self.pending_polls.lock().remove(id);
        }

        let resp = resp_res.map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            return Err(TransportError::Auth(format!(
                "GitHub token polling failed: {} - {}",
                status.as_u16(),
                text
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid token poll JSON: {e}")))?;
        if let Some(token) = data.get("access_token").and_then(Value::as_str) {
            return Ok(GithubDeviceFlowPollOutcome::Authorized {
                access_token: token.to_string(),
                token_type: data
                    .get("token_type")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                scope: data
                    .get("scope")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
            });
        }
        match data.get("error").and_then(Value::as_str).unwrap_or("") {
            "authorization_pending" => Ok(GithubDeviceFlowPollOutcome::AuthorizationPending),
            "slow_down" => Ok(GithubDeviceFlowPollOutcome::SlowDown {
                interval_secs: data.get("interval").and_then(Value::as_u64),
            }),
            "expired_token" => Ok(GithubDeviceFlowPollOutcome::ExpiredToken),
            "access_denied" => Ok(GithubDeviceFlowPollOutcome::AccessDenied),
            other => Ok(GithubDeviceFlowPollOutcome::Error {
                error: other.to_string(),
                description: data
                    .get("error_description")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
            }),
        }
    }

    pub fn cancel_poll(&self, poll_id: &str) -> bool {
        if let Some(tx) = self.pending_polls.lock().remove(poll_id) {
            let _ = tx.send(());
            true
        } else {
            false
        }
    }
}

/// Shared OAuth 2.0 token response (`googleAuthBridge.cjs` / `onedriveAuthBridge.cjs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_ms: i64,
    pub token_type: Option<String>,
    pub scope: Option<String>,
}

/// Stable marker prefixed onto OneDrive refresh errors when Microsoft says the refresh token is dead (#1189).
pub const ONEDRIVE_REAUTH_REQUIRED_MARKER: &str = "ONEDRIVE_REAUTH_REQUIRED";
pub const ONEDRIVE_DEFAULT_SCOPE: &str =
    "https://graph.microsoft.com/Files.ReadWrite.AppFolder https://graph.microsoft.com/User.Read offline_access";
pub const ONEDRIVE_REFRESH_REAUTH_ERROR_CODES: &[&str] = &[
    "invalid_grant",
    "interaction_required",
    "consent_required",
    "login_required",
];

/// Google OAuth 2.0 PKCE client (`electron/bridges/googleAuthBridge.cjs:39-105`, `GoogleDriveAdapter.ts:55-76`).
pub struct GoogleOAuthClient {
    pub(super) client: Client,
    pub(super) token_url: String,
}

impl GoogleOAuthClient {
    pub fn new() -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client()?,
            token_url: "https://oauth2.googleapis.com/token".into(),
        })
    }

    pub fn with_token_url(mut self, token_url: impl Into<String>) -> Self {
        self.token_url = token_url.into();
        self
    }

    /// Official `GoogleDriveAdapter.buildAuthUrl` (`GoogleDriveAdapter.ts:55-76`).
    pub fn build_auth_url(
        client_id: &str,
        redirect_uri: &str,
        state: &str,
        code_challenge: &str,
    ) -> String {
        let mut url = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair(
                "scope",
                "https://www.googleapis.com/auth/drive.appdata https://www.googleapis.com/auth/userinfo.profile https://www.googleapis.com/auth/userinfo.email",
            )
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256");
        url.into()
    }

    pub async fn exchange_code(
        &self,
        client_id: &str,
        client_secret: Option<&str>,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
    ) -> Result<OAuthTokenResponse, TransportError> {
        if client_id.trim().is_empty() {
            return Err(TransportError::Auth("Missing Google clientId".into()));
        }
        if code.trim().is_empty() {
            return Err(TransportError::Auth("Missing authorization code".into()));
        }
        if code_verifier.trim().is_empty() {
            return Err(TransportError::Auth("Missing codeVerifier".into()));
        }
        if redirect_uri.trim().is_empty() {
            return Err(TransportError::Auth("Missing redirectUri".into()));
        }
        let mut form = vec![
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", code_verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
        ];
        if let Some(secret) = client_secret.filter(|s| !s.trim().is_empty()) {
            form.push(("client_secret", secret));
        }
        let resp = self
            .client
            .post(&self.token_url)
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            return Err(TransportError::Auth(format!(
                "Google token exchange failed: {} - {}",
                status.as_u16(),
                text
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid Google token JSON: {e}")))?;
        let access_token = data
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing access_token".into()))?
            .to_string();
        let expires_in = data.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        Ok(OAuthTokenResponse {
            access_token,
            refresh_token: data
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            expires_at_ms: Utc::now().timestamp_millis() + expires_in * 1000,
            token_type: data
                .get("token_type")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            scope: data
                .get("scope")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }

    pub async fn refresh_token(
        &self,
        client_id: &str,
        client_secret: Option<&str>,
        refresh_token: &str,
    ) -> Result<OAuthTokenResponse, TransportError> {
        if client_id.trim().is_empty() {
            return Err(TransportError::Auth("Missing Google clientId".into()));
        }
        if refresh_token.trim().is_empty() {
            return Err(TransportError::Auth("Missing refreshToken".into()));
        }
        let mut form = vec![
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ];
        if let Some(secret) = client_secret.filter(|s| !s.trim().is_empty()) {
            form.push(("client_secret", secret));
        }
        let resp = self
            .client
            .post(&self.token_url)
            .header(ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            return Err(TransportError::Auth(format!(
                "Google token refresh failed: {} - {}",
                status.as_u16(),
                text
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid Google refresh JSON: {e}")))?;
        let access_token = data
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing access_token".into()))?
            .to_string();
        let expires_in = data.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        Ok(OAuthTokenResponse {
            access_token,
            refresh_token: Some(refresh_token.to_string()),
            expires_at_ms: Utc::now().timestamp_millis() + expires_in * 1000,
            token_type: data
                .get("token_type")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            scope: data
                .get("scope")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }
}

/// PKCE S256 challenge + CSRF state for OAuth 2.0 browser flows (`GoogleDriveAdapter.ts` / `OneDriveAdapter.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkceChallenge {
    pub code_verifier: String,
    pub code_challenge: String,
    pub state: String,
}

/// Generate a cryptographically random PKCE S256 verifier/challenge pair and CSRF state.
pub fn generate_pkce_challenge() -> PkceChallenge {
    use base64::Engine as _;
    let mut verifier_bytes = [0u8; 32];
    verifier_bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    verifier_bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    let code_verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(verifier_bytes);
    let digest = Sha256::digest(code_verifier.as_bytes());
    let code_challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    let mut state_bytes = [0u8; 16];
    state_bytes.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    let state = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(state_bytes);
    PkceChallenge {
        code_verifier,
        code_challenge,
        state,
    }
}

/// Microsoft OneDrive OAuth 2.0 PKCE client (`electron/bridges/onedriveAuthBridge.cjs:50-120`).
pub struct OneDriveOAuthClient {
    pub(super) client: Client,
    pub(super) token_url: String,
}

impl OneDriveOAuthClient {
    pub fn new() -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client()?,
            token_url: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token".into(),
        })
    }

    pub fn with_token_url(mut self, token_url: impl Into<String>) -> Self {
        self.token_url = token_url.into();
        self
    }

    /// Official `OneDriveAdapter.buildAuthUrl` (`OneDriveAdapter.ts:104-125`).
    pub fn build_auth_url(
        client_id: &str,
        redirect_uri: &str,
        state: &str,
        code_challenge: &str,
    ) -> String {
        let mut url = url::Url::parse(
            "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize",
        )
        .unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", ONEDRIVE_DEFAULT_SCOPE)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state)
            .append_pair("response_mode", "query")
            .append_pair("prompt", "consent");
        url.into()
    }

    pub async fn exchange_code(
        &self,
        client_id: &str,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
        scope: Option<&str>,
    ) -> Result<OAuthTokenResponse, TransportError> {
        if client_id.trim().is_empty() {
            return Err(TransportError::Auth("Missing OneDrive clientId".into()));
        }
        if code.trim().is_empty() {
            return Err(TransportError::Auth("Missing authorization code".into()));
        }
        if code_verifier.trim().is_empty() {
            return Err(TransportError::Auth("Missing codeVerifier".into()));
        }
        if redirect_uri.trim().is_empty() {
            return Err(TransportError::Auth("Missing redirectUri".into()));
        }
        let scope = scope
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(ONEDRIVE_DEFAULT_SCOPE);
        let resp = self
            .client
            .post(&self.token_url)
            .header(ACCEPT, "application/json")
            .form(&[
                ("client_id", client_id),
                ("code", code),
                ("code_verifier", code_verifier),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri),
                ("scope", scope),
            ])
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            return Err(TransportError::Auth(format!(
                "OneDrive token exchange failed: {} - {}",
                status.as_u16(),
                text
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid OneDrive token JSON: {e}")))?;
        let access_token = data
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing access_token".into()))?
            .to_string();
        let expires_in = data.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        Ok(OAuthTokenResponse {
            access_token,
            refresh_token: data
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            expires_at_ms: Utc::now().timestamp_millis() + expires_in * 1000,
            token_type: data
                .get("token_type")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            scope: data
                .get("scope")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }

    pub async fn refresh_token(
        &self,
        client_id: &str,
        refresh_token: &str,
        scope: Option<&str>,
    ) -> Result<OAuthTokenResponse, TransportError> {
        if client_id.trim().is_empty() {
            return Err(TransportError::Auth("Missing OneDrive clientId".into()));
        }
        if refresh_token.trim().is_empty() {
            return Err(TransportError::Auth("Missing refreshToken".into()));
        }
        let scope = scope
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(ONEDRIVE_DEFAULT_SCOPE);
        let resp = self
            .client
            .post(&self.token_url)
            .header(ACCEPT, "application/json")
            .form(&[
                ("client_id", client_id),
                ("refresh_token", refresh_token),
                ("grant_type", "refresh_token"),
                ("scope", scope),
            ])
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        if !status.is_success() {
            let parsed = serde_json::from_str::<Value>(&text).ok();
            let err_code = parsed
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let desc = parsed
                .as_ref()
                .and_then(|v| v.get("error_description").or_else(|| v.get("error")))
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| status.as_u16().to_string());
            if ONEDRIVE_REFRESH_REAUTH_ERROR_CODES.contains(&err_code) {
                return Err(TransportError::Auth(format!(
                    "{ONEDRIVE_REAUTH_REQUIRED_MARKER}: OneDrive session expired, please reconnect. ({desc})"
                )));
            }
            return Err(TransportError::Auth(format!(
                "OneDrive token refresh failed: {desc}"
            )));
        }
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid OneDrive refresh JSON: {e}")))?;
        let access_token = data
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing access_token".into()))?
            .to_string();
        let rotated = data
            .get("refresh_token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(refresh_token)
            .to_string();
        let expires_in = data.get("expires_in").and_then(Value::as_i64).unwrap_or(0);
        Ok(OAuthTokenResponse {
            access_token,
            refresh_token: Some(rotated),
            expires_at_ms: Utc::now().timestamp_millis() + expires_in * 1000,
            token_type: data
                .get("token_type")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            scope: data
                .get("scope")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }
}

