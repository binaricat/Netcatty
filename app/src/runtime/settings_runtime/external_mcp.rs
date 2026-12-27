//! Shared startup, settings and quick-control path. Re-read the privacy policy
//! from disk before accepting even the first external client.
use super::*;
use netcatty_transport::external_mcp_loopback::HttpPreferences;
use netcatty_transport::external_mcp_loopback::{ExternalMcpConfig, ExternalMcpMode, shared};

const MODE: &str = "netcatty_ai_external_mcp_mode_v1";
const IDLE: &str = "netcatty_ai_external_mcp_idle_timeout_minutes_v1";

#[cfg(unix)]
const CLIENT_PROFILE: &str = "external_mcp_stdio_profile";

const HTTP: &str = "netcatty_ai_external_mcp_http";

impl SettingsRuntime {
    pub(crate) fn http_preferences(&self) -> HttpPreferences {
        self.local_ui(HTTP).unwrap_or_default()
    }

    // Match Electron's empty-profile draft without widening the listener
    // default for old profiles or malformed serialized preferences.
    pub(crate) fn http_listen_draft(&self, saved: &HttpPreferences) -> String {
        if !saved.allow_custom_bind && self.local_ui::<serde_json::Value>(HTTP).is_none() {
            "0.0.0.0".into()
        } else {
            saved.listen_address.clone()
        }
    }

    #[cfg(unix)]
    pub(crate) fn client_profile(&self) -> Option<uuid::Uuid> {
        self.local_ui::<String>(CLIENT_PROFILE)?.parse().ok()
    }

