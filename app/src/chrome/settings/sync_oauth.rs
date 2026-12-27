//! Cloud Sync OAuth flows wired to `netcatty-transport::sync`:
//! - GitHub Device Flow modal (`CloudSyncControls.tsx:488-554`, `CloudSyncDialogs.tsx:255-267`,
//!   `githubAuthBridge.cjs:36-90`)
//! - Google Drive & Microsoft OneDrive browser PKCE + loopback callback (`oauthBridge.cjs:348-543`,
//!   `googleAuthBridge.cjs:39-105`, `onedriveAuthBridge.cjs:50-120`)

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::models::clean_onedrive_error_message;
use netcatty_transport::sync::{
    generate_pkce_challenge, GithubDeviceFlowClient, GithubDeviceFlowPollOutcome, GoogleOAuthClient,
    OAuthLoopbackServer, OneDriveOAuthClient,
};
use netcatty_ui::prelude::*;

use super::SettingsWindowView;
use crate::theme::hsl;
use crate::tokio_bridge::TokioRuntime;
use crate::ui_bridge::to_ui_tokens;

const GITHUB_CLIENT_ID_ENV: &str = "VITE_SYNC_GITHUB_CLIENT_ID";
const GOOGLE_CLIENT_ID_ENV: &str = "VITE_SYNC_GOOGLE_CLIENT_ID";
const GOOGLE_CLIENT_SECRET_ENV: &str = "VITE_SYNC_GOOGLE_CLIENT_SECRET";
const ONEDRIVE_CLIENT_ID_ENV: &str = "VITE_SYNC_ONEDRIVE_CLIENT_ID";

fn env_or_compile_time(name: &str, compile_time: Option<&'static str>) -> String {
    std::env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| compile_time.map(str::to_string).filter(|s| !s.trim().is_empty()))
        .unwrap_or_default()
}

pub(crate) fn github_oauth_client_id() -> String {
    env_or_compile_time(GITHUB_CLIENT_ID_ENV, option_env!("VITE_SYNC_GITHUB_CLIENT_ID"))
}

pub(crate) fn google_oauth_client_id() -> String {
    env_or_compile_time(GOOGLE_CLIENT_ID_ENV, option_env!("VITE_SYNC_GOOGLE_CLIENT_ID"))
}

pub(crate) fn google_oauth_client_secret() -> Option<String> {
    let val = env_or_compile_time(
        GOOGLE_CLIENT_SECRET_ENV,
        option_env!("VITE_SYNC_GOOGLE_CLIENT_SECRET"),
    );
    (!val.is_empty()).then_some(val)
}

pub(crate) fn onedrive_oauth_client_id() -> String {
    env_or_compile_time(
        ONEDRIVE_CLIENT_ID_ENV,
        option_env!("VITE_SYNC_ONEDRIVE_CLIENT_ID"),
    )
}

/// Active GitHub Device Flow modal state (`CloudSyncControls.tsx:488-554`).
pub(crate) struct GitHubDeviceFlowState {
    pub attempt_id: u64,
    pub poll_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub is_polling: bool,
    pub copied: bool,
    pub error: Option<String>,
    pub client: Arc<GithubDeviceFlowClient>,
}

/// Active loopback browser OAuth state for Google Drive or OneDrive.
pub(crate) struct BrowserOAuthState {
    pub provider_id: &'static str,
    pub attempt_id: u64,
    pub session_id: Option<String>,
    pub server: Arc<OAuthLoopbackServer>,
}

