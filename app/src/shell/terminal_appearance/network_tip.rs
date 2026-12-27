use super::*;
use crate::chrome::overlays::{toast_error, toast_success};
use netcatty_domain::protocol::{NETWORK_DEVICE_TIP_PREFIX, suggest_network_device_mode};
use netcatty_terminal::{backend::SessionStatus, view::NetworkTipAction};

impl NetcattyShell {
    pub(in crate::shell) fn network_device_tip(
        &mut self,
        session: Entity<TerminalSessionEntity>,
        action: NetworkTipAction,
        cx: &mut Context<Self>,
    ) {
        use NetworkTipAction::*;
        let s = session.read(cx);
        if self.app_locked
            || s.status != SessionStatus::Connected
            || s.is_ephemeral
            || s.ephemeral_host
            || s.protocol != "ssh"
        {
            return;
        }
        let Some(id) = s.host_id.clone() else { return };
        if self
            .workspace_controller
            .sessions
            .get_session(&s.session_id)
            .as_ref()
            != Some(&session)
        {
            return;
        }
        if action == Show && s.network_tip_visible.is_some()
            || action != Show && s.network_tip_visible != Some(true)
        {
            return;
        }
        let eligible = s.network_tip_eligible
            && self
                .vault_runtime
                .as_ref()
                .is_some_and(|v| v.find_domain_host(&id).is_some());
        let show = if action == Show && eligible {
            self.claim_device_tip(&id).unwrap_or_else(|e| {
                toast_error(e.to_string(), None);
                false
            })
        } else {
            false
        };
        session.update(cx, |s, cx| {
            s.network_tip_visible = Some(show);
            cx.notify()
        });
        if action != Enable || !eligible {
            return;
        }
        let s = session.read(cx);
        let Some(host) = self
            .terminal_interaction_host("", &id, s.ssh_transport.as_ref())
            .filter(suggest_network_device_mode)
        else {
            return;
        };
        if s.network_target
            .as_ref()
            .is_some_and(|endpoint| *endpoint != Self::terminal_host_endpoint(&host))
        {
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        match vault.enable_network_device(&host) {
            Ok(true) => {
                if let Some(saved) = vault.find_domain_host(&id).cloned() {
                    self.refresh_host_terminal_appearance(&saved, cx);
                    let name = [&saved.label, &saved.hostname, &id]
                        .into_iter()
                        .find(|x| !x.is_empty())
                        .unwrap_or(&id);
                    toast_success(
                        netcatty_ui::i18n::Messages::current(cx)
                            .format("terminal.networkDevice.tip.enabled", &[("host", name)]),
                        None,
                    );
                }
            }
            Ok(false) => {}
            Err(e) => {
                toast_error(e.to_string(), None);
            }
        }
        cx.notify()
    }

    // One device-local marker per saved host. The settings lock serializes
    // claims across separate windows, including simultaneous first renders.
    fn claim_device_tip(&mut self, id: &str) -> Result<bool, netcatty_domain::error::DomainError> {
        let Some(rt) = self.settings_runtime.as_mut() else {
            return Ok(false);
        };
        let key = format!("{NETWORK_DEVICE_TIP_PREFIX}{id}");
        if rt.local_ui::<bool>(&key) == Some(true) {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        if netcatty_domain::FileVaultStore::desktop_network_device_tip_seen(rt.root_dir(), id)? {
            return Ok(false);
        }
        let mut claimed = false;
        rt.update_local_ui::<bool>(&key, |seen| {
            claimed = !*seen;
            *seen = true;
        })?;
        Ok(claimed)
    }
}
