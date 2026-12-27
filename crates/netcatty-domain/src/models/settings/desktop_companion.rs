//! Sanitized, protocol-specific options captured when a companion desktop opens.
//! A present empty config still denotes a companion. Credentials and directory
//! permissions are resolved outside the session snapshot.
use crate::models::{Host, RdpConfig, VncConfig};
use crate::remote_desktop::{sanitize_rdp_config, sanitize_vnc_config};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct SessionDesktopCompanion(Stored);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stored {
    Rdp(Box<RdpConfig>),
    Vnc(Box<VncConfig>),
}

impl From<Stored> for SessionDesktopCompanion {
    fn from(config: Stored) -> Self {
        Self(match config {
            Stored::Rdp(c) => Stored::Rdp(Box::new(sanitize_rdp_config(&c).unwrap_or_default())),
            Stored::Vnc(c) => Stored::Vnc(Box::new(sanitize_vnc_config(&c).unwrap_or_default())),
        })
    }
}

impl SessionDesktopCompanion {
    pub fn from_host(protocol: &str, host: &Host) -> Option<Self> {
        match protocol {
            "rdp" => {
                Some(Stored::Rdp(Box::new(host.rdp_config.clone().unwrap_or_default())).into())
            }
            "vnc" => {
                Some(Stored::Vnc(Box::new(host.vnc_config.clone().unwrap_or_default())).into())
            }
            _ => None,
        }
    }

    pub fn protocol(&self) -> &'static str {
        match &self.0 {
            Stored::Rdp(_) => "rdp",
            Stored::Vnc(_) => "vnc",
        }
    }

    pub fn port(&self) -> Option<u16> {
        match &self.0 {
            Stored::Rdp(c) => c.port,
            Stored::Vnc(c) => c.port,
        }
    }

    pub fn username(&self) -> Option<&str> {
        match &self.0 {
            Stored::Rdp(c) => c.username.as_deref(),
            Stored::Vnc(c) => c.username.as_deref(),
        }
    }

    /// TerminalLayer merges only present fields, then gives session.port
    /// precedence. Never overwrite the SSH endpoint with a desktop port.
    pub fn apply(&self, host: &mut Host, port: Option<u16>) {
        match &self.0 {
            Stored::Rdp(config) => {
                let mut merged = overlay(host.rdp_config.as_ref(), config.as_ref());
                merged.port = port.or(merged.port);
                host.rdp_config = sanitize_rdp_config(&merged);
            }
            Stored::Vnc(config) => {
                let mut merged = overlay(host.vnc_config.as_ref(), config.as_ref());
                merged.port = port.or(merged.port);
                host.vnc_config = sanitize_vnc_config(&merged);
            }
        }
    }
}

fn overlay<T>(base: Option<&T>, saved: &T) -> T
where
    T: Serialize + serde::de::DeserializeOwned + Clone,
{
    if let (Ok(Value::Object(mut base)), Ok(Value::Object(saved_fields))) =
        (serde_json::to_value(base), serde_json::to_value(saved))
    {
        base.extend(saved_fields);
        if let Ok(merged) = serde_json::from_value(Value::Object(base)) {
            return merged;
        }
    }
    saved.clone()
}

#[derive(Clone)]
pub struct DesktopRestoreSource {
    pub target: super::SessionNetworkTarget,
    pub require_fresh_connection: bool,
    pub companion: Option<SessionDesktopCompanion>,
}