impl SettingsWindowView {
    /// Start RFC 8628 GitHub Device Flow against either production `https://github.com` or an
    /// optional `auth_base_override` (used by local-HTTP tests).
    pub(crate) fn start_github_device_flow(
        &mut self,
        provider_idx: usize,
        auth_base_override: Option<String>,
        client_id_override: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let client_id = client_id_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(github_oauth_client_id);
        if client_id.trim().is_empty() {
            if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                p.last_error = Some(netcatty_ui::i18n::Messages::current(cx)
                    .format("cloudSync.provider.oauthMissing", &[("name", &p.name)]));
            }
            cx.notify();
            return;
        }
        let client = match GithubDeviceFlowClient::new() {
            Ok(c) => Arc::new(match auth_base_override {
                Some(base) => c.with_auth_base(base),
                None => c,
            }),
            Err(err) => {
                if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                    p.last_error = Some(err.to_string());
                }
                cx.notify();
                return;
            }
        };

        self.cancel_github_device_flow(cx);
        let attempt_id = self.state.sync_oauth_attempt_seq.wrapping_add(1);
        self.state.sync_oauth_attempt_seq = attempt_id;
        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = true;
            p.last_error = None;
        }
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.githubFlow.waiting").into();
        cx.notify();

        let client_for_start = client.clone();
        let client_id_for_start = client_id.clone();
        let start_job = TokioRuntime::spawn(cx, async move {
            client_for_start
                .start_device_flow(&client_id_for_start, Some("gist read:user"))
                .await
        });

        let task = cx.spawn_in(window, async move |this, cx| {
            let start_res = start_job.await;
            let mut poll_setup: Option<(String, String, u64, i64)> = None;
            let _ = this.update_in(cx, |view, _, cx| {
                if view.state.sync_oauth_attempt_seq != attempt_id {
                    return;
                }
                match start_res {
                    Ok(Ok(flow)) => {
                        let poll_id = format!("gh-poll-{attempt_id}");
                        view.state.sync_github_device_flow = Some(GitHubDeviceFlowState {
                            attempt_id,
                            poll_id: poll_id.clone(),
                            user_code: flow.user_code,
                            verification_uri: flow.verification_uri,
                            is_polling: true,
                            copied: false,
                            error: None,
                            client: client.clone(),
                        });
                        poll_setup = Some((
                            poll_id,
                            flow.device_code,
                            flow.interval_secs.max(1),
                            flow.expires_at_ms,
                        ));
                    }
                    Ok(Err(err)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(err.to_string());
                        }
                        view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
                    }
                    Err(join_err) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(join_err.to_string());
                        }
                    }
                }
                cx.notify();
            });

            let Some((poll_id, device_code, mut interval_secs, expires_at_ms)) = poll_setup else {
                return;
            };

            let poll_client = client.clone();
            let Ok(poll_job) = cx.update(|_, cx| {
                TokioRuntime::spawn(cx, async move {
                    loop {
                        if chrono::Utc::now().timestamp_millis() >= expires_at_ms {
                            return Ok::<_, netcatty_transport::types::TransportError>(
                                GithubDeviceFlowPollOutcome::ExpiredToken,
                            );
                        }
                        let outcome = poll_client
                            .poll_device_flow_once(&client_id, &device_code, Some(&poll_id))
                            .await?;
                        match outcome {
                            GithubDeviceFlowPollOutcome::AuthorizationPending => {
                                tokio::time::sleep(Duration::from_secs(interval_secs)).await;
                            }
                            GithubDeviceFlowPollOutcome::SlowDown {
                                interval_secs: next,
                            } => {
                                interval_secs = next.unwrap_or(interval_secs + 5).max(1);
                                tokio::time::sleep(Duration::from_secs(interval_secs)).await;
                            }
                            terminal => {
                                return Ok::<_, netcatty_transport::types::TransportError>(terminal);
                            }
                        }
                    }
                })
            }) else {
                return;
            };

            let poll_res = poll_job.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let active_matches = view
                    .state
                    .sync_github_device_flow
                    .as_ref()
                    .is_some_and(|flow| flow.attempt_id == attempt_id);
                if !active_matches {
                    return;
                }
                view.state.sync_github_device_flow = None;
                match poll_res {
                    Ok(Ok(GithubDeviceFlowPollOutcome::Authorized { access_token, .. })) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.creds.github_token = access_token.clone();
                            p.connected = true;
                            p.busy = false;
                            p.last_error = None;
                            crate::ui_bridge::UiInputRegistry::set_value(
                                "settings.sync.github.token",
                                &access_token,
                                window,
                                cx,
                            );
                        }
                        view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.connect.github.success").into();
                        view.remember_provider(provider_idx, None);
                        view.publish_sync_overview(cx);
                    }
                    Ok(Ok(GithubDeviceFlowPollOutcome::Cancelled)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                        }
                    }
                    Ok(Ok(GithubDeviceFlowPollOutcome::AccessDenied)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(netcatty_ui::i18n::Messages::current(cx).text("cloudSync.provider.denied").into());
                        }
                    }
                    Ok(Ok(GithubDeviceFlowPollOutcome::ExpiredToken)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(netcatty_ui::i18n::Messages::current(cx).text("cloudSync.provider.expired").into());
                        }
                    }
                    Ok(Ok(GithubDeviceFlowPollOutcome::Error { error, description })) => {
                        let msg = description.unwrap_or(error);
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(msg);
                        }
                    }
                    Ok(Ok(_)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                        }
                    }
                    Ok(Err(err)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(err.to_string());
                        }
                    }
                    Err(join_err) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            p.busy = false;
                            p.last_error = Some(join_err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
    }

    /// Close `GitHubDeviceFlowModal` and abort active polling (`CloudSyncDialogs.tsx:255-267`).
    pub(crate) fn cancel_github_device_flow(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.state.sync_github_device_flow.take() {
            flow.client.cancel_poll(&flow.poll_id);
        }
        self.state.sync_oauth_attempt_seq = self.state.sync_oauth_attempt_seq.wrapping_add(1);
        if let Some(p) = self.state.sync_providers.iter_mut().find(|p| p.id == "github") {
            p.busy = false;
        }
        cx.notify();
    }

    /// Start browser PKCE + loopback OAuth flow for Google Drive or Microsoft OneDrive
    /// (`oauthBridge.cjs`, `googleAuthBridge.cjs`, `onedriveAuthBridge.cjs`).
    pub(crate) fn start_browser_oauth_connect(
        &mut self,
        provider_idx: usize,
        provider_id: &'static str,
        preferred_port: Option<u16>,
        token_url_override: Option<String>,
        client_id_override: Option<String>,
        open_browser: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (client_id, client_secret) = match provider_id {
            "google" => (
                client_id_override
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(google_oauth_client_id),
                google_oauth_client_secret(),
            ),
            "onedrive" => (
                client_id_override
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(onedrive_oauth_client_id),
                None,
            ),
            _ => return,
        };
        if client_id.trim().is_empty() {
            if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                p.last_error = Some(netcatty_ui::i18n::Messages::current(cx)
                    .format("cloudSync.provider.oauthMissing", &[("name", &p.name)]));
            }
            cx.notify();
            return;
        }

        self.cancel_browser_oauth_connect(cx);
        let attempt_id = self.state.sync_oauth_attempt_seq.wrapping_add(1);
        self.state.sync_oauth_attempt_seq = attempt_id;
        let server = Arc::new(match preferred_port {
            Some(port) => OAuthLoopbackServer::with_preferred_port(port),
            None => OAuthLoopbackServer::new(),
        });
        self.state.sync_browser_oauth = Some(BrowserOAuthState {
            provider_id,
            attempt_id,
            session_id: None,
            server: server.clone(),
        });
        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = true;
            p.last_error = None;
        }
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.connect.browserContinue").into();
        cx.notify();

        let pkce = generate_pkce_challenge();
        let prep_server = server.clone();
        let prep_job = TokioRuntime::spawn(cx, async move { prep_server.prepare_callback().await });

        let task = cx.spawn_in(window, async move |this, cx| {
            let prepared = match prep_job.await {
                Ok(Ok(p)) => p,
                Ok(Err(err)) => {
                    let _ = this.update_in(cx, |view, _, cx| {
                        view.finish_browser_oauth_error(
                            attempt_id,
                            provider_idx,
                            provider_id,
                            err.to_string(),
                            cx,
                        );
                    });
                    return;
                }
                Err(join_err) => {
                    let _ = this.update_in(cx, |view, _, cx| {
                        view.finish_browser_oauth_error(
                            attempt_id,
                            provider_idx,
                            provider_id,
                            join_err.to_string(),
                            cx,
                        );
                    });
                    return;
                }
            };

            let auth_url = match provider_id {
                "google" => GoogleOAuthClient::build_auth_url(
                    &client_id,
                    &prepared.redirect_uri,
                    &pkce.state,
                    &pkce.code_challenge,
                ),
                _ => OneDriveOAuthClient::build_auth_url(
                    &client_id,
                    &prepared.redirect_uri,
                    &pkce.state,
                    &pkce.code_challenge,
                ),
            };

            let mut still_active = false;
            let _ = this.update_in(cx, |view, _, cx| {
                if let Some(flow) = view.state.sync_browser_oauth.as_mut() {
                    if flow.attempt_id == attempt_id {
                        flow.session_id = Some(prepared.session_id.clone());
                        still_active = true;
                        if open_browser {
                            cx.open_url(&auth_url);
                        }
                    }
                }
                cx.notify();
            });
            if !still_active {
                server.cancel_callback(Some(&prepared.session_id));
                return;
            }

            let session_id = prepared.session_id.clone();
            let redirect_uri = prepared.redirect_uri.clone();
            let expected_state = pkce.state.clone();
            let code_verifier = pkce.code_verifier.clone();
            let await_server = server.clone();
            let Ok(exchange_job) = cx.update(|_, cx| {
                TokioRuntime::spawn(cx, async move {
                    let cb = await_server
                        .await_callback(&session_id, Some(expected_state), Duration::from_secs(300))
                        .await?;
                    match provider_id {
                        "google" => {
                            let mut client = GoogleOAuthClient::new()?;
                            if let Some(url) = token_url_override {
                                client = client.with_token_url(url);
                            }
                            client
                                .exchange_code(
                                    &client_id,
                                    client_secret.as_deref(),
                                    &cb.code,
                                    &code_verifier,
                                    &redirect_uri,
                                )
                                .await
                        }
                        _ => {
                            let mut client = OneDriveOAuthClient::new()?;
                            if let Some(url) = token_url_override {
                                client = client.with_token_url(url);
                            }
                            client
                                .exchange_code(
                                    &client_id,
                                    &cb.code,
                                    &code_verifier,
                                    &redirect_uri,
                                    None,
                                )
                                .await
                        }
                    }
                })
            }) else {
                server.cancel_callback(Some(&prepared.session_id));
                return;
            };

            let exchange_res = exchange_job.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let matches = view
                    .state
                    .sync_browser_oauth
                    .as_ref()
                    .is_some_and(|f| f.attempt_id == attempt_id);
                if !matches {
                    return;
                }
                view.state.sync_browser_oauth = None;
                match exchange_res {
                    Ok(Ok(tokens)) => {
                        if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                            if provider_id == "google" {
                                p.creds.google_access_token = tokens.access_token.clone();
                                if let Some(ref rt) = tokens.refresh_token {
                                    p.creds.google_refresh_token = rt.clone();
                                }
                                p.creds.google_token_expires_at_ms = Some(tokens.expires_at_ms);
                                crate::ui_bridge::UiInputRegistry::set_value(
                                    "settings.sync.google.token",
                                    &tokens.access_token,
                                    window,
                                    cx,
                                );
                            } else {
                                p.creds.onedrive_access_token = tokens.access_token.clone();
                                if let Some(ref rt) = tokens.refresh_token {
                                    p.creds.onedrive_refresh_token = rt.clone();
                                }
                                p.creds.onedrive_token_expires_at_ms = Some(tokens.expires_at_ms);
                                crate::ui_bridge::UiInputRegistry::set_value(
                                    "settings.sync.onedrive.token",
                                    &tokens.access_token,
                                    window,
                                    cx,
                                );
                            }
                            p.connected = true;
                            p.busy = false;
                            p.last_error = None;
                            view.state.sync_last_status = format!("{} · {}",crate::chrome::i18n::Messages::current(cx).text("sync.connected"),p.name);
                        }
                        view.remember_provider(provider_idx, None);
                        view.publish_sync_overview(cx);
                    }
                    Ok(Err(err)) => {
                        view.finish_browser_oauth_error(
                            attempt_id,
                            provider_idx,
                            provider_id,
                            err.to_string(),
                            cx,
                        );
                    }
                    Err(join_err) => {
                        view.finish_browser_oauth_error(
                            attempt_id,
                            provider_idx,
                            provider_id,
                            join_err.to_string(),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
    }

    fn finish_browser_oauth_error(
        &mut self,
        attempt_id: u64,
        provider_idx: usize,
        provider_id: &'static str,
        raw_error: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .state
            .sync_browser_oauth
            .as_ref()
            .is_some_and(|f| f.attempt_id == attempt_id)
        {
            self.state.sync_browser_oauth = None;
        }
        let cleaned = if provider_id == "onedrive" {
            clean_onedrive_error_message(&raw_error)
        } else {
            raw_error
        };
        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = false;
            p.last_error = Some(cleaned.clone());
        }
        self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&cleaned, crate::chrome::i18n::Messages::current(cx));
        cx.notify();
    }

    /// Cancel an active Google/OneDrive loopback OAuth flow (`CloudSyncDashboardTabs.tsx:338,362`).
    pub(crate) fn cancel_browser_oauth_connect(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.state.sync_browser_oauth.take() {
            flow.server.cancel_callback(flow.session_id.as_deref());
            if let Some(p) = self
                .state
                .sync_providers
                .iter_mut()
                .find(|p| p.id == flow.provider_id)
            {
                p.busy = false;
            }
        }
        self.state.sync_oauth_attempt_seq = self.state.sync_oauth_attempt_seq.wrapping_add(1);
        cx.notify();
    }

    /// Refresh an expired Google Drive or OneDrive access token using its stored refresh token
    /// (`googleAuthBridge.cjs:76-105`, `onedriveAuthBridge.cjs:85-120`).
    pub(crate) fn refresh_oauth_provider_token(
        &mut self,
        provider_idx: usize,
        token_url_override: Option<String>,
        client_id_override: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.state.sync_providers.get_mut(provider_idx) else {
            return;
        };
        let provider_id = match p.id.as_str() {
            "google" => "google", "onedrive" => "onedrive", _ => return,
        };
        let (refresh_token, client_id, client_secret) = match provider_id {
            "google" => (
                p.creds.google_refresh_token.clone(),
                client_id_override
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(google_oauth_client_id),
                google_oauth_client_secret(),
            ),
            "onedrive" => (
                p.creds.onedrive_refresh_token.clone(),
                client_id_override
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(onedrive_oauth_client_id),
                None,
            ),
            _ => return,
        };
        if refresh_token.trim().is_empty() || client_id.trim().is_empty() {
            p.last_error = Some(netcatty_ui::i18n::Messages::current(cx).text("cloudSync.provider.reconnect").into());
            cx.notify();
            return;
        }
        p.busy = true;
        p.last_error = None;
        cx.notify();

        let refresh_job = TokioRuntime::spawn(cx, async move {
            match provider_id {
                "google" => {
                    let mut client = GoogleOAuthClient::new()?;
                    if let Some(url) = token_url_override {
                        client = client.with_token_url(url);
                    }
                    client
                        .refresh_token(&client_id, client_secret.as_deref(), &refresh_token)
                        .await
                }
                _ => {
                    let mut client = OneDriveOAuthClient::new()?;
                    if let Some(url) = token_url_override {
                        client = client.with_token_url(url);
                    }
                    client.refresh_token(&client_id, &refresh_token, None).await
                }
            }
        });

        let task = cx.spawn_in(window, async move |this, cx| {
            let res = refresh_job.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let mut refreshed = false;
                if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                    p.busy = false;
                    match res {
                        Ok(Ok(tokens)) => {
                            if provider_id == "google" {
                                p.creds.google_access_token = tokens.access_token.clone();
                                if let Some(ref rt) = tokens.refresh_token {
                                    p.creds.google_refresh_token = rt.clone();
                                }
                                p.creds.google_token_expires_at_ms = Some(tokens.expires_at_ms);
                                crate::ui_bridge::UiInputRegistry::set_value(
                                    "settings.sync.google.token",
                                    &tokens.access_token,
                                    window,
                                    cx,
                                );
                            } else {
                                p.creds.onedrive_access_token = tokens.access_token.clone();
                                if let Some(ref rt) = tokens.refresh_token {
                                    p.creds.onedrive_refresh_token = rt.clone();
                                }
                                p.creds.onedrive_token_expires_at_ms = Some(tokens.expires_at_ms);
                                crate::ui_bridge::UiInputRegistry::set_value(
                                    "settings.sync.onedrive.token",
                                    &tokens.access_token,
                                    window,
                                    cx,
                                );
                            }
                            p.last_error = None;
                            view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).format("cloudSync.task.refreshed", &[("name",&p.name)]);
                            refreshed = true;
                        }
                        Ok(Err(err)) => {
                            let raw = err.to_string();
                            let reauth_required = provider_id == "onedrive"
                                && crate::runtime::cloud_connections::is_onedrive_reauth_required(&raw);
                            let msg = if provider_id == "onedrive" {
                                clean_onedrive_error_message(&raw)
                            } else {
                                raw
                            };
                            if reauth_required {
                                p.connected = false;
                                p.creds.onedrive_access_token.clear();
                                p.creds.onedrive_refresh_token.clear();
                                p.creds.onedrive_token_expires_at_ms = None;
                                crate::ui_bridge::UiInputRegistry::set_value(
                                    "settings.sync.onedrive.token",
                                    "",
                                    window,
                                    cx,
                                );
                            }
                            p.last_error = Some(msg.clone());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&msg, crate::chrome::i18n::Messages::current(cx));
                            if reauth_required {
                                if let (Some(sr), Some(vr)) =
                                    (view.settings_runtime.as_mut(), view.vault_runtime.as_ref())
                                {
                                    let _ = crate::runtime::cloud_connections::disconnect(
                                        sr, vr, "onedrive",
                                    );
                                }
                            }
                        }
                        Err(join_err) => {
                            p.last_error = Some(join_err.to_string());
                        }
                    }
                }
                if refreshed {
                    view.remember_provider(provider_idx, None);
                }
                view.publish_sync_overview(cx);
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
    }
}

