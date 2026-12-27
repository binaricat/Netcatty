//! Unified state & dispatcher for all 7 non-Hosts Vault subpages:
//! Keychain, Proxies, Port Forwarding, Scripts/Snippets, Notes, Known Hosts, Logs.

use crate::chrome::vault::keychain::{KeychainAction, KeychainState};
use crate::chrome::vault::known_hosts::{KnownHostsAction, KnownHostsState};
use crate::chrome::vault::logs::{ConnectionLogsAction, ConnectionLogsState};
use crate::chrome::vault::notes::{NotesAction, NotesState};
use crate::chrome::vault::port_forwarding::{PortForwardAction, PortForwardingState};
use crate::chrome::vault::proxies::{ProxiesAction, ProxiesState};
use crate::chrome::vault::snippets::{SnippetsAction, SnippetsState};

#[derive(Debug, Clone, Default)]
pub struct VaultSubpagesState {
    pub keychain: KeychainState,
    pub proxies: ProxiesState,
    pub port_forwarding: PortForwardingState,
    pub snippets: SnippetsState,
    pub notes: NotesState,
    pub known_hosts: KnownHostsState,
    pub logs: ConnectionLogsState,
}

#[derive(Debug, Clone)]
pub enum VaultSubpageAction {
    Keychain(KeychainAction),
    Proxies(ProxiesAction),
    PortForward(PortForwardAction),
    Snippets(SnippetsAction),
    Notes(NotesAction),
    KnownHosts(KnownHostsAction),
    Logs(ConnectionLogsAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultSubpageEffect {
    ConnectHost(String),
    CreateHostFromKnown { hostname: String, port: u16 },
}

impl VaultSubpagesState {
    /// Dismiss any open dropdown/popover across all 7 Vault subpages.
    /// Returns `true` if at least one popover was closed.
    #[allow(dead_code)]
    pub fn close_all_popovers(&mut self) -> bool {
        let mut closed = false;
        if self.keychain.aside_menu_open || self.keychain.new_key_menu_open
            || self.keychain.context_menu.is_some()
            || self.keychain.draft_identity_cred_popover_open
        {
            self.keychain.aside_menu_open = false;
            self.keychain.new_key_menu_open = false;
            self.keychain.context_menu = None;
            self.keychain.draft_identity_cred_popover_open = false;
            closed = true;
        }
        if self.port_forwarding.new_menu_open
            || self.port_forwarding.rule_menu.is_some()
            || self.port_forwarding.list_menu.is_some()
        {
            self.port_forwarding.apply(PortForwardAction::ClosePopovers);
            closed = true;
        }
        if self.snippets.new_menu_open {
            self.snippets.new_menu_open = false;
            closed = true;
        }
        closed |= self.known_hosts.cert_menu.take().is_some();
        if self.notes.mode_menu_open
            || self.notes.export_menu_open
            || self.notes.row_menu_note_id.is_some()
            || self.notes.heading_menu_open
            || self.notes.typography_menu_open
        {
            self.notes.apply(NotesAction::ClosePopovers);
            closed = true;
        }
        closed
    }

    pub fn apply(&mut self, action: VaultSubpageAction) -> Option<VaultSubpageEffect> {
        match action {
            VaultSubpageAction::Keychain(a) => {
                self.keychain.apply(a);
                None
            }
            VaultSubpageAction::Proxies(a) => {
                self.proxies.apply(a);
                None
            }
            VaultSubpageAction::PortForward(a) => {
                self.port_forwarding.apply(a);
                None
            }
            VaultSubpageAction::Snippets(a) => {
                self.snippets.apply(a);
                None
            }
            VaultSubpageAction::Notes(a) => self
                .notes
                .apply(a)
                .map(VaultSubpageEffect::ConnectHost),
            VaultSubpageAction::KnownHosts(a) => {
                self.known_hosts
                    .apply(a)
                    .map(|(hostname, port)| VaultSubpageEffect::CreateHostFromKnown {
                        hostname,
                        port,
                    })
            }
            VaultSubpageAction::Logs(a) => {
                self.logs.apply(a);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::VaultSubpagesState;

    #[test]
    fn vault_subpages_default_contains_zero_demo_fixtures() {
        let sub = VaultSubpagesState::default();
        assert!(sub.keychain.keys.is_empty());
        assert!(sub.keychain.key_certificates.is_empty());
        assert!(sub.keychain.identities.is_empty());
        assert!(sub.proxies.profiles.is_empty());
        assert!(sub.port_forwarding.rules.is_empty());
        assert!(sub.snippets.packages.is_empty());
        assert!(sub.snippets.items.is_empty());
        assert!(sub.snippets.shell_history.is_empty());
        assert!(sub.notes.notes.is_empty());
        assert!(sub.notes.groups.is_empty());
        assert!(sub.known_hosts.ssh_hosts.is_empty());
        assert!(sub.known_hosts.rd_certs.is_empty());
        assert!(sub.logs.logs.is_empty());
    }

    #[test]
    fn close_all_popovers_dismisses_every_subpage_menu() {
        let mut sub = VaultSubpagesState::default();
        assert!(!sub.close_all_popovers());
        sub.keychain.new_key_menu_open = true;
        sub.port_forwarding.new_menu_open = true;
        sub.snippets.new_menu_open = true;
        sub.notes.mode_menu_open = true;
        sub.notes.heading_menu_open = true;
        assert!(sub.close_all_popovers());
        assert!(!sub.keychain.new_key_menu_open);
        assert!(!sub.port_forwarding.new_menu_open);
        sub.port_forwarding.apply(super::PortForwardAction::OpenRuleMenu("fixture".into(), Default::default()));
        assert!(sub.close_all_popovers());
        assert!(sub.port_forwarding.rule_menu.is_none());
        assert!(!sub.snippets.new_menu_open);
        assert!(!sub.notes.mode_menu_open);
        assert!(!sub.notes.heading_menu_open);
    }
}