    // Do not activate discovery on dialog open or during status checks.
    #[cfg(unix)]
    pub(crate) fn enable_client_profile(&mut self, id: uuid::Uuid, handle: &tokio::runtime::Handle) -> Result<(), String> {
        let stored = self.update_local_ui::<String>(CLIENT_PROFILE, |value| {
            if value.parse::<uuid::Uuid>().is_err() { *value = id.to_string(); }
        }).map_err(|e| e.to_string())?;
        if stored != id.to_string() { return Err("ai.toolSettings.conflict".into()); }
        if shared().is_running() {
            shared().register_client_profile(id, handle).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn start_external_mcp(&self, handle: &tokio::runtime::Handle) -> Result<(), String> {
        let server = shared();
        handle.block_on(server.start_with_config(self.external_mcp_config()))?;
        if let Err(e) = handle.block_on(server.configure_http(&self.http_preferences())) {
            server.stop();
            return Err(e.to_string());
        }
        #[cfg(unix)]
        if let Some(id) = self.client_profile() {
            if let Err(e) = server.register_client_profile(id, handle) {
                server.stop();
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    pub(crate) fn apply_mcp_http(
        &mut self,
        before: &HttpPreferences,
        next: &HttpPreferences,
        handle: &tokio::runtime::Handle,
    ) -> Result<(), String> {
        let mut changed = false;
        let result = self.try_update_envelope(|env| {
            let current: HttpPreferences = env
                .local_ui
                .get(HTTP)
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            if &current != before {
                return Err(DomainError::Storage("ai.toolSettings.conflict".into()));
            }
            handle
                .block_on(shared().configure_http(next))
                .map_err(|e| DomainError::Storage(if e.kind() == std::io::ErrorKind::AddrInUse {
                    "ai.externalMcp.http.portInUse".into()
                } else {
                    e.to_string()
                }))?;
            changed = true;
            env.local_ui.insert(HTTP.into(), serde_json::json!(next));
            Ok(())
        });
        if let Err(error) = result {
            if changed && handle.block_on(shared().configure_http(before)).is_err() {
                // Never leave a listener enabled after failing to commit its settings.
                shared().stop();
            }
            return Err(match error {
                DomainError::Storage(msg) => msg,
                other => other.to_string(),
            });
        }
        Ok(())
    }

    pub(crate) fn external_mcp_config(&self) -> ExternalMcpConfig {
        ExternalMcpConfig {
            silent_sessions: self.mcp_silent(),
            mode: self.local_ui(MODE).unwrap_or_default(),
            idle_timeout_ms: self.local_ui::<u64>(IDLE).unwrap_or(10).clamp(1, 1440) * 60_000,
            ..Default::default()
        }
    }

    pub(crate) fn set_mcp_availability(
        &mut self,
        mode: Option<ExternalMcpMode>,
        minutes: Option<u32>,
    ) -> Result<(), DomainError> {
        self.update_envelope(|env| {
            if let Some(mode) = mode {
                env.local_ui.insert(MODE.into(), serde_json::json!(mode));
            }
            if let Some(minutes) = minutes {
                env.local_ui
                    .insert(IDLE.into(), minutes.clamp(1, 1440).into());
            }
            // An expired temporary listener must not come back on restart.
            env.settings.external_mcp_enabled = shared().is_running();
        })?;
        let config = self.external_mcp_config();
        shared().update_availability(config.mode, config.idle_timeout_ms);
        Ok(())
    }

    pub(crate) fn toggle_external_mcp(
        &mut self,
        handle: &tokio::runtime::Handle,
    ) -> Result<bool, String> {
        let server = shared();
        let next = !server.is_running();
        if !next {
            server.stop();
        } else {
            let current =
                Self::open_in_dir(self.root_dir().to_owned()).map_err(|e| e.to_string())?;
            let result = current
                .publish_ai_privacy()
                .and_then(|()| current.start_external_mcp(handle));
            if let Err(error) = result {
                if current.settings().external_mcp_enabled {
                    self.update_settings(|s| s.external_mcp_enabled = false)
                        .map_err(|e| e.to_string())?;
                }
                return Err(error);
            }
        }
        if let Err(error) = self.update_settings(|s| s.external_mcp_enabled = next) {
            server.stop();
            return Err(error.to_string());
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mcp_availability_survives_restart_without_enabling_an_inactive_server() {
        let dir = tempfile::tempdir().unwrap();
        let open = || SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
        let mut settings = open();
        let initial = settings.external_mcp_config();
        assert_eq!(initial.mode, ExternalMcpMode::Temporary);
        assert_eq!(initial.idle_timeout_ms, 600_000);
        settings
            .set_mcp_availability(Some(ExternalMcpMode::Persistent), Some(0))
            .unwrap();
        let saved = open().external_mcp_config();
        assert_eq!(saved.mode, ExternalMcpMode::Persistent);
        assert_eq!(saved.idle_timeout_ms, 60_000);
        assert_eq!(
            open().settings().external_mcp_enabled,
            shared().is_running()
        );
        settings
            .set_mcp_availability(Some(ExternalMcpMode::Temporary), Some(2000))
            .unwrap();
        assert_eq!(open().external_mcp_config().idle_timeout_ms, 86_400_000);
    }
}

const SILENT: &str = "netcatty_ai_external_mcp_silent_sessions_v1";
const SESSION_IDLE: &str = "netcatty_ai_session_idle_timeout_minutes_v1";
const FOCUS: &str = "netcatty_ai_external_mcp_focus_on_host_open_v1";
const ALERT: &str = "netcatty_ai_external_mcp_approval_alert_v1";

impl SettingsRuntime {
    pub(crate) fn mcp_silent(&self) -> bool {
        self.local_ui(SILENT).unwrap_or(false)
    }

    pub(crate) fn set_mcp_silent(&mut self, value: bool) -> Result<(), DomainError> {
        self.update_local_ui(SILENT, |v| *v = value).map(drop)
    }

    pub(crate) fn ai_session_idle_minutes(&self) -> u32 {
        self.local_ui::<i64>(SESSION_IDLE)
            .unwrap_or(480)
            .clamp(1, 1440) as u32
    }

    pub(crate) fn set_ai_session_idle_minutes(&mut self, minutes: u32) -> Result<(), DomainError> {
        self.update_local_ui(SESSION_IDLE, |v| *v = minutes.clamp(1, 1440))
            .map(drop)
    }

    pub(crate) fn mcp_focus(&self) -> bool {
        self.local_ui(FOCUS).unwrap_or(true)
    }

    pub(crate) fn mcp_alert(&self) -> &'static str {
        match self.local_ui::<String>(ALERT).as_deref() {
            Some("always") => "always",
            Some("off") => "off",
            _ => "unfocused",
        }
    }

    pub(crate) fn set_mcp_focus(&mut self, focus: bool) -> Result<(), DomainError> {
        self.update_local_ui(FOCUS, |value| *value = focus)
            .map(drop)
    }

    pub(crate) fn set_mcp_alert(&mut self, mode: &str) -> Result<(), DomainError> {
        self.update_local_ui(ALERT, |value| *value = mode.to_string())
            .map(drop)
    }
}
