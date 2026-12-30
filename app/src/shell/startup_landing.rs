//! Cold start only. Restored tabs, new windows and explicit launch requests win.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum StartupLanding {
    #[default]
    Initial,
    Discovering,
    Ready,
    Done,
}

impl NetcattyShell {
    pub(super) fn cancel_startup_landing(&mut self) {
        self.startup_landing = StartupLanding::Done;
    }

    fn may_open_startup_terminal(&self) -> bool {
        self.window_role == ShellWindowRole::Primary
            && !self.is_quitting
            && self.tabs.is_empty()
            && self.restored_workspaces.is_empty()
            && self.pending_deep_links.is_empty()
            && self.active_tab_id == VAULT_TAB_ID
            && self.vault_nav_section == VaultNavSection::Hosts
            && !self.quick_connect.open
            && !self.quick_switcher_open
            && self
                .settings_runtime
                .as_ref()
                .is_some_and(|sr| sr.startup_landing() == "local-terminal")
    }

    pub(crate) fn schedule_startup_landing(owner: &Entity<Self>, pending: bool, cx: &mut App) {
        owner.update(cx, |shell, cx| {
            if pending {
                shell.cancel_startup_landing();
            }
            if shell.startup_landing != StartupLanding::Initial {
                return;
            }
            if !shell.may_open_startup_terminal() {
                shell.cancel_startup_landing();
                return;
            }
            shell.startup_landing = StartupLanding::Discovering;
            // Resolve saved shell identifiers through the same cache as the regular
            // "Local terminal" action. Keep the window free to receive native URL events.
            cx.spawn(async move |owner, cx| {
                cx.background_executor()
                    .spawn(async {
                        netcatty_transport::local_pty::discover_local_shells();
                    })
                    .await;
                let _ = owner.update(cx, |shell, cx| {
                    if shell.startup_landing == StartupLanding::Discovering {
                        shell.startup_landing = StartupLanding::Ready;
                        shell.finish_startup_landing(cx);
                    }
                });
            })
            .detach();
        });
    }

    pub(super) fn finish_startup_landing(&mut self, cx: &mut Context<Self>) {
        if self.startup_landing != StartupLanding::Ready || self.app_locked {
            return;
        }
        self.cancel_startup_landing();
        if self.may_open_startup_terminal() {
            self.start_local_tab(None, cx);
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "startup_landing_tests.rs"]
mod tests;
