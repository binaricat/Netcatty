use super::*;
use netcatty_domain::models::ProxyType;
use netcatty_transport::types::{ProxyConfig, ProxyKind};

impl NetcattyShell {
    /// Resolve secrets just before connecting. The effective host already contains
    /// group overrides, but host and profile secrets can still be local references.
    pub(in crate::shell) fn connection_proxy(
        &self,
        host: &Host,
    ) -> Result<Option<ProxyConfig>, String> {
        self.route_proxy(host, false)
    }

    pub(super) fn route_proxy(
        &self,
        host: &Host,
        gateway_proxy: bool,
    ) -> Result<Option<ProxyConfig>, String> {
        if host.direct_proxy == Some(true) {
            return Ok(None);
        }
        let vault = self.vault_runtime.as_ref();
        let profile = host
            .proxy_profile_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(|id| {
                vault
                    .and_then(|v| v.payload().proxy_profiles.iter().find(|p| p.id == id))
                    .ok_or("Saved proxy is missing. Open host settings and select a valid proxy.")
            })
            .transpose()?;
        let Some(proxy) = profile.map(|p| &p.config).or(host.proxy_config.as_ref()) else {
            return Ok(None);
        };
        // Ambient defaults and unsaved test routes need not occur in the saved
        // host graph. Validate the actual selection before interpreting its type.
        let selected = Host { proxy_config: Some(proxy.clone()), ..Default::default() };
        if let Some(reason) = selected.desktop_execution_error() {
            return Err(reason.into());
        }
        // Preserve VPN requirements until the complete jump route is known.
        let gateway_proxy = gateway_proxy && proxy.kind != ProxyType::OpenVpn;
        let unavailable = "Unlock or update the credentials for this proxy.";
        let identity_id = proxy.identity_id.as_deref().filter(|id| !id.is_empty());
        let (username, password) = if let Some(id) = identity_id {
            let vault = vault.ok_or(unavailable)?;
            let identity = vault
                .payload()
                .identities
                .iter()
                .find(|i| i.id == id)
                .ok_or(unavailable)?;
            (
                Some(identity.username.clone()),
                vault.identity_password(identity).map_err(|_| unavailable)?,
            )
        } else if gateway_proxy {
            // No manual proxy secret is needed for the unused fallback.
            return Ok(None);
        } else {
            let password = if let Some(profile) = profile {
                vault
                    .ok_or(unavailable)?
                    .proxy_profile_password(profile)
                    .map_err(|e| e.to_string())?
            } else if proxy.extras.contains_key("gpuiHostProxyPassword") {
                vault
                    .ok_or(unavailable)?
                    .host_proxy_password(&host.id, proxy)
                    .map_err(|e| e.to_string())?
            } else {
                proxy.password.clone()
            };
            (proxy.username.clone(), password)
        };
        let username = username
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        if (identity_id.is_some()
            && (username.is_none() || password.as_deref().is_none_or(str::is_empty)))
            || crate::chrome::vault::proxies::is_encrypted_credential_placeholder(
                password.as_deref(),
            )
        {
            return Err(unavailable.into());
        }
        // Saved identity references must still resolve, even on a jump route.
        if gateway_proxy {
            return Ok(None);
        }
        let kind = match proxy.kind {
            ProxyType::Http => ProxyKind::Http,
            ProxyType::Socks5 => ProxyKind::Socks5,
            ProxyType::OpenVpn => ProxyKind::OpenVpn,
            ProxyType::Command => ProxyKind::Command,
        };
        let invalid = match kind {
            ProxyKind::OpenVpn => profile.is_none(),
            ProxyKind::Command => proxy
                .command
                .as_deref()
                .is_none_or(|value| value.trim().is_empty()),
            _ => proxy.host.trim().is_empty() || proxy.port == 0,
        };
        if invalid {
            return Err("Incomplete proxy configuration. Check the proxy settings.".into());
        }
        Ok(Some(ProxyConfig {
            kind,
            host: if kind == ProxyKind::OpenVpn {
                vault.ok_or(unavailable)?.openvpn_path(profile.ok_or(unavailable)?)
                    .map_err(|e| e.to_string())?
                    .ok_or("Select a local .ovpn file in the saved OpenVPN profile.")?
            } else {
                proxy.host.clone()
            },
            port: proxy.port,
            command: proxy.command.clone(),
            username,
            password,
        }))
    }
}
