//! Optional fixed HTTP endpoint. The private, ephemeral loopback used by the
//! local agent launchers stays on localhost, even with a wildcard listener.
use super::*;
use netcatty_domain::external_mcp_http::{client_literal, literal, Literal};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpPreferences {
    pub enabled: bool,
    pub port: u16,
    pub allow_custom_bind: bool,
    pub listen_address: String,
    pub client_host: String,
}

impl Default for HttpPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            port: http_security::DEFAULT_EXTERNAL_MCP_HTTP_PORT,
            allow_custom_bind: false,
            listen_address: DEFAULT_EXTERNAL_MCP_HTTP_HOST.into(),
            client_host: String::new(),
        }
    }
}

pub(super) fn scope_index(zone: &str) -> Option<u32> {
    if zone.bytes().all(|c| c.is_ascii_digit()) {
        return zone.parse().ok().filter(|index| *index != 0);
    }
    #[cfg(any(unix, windows))]
    {
        let name = std::ffi::CString::new(zone).ok()?;
        // SAFETY: name owns a NUL-terminated string for the duration of the call.
        #[cfg(unix)]
        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        #[cfg(windows)]
        let index = unsafe {
            windows_sys::Win32::NetworkManagement::IpHelper::if_nametoindex(name.as_ptr().cast())
        };
        (index != 0).then_some(index)
    }
    #[cfg(not(any(unix, windows)))]
    None
}

impl HttpPreferences {
    fn listen(&self) -> Result<(&str, Literal<'_>), &'static str> {
        if self.port < 1024 {
            return Err("ai.externalMcp.http.invalidPort");
        }
        let host = if self.allow_custom_bind {
            self.listen_address.trim()
        } else {
            DEFAULT_EXTERNAL_MCP_HTTP_HOST
        };
        Ok((
            host,
            literal(host).ok_or("ai.externalMcp.http.invalidAddress")?,
        ))
    }

    pub fn address(&self) -> Result<SocketAddr, &'static str> {
        let (_, bind) = self.listen()?;
        let mut addr = SocketAddr::new(bind.ip, self.port);
        if let (SocketAddr::V6(v6), Some(zone)) = (&mut addr, bind.zone) {
            v6.set_scope_id(scope_index(zone).ok_or("ai.externalMcp.http.invalidAddress")?);
        }
        Ok(addr)
    }

    pub fn client_url(&self) -> Result<String, &'static str> {
        // An advertised interface name belongs to the client and need not
        // exist on this machine. Keep the original spelling in copied URLs.
        let (host, bind) = self.listen()?;
        let host = if bind.ip.is_unspecified() {
            let client = self.client_host.trim();
            if client.is_empty() {
                return Err("ai.externalMcp.http.clientHostRequired");
            }
            client_literal(client).ok_or("ai.externalMcp.http.invalidClientHost")?;
            client
        } else {
            host
        };
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        Ok(format!(
            "http://{host}:{}{EXTERNAL_MCP_HTTP_PATH}",
            self.port
        ))
    }
}

impl ExternalMcpLoopback {
    pub fn http_address(&self) -> Option<SocketAddr> {
        self.http_listener
            .read()
            .as_ref()
            .filter(|(_, token)| !token.is_cancelled())
            .map(|(addr, _)| *addr)
    }

    pub(super) fn disable_http_endpoint(&self) {
        if let Some((_, token)) = self.http_listener.write().take() {
            token.cancel();
        }
    }

    pub async fn configure_http(&self, prefs: &HttpPreferences) -> std::io::Result<()> {
        if !prefs.enabled || !self.is_running() {
            self.disable_http_endpoint();
            return Ok(());
        }
        // Reject unusable wildcard configurations before creating a listener.
        prefs
            .client_url()
            .map_err(|key| std::io::Error::new(std::io::ErrorKind::InvalidInput, key))?;
        let addr = prefs
            .address()
            .map_err(|key| std::io::Error::new(std::io::ErrorKind::InvalidInput, key))?;
        if self.http_address() == Some(addr) {
            return Ok(());
        }
        let token = self.session_cancel.read().child_token();
        // Bind first. A failed change must not destroy the working endpoint.
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| std::io::Error::new(e.kind(), format!("{addr}: {e}")))?;
        let mut slot = self.http_listener.write();
        if token.is_cancelled() || !self.is_running() {
            return Err(std::io::Error::other(
                "External MCP stopped during configuration",
            ));
        }
        if let Some((_, old)) = slot.replace((addr, token.clone())) {
            old.cancel();
        }
        self.accept_http(listener, addr, token);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_urls_require_explicit_custom_bind_and_reachable_host() {
        let mut p = HttpPreferences {
            listen_address: "::".into(),
            ..Default::default()
        };
        assert_eq!(p.client_url().unwrap(), "http://127.0.0.1:47391/mcp");
        p.allow_custom_bind = true;
        assert!(p.client_url().is_err());
        p.client_host = "::1".into();
        assert_eq!(p.client_url().unwrap(), "http://[::1]:47391/mcp");
        p.port = 10;
        assert!(p.address().is_err());
    }
}

#[cfg(test)]
mod scoped_tests {
    use super::http_security::{validate_listener_host, validate_listener_origin};
    use super::*;

    #[test]
    fn scoped_listen_and_advertised_client_use_their_own_interfaces() {
        let mut prefs = HttpPreferences {
            listen_address: "fe80::1%3".into(),
            ..Default::default()
        };
        assert_eq!(prefs.client_url().unwrap(), "http://127.0.0.1:47391/mcp");
        prefs.allow_custom_bind = true;
        let addr = prefs.address().unwrap();
        assert_eq!(addr, "[fe80::1%3]:47391".parse().unwrap());
        assert_eq!(prefs.client_url().unwrap(), "http://[fe80::1%3]:47391/mcp");
        assert!(validate_listener_host(Some("[fe80::1%3]:47391"), addr).is_ok());
        assert!(validate_listener_origin(Some("http://[fe80::1%3]:47391"), addr).is_ok());
        for host in [
            "[fe80::1%4]:47391",
            "[fe80::2%3]:47391",
            "[fe80::1%3]:47392",
            "[fe80::1%3%3]:47391",
        ] {
            assert!(validate_listener_host(Some(host), addr).is_err());
        }
        assert!(validate_listener_origin(Some("http://[fe80::1%4]:47391"), addr).is_err());
        prefs.listen_address = "::".into();
        prefs.client_host = "fe80::1%client.eth0".into();
        assert_eq!(
            prefs.client_url().unwrap(),
            "http://[fe80::1%client.eth0]:47391/mcp"
        );
        prefs.client_host = "::ffff:127.0.0.1".into();
        assert_eq!(
            prefs.client_url().unwrap(),
            "http://[::ffff:127.0.0.1]:47391/mcp"
        );
        prefs.listen_address = "fe80::2%no-such-interface-123456789".into();
        assert!(prefs.address().is_err());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn scoped_loopback_resolves_its_local_interface_by_name() {
        let interface = if cfg!(target_os = "linux") {
            "lo"
        } else {
            "lo0"
        };
        let prefs = HttpPreferences {
            allow_custom_bind: true,
            listen_address: format!("::1%{interface}"),
            ..Default::default()
        };
        let SocketAddr::V6(addr) = prefs.address().unwrap() else {
            panic!()
        };
        assert_ne!(addr.scope_id(), 0);
        assert!(addr.ip().is_loopback());
    }
}
