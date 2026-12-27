use super::*;
use netcatty_domain::models::settings::{
    DesktopRestoreSource, SessionDesktopCompanion, SessionRestoreTab,
};
use netcatty_domain::remote_desktop::{DEFAULT_RDP_PORT, DEFAULT_VNC_PORT};

/// Remember the original endpoint separately from the current Vault host.
/// A companion is always resolved against the current SSH host, not a
/// transient desktop protocol override from the tab.
#[derive(Clone)]
pub(in crate::shell) struct DesktopSessionTarget {
    source: DesktopRestoreSource,
    pub(super) copied: bool,
}

impl DesktopSessionTarget {
    pub(in crate::shell) fn new(
        entry: &HostEntry,
        port: u16,
        kind: WorkTabKind,
        resolved: Option<&Host>,
    ) -> Self {
        let companion = resolved.and_then(|host| {
            let protocol = kind.remote_desktop_protocol()?;
            if host
                .protocol
                .as_ref()
                .is_some_and(|p| p.as_str() == protocol.as_str())
            {
                return None;
            }
            SessionDesktopCompanion::from_host(protocol.as_str(), host)
        });
        Self {
            source: DesktopRestoreSource {
                target: SessionNetworkTarget {
                    hostname: entry.hostname.clone(),
                    username: companion
                        .as_ref()
                        .and_then(|c| c.username())
                        .unwrap_or(&entry.username)
                        .to_owned(),
                    port: Some(port),
                },
                companion,
                require_fresh_connection: false,
            },
            copied: false,
        }
    }

    pub(in crate::shell) fn workspace_source(&self) -> DesktopRestoreSource {
        self.source.clone()
    }

    pub(in crate::shell) fn clone_source(&self) -> Option<DesktopRestoreSource> {
        (self.copied || self.source.companion.is_some()).then(|| self.source.clone())
    }

    pub(in crate::shell) fn restore_clone(tab: &SessionRestoreTab) -> Option<Self> {
        let mut target = tab.network_target.clone()?;
        let companion = tab
            .desktop_companion
            .clone()
            .filter(|c| c.protocol() == tab.protocol);
        target.port = target
            .port
            .or(tab.selected_port)
            .or_else(|| companion.as_ref()?.port());
        Some(Self {
            source: DesktopRestoreSource {
                require_fresh_connection: tab.require_fresh_connection,
                target,
                companion,
            },
            copied: true,
        })
    }

    pub(super) fn allow_ssh_reuse(&self) -> bool {
        !self.source.require_fresh_connection
    }

    pub(super) fn mark_copy(&mut self, fresh: bool) {
        self.copied = true;
        self.source.require_fresh_connection = fresh;
    }

    pub(in crate::shell) fn is_companion(&self) -> bool {
        self.source.companion.is_some()
    }

    pub(super) fn resolve(
        &self,
        tab: &WorkTabItem,
        id: &str,
        current: Option<Host>,
    ) -> Option<Host> {
        let protocol = tab.kind.remote_desktop_protocol()?;
        let target = &self.source.target;
        let Some(mut host) = current else {
            // No Vault identity: use the captured address directly, never a saved
            // tunnel, auth reference, shared path or credentials from a deleted host.
            return Some(Host {
                id: id.to_owned(),
                label: tab.title.clone(),
                hostname: target.hostname.clone(),
                username: target.username.clone(),
                protocol: Some(crate::runtime::vault_runtime::ui_proto_to_domain(protocol)),
                port: Some(target.port.unwrap_or(if protocol == HostProtocol::Rdp {
                    DEFAULT_RDP_PORT
                } else {
                    DEFAULT_VNC_PORT
                })),
                ..Host::default()
            });
        };
        if let Some(config) = self
            .source
            .companion
            .as_ref()
            .filter(|c| c.protocol() == protocol.as_str())
        {
            config.apply(&mut host, target.port);
        } else {
            host.protocol = Some(crate::runtime::vault_runtime::ui_proto_to_domain(protocol));
            host.port = target.port.or(host.port);
        }
        Some(host)
    }
}