/// Render `GitHubDeviceFlowModal` (`CloudSyncControls.tsx:488-554`).
pub(super) fn render_github_device_flow_modal(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let flow = view.state.sync_github_device_flow.as_ref()?;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let user_code = flow.user_code.clone();
    let verification_uri = flow.verification_uri.clone();
    let copied = flow.copied;
    let is_polling = flow.is_polling;
    let attempt_id = flow.attempt_id;

    let dialog = NcDialog::new(
        "sync-github-device-flow-modal",
        labels.text("cloudSync.githubFlow.title"),
        &ui,
    )
    .description(labels.text("cloudSync.githubFlow.desc"))
    .width(420.0)
    .on_close(cx.listener(|v, _, _, cx| v.cancel_github_device_flow(cx)))
    .child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .child(
                div()
                    .w(px(56.0))
                    .h(px(56.0))
                    .rounded(px(RADIUS_FULL))
                    .bg(hsl(210.0, 12.0, 16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Github)
                            .size(px(28.0))
                            .text_color(gpui_kit::white()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .rounded(px(RADIUS_LG))
                    .bg(tokens.muted)
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("sync-github-user-code")
                            .debug_selector(|| "sync-github-user-code".into())
                            .font_family("JetBrains Mono")
                            .text_size(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.foreground)
                            .child(user_code.clone()),
                    )
                    .child(
                        NcButton::new("sync-github-copy-code", &ui)
                            .variant(NcButtonVariant::Ghost)
                            .size(NcButtonSize::Compact)
                            .icon(if copied {
                                IconName::Check
                            } else {
                                IconName::Copy
                            })
                            .label(if copied {
                                labels.text("cloudSync.githubFlow.copied")
                            } else {
                                labels.text("cloudSync.githubFlow.copyCode")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(user_code.clone()));
                                if let Some(flow) = this.state.sync_github_device_flow.as_mut() {
                                    flow.copied = true;
                                }
                                cx.notify();
                                let reset_task = cx.spawn_in(window, async move |this, cx| {
                                    cx.background_executor()
                                        .timer(Duration::from_secs(2))
                                        .await;
                                    let _ = this.update_in(cx, |view, _, cx| {
                                        if let Some(flow) =
                                            view.state.sync_github_device_flow.as_mut()
                                        {
                                            if flow.attempt_id == attempt_id {
                                                flow.copied = false;
                                                cx.notify();
                                            }
                                        }
                                    });
                                });
                                this.bg_tasks.push(reset_task);
                            })),
                    ),
            )
            .child(
                NcButton::new("sync-github-open-uri", &ui)
                    .variant(NcButtonVariant::Default)
                    .size(NcButtonSize::Default)
                    .full_width()
                    .icon(IconName::ExternalLink)
                    .label(labels.text("cloudSync.githubFlow.openGitHub"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.open_url(&verification_uri);
                    })),
            )
            .when(is_polling, |el| {
                el.child(
                    div()
                        .id("sync-github-polling-row")
                        .debug_selector(|| "sync-github-polling-row".into())
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .text_size(px(12.5))
                        .text_color(tokens.muted_foreground)
                        .child(
                            Icon::new(IconName::RefreshCw)
                                .size(px(14.0))
                                .text_color(tokens.muted_foreground),
                        )
                        .child(labels.text("cloudSync.githubFlow.waiting")),
                )
            }),
    );

    Some(dialog.into_any_element())
}
