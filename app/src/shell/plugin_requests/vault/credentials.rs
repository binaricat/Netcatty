use super::*;
use crate::runtime::{plugin_host_views as views, vault_runtime::VaultRuntime};
use zeroize::Zeroize;

impl NetcattyShell {
    fn plugin_credential_vault(&self, cx: &App) -> Option<&VaultRuntime> {
        if self.app_locked
            || self.app_lock_runtime.read(cx).is_locked()
            || self.window_role != ShellWindowRole::Primary
        {
            return None;
        }
        let vault = self.vault_runtime.as_ref()?;
        let service = views::controller(Some(vault.root_dir()), cx)?.plugin_host_service();
        Arc::ptr_eq(&views::command_service(cx)?, &service).then_some(vault)
    }

    pub(in crate::shell::plugin_requests) fn plugin_credential_lease(
        &self,
        request: PluginRequest,
        cx: &mut Context<Self>,
    ) {
        let reference = &request.args[0];
        let Some(id) = reference["id"].as_str() else {
            return request.deny();
        };
        let Some(vault) = self.plugin_credential_vault(cx) else {
            return request.deny();
        };
        if request.ask
            || request.permission != "vault.credentials"
            || request.cancellation.is_cancelled()
            || reference["kind"] != "credential"
        {
            return request.deny();
        }
        match request.method {
            "credentials.createLease" if vault.plugin_credential_exists(id) => {
                request.authorize_credential()
            }
            // Resolve only when the broker consumes this lease. A removed
            // or ambiguous reference must no longer work even after approval.
            "credentials.resolveLease" => {
                let Some(mut value) = vault.resolve_plugin_credential(id) else {
                    return request.deny();
                };
                if request.cancellation.is_cancelled() {
                    value.zeroize();
                    request.deny();
                } else {
                    request.respond_credential(value);
                }
            }
            _ => request.deny(),
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn vault_credential_access_checks_lock_and_profile_before_lookup() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.plugin_credential_vault(cx).is_some());
            s.app_locked = true;
            assert!(s.plugin_credential_vault(cx).is_none());
            s.app_locked = false;
            s.vault_runtime =
                Some(VaultRuntime::open_in_dir(other.path().to_owned(), true).unwrap());
            assert!(s.plugin_credential_vault(cx).is_none());
            s.vault_runtime = None;
            assert!(s.plugin_credential_vault(cx).is_none());
        })
    });
}
