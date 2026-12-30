//! Observe the active profile's provider declarations for the lifetime of
//! this editor only. No plugin is activated or given a configuration here.
use super::*;
use crate::runtime::plugin_host_views;
use netcatty_ui::controls::NcComboboxOption;

impl NetcattyShell {
    pub(super) fn watch_host_providers(
        &self,
        host: &Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<plugin_connection::PluginDraft>> {
        let service = self
            .settings_runtime
            .as_ref()
            .and_then(|rt| plugin_host_views::controller(Some(rt.root_dir()), cx))
            .map(|controller| controller.plugin_host_service())
            .filter(|host| {
                !self.app_locked
                    && plugin_host_views::command_service(cx)
                        .is_some_and(|active| Arc::ptr_eq(&active, host))
            });
        let draft = plugin_connection::PluginDraft::open(host, service.is_some(), window, cx)?;
        let Some(service) = service else {
            return Some(draft);
        };
        let runtime = TokioRuntime::handle(cx);
        let locale = crate::chrome::i18n::Messages::current(cx).locale();
        let target = draft.downgrade();
        let watch = cx.spawn_in(window, async move |owner, cx| loop {
            let changes = service.provider_changes();
            let source = service.clone();
            let result = runtime
                .spawn_blocking(move || source.connection_providers(locale))
                .await;
            if changes.is_cancelled() {
                continue;
            }
            let alive = owner.update_in(cx, |s, w, cx| {
                let Some(target) = target.upgrade() else {
                    return false;
                };
                let current = !s.app_locked
                    && plugin_host_views::command_service(cx)
                        .is_some_and(|active| Arc::ptr_eq(&active, &service));
                let providers = if current {
                    result.ok().and_then(Result::ok).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let credentials = if providers.is_empty() {
                    Vec::new()
                } else {
                    s.host_plugin_credentials(cx)
                };
                target.update(cx, |d, cx| d.catalog(providers, credentials, w, cx));
                cx.notify();
                // Keep listening while locked. Unlocking rotates the token,
                // whereas replacing the profile ends this editor's subscription.
                s.settings_runtime
                    .as_ref()
                    .and_then(|rt| plugin_host_views::controller(Some(rt.root_dir()), cx))
                    .is_some_and(|c| Arc::ptr_eq(&service, &c.plugin_host_service()))
            });
            if !matches!(alive, Ok(true)) {
                break;
            }
            changes.cancelled().await;
        });
        draft.update(cx, |d, _| d.watch = Some(watch));
        Some(draft)
    }

    fn host_plugin_credentials(&self, cx: &App) -> Vec<NcComboboxOption> {
        let Some(vault) = self.vault_runtime.as_ref() else {
            return vec![];
        };
        let msg = crate::chrome::i18n::Messages::current(cx);
        vault
            .plugin_credential_labels()
            .into_iter()
            .map(|(id, label, is_key)| {
                let kind = if is_key {
                    "hostDetails.plugin.credential.privateKey"
                } else {
                    "hostDetails.plugin.credential.password"
                };
                NcComboboxOption::new(id.to_owned(), label.to_owned()).sublabel(msg.text(kind))
            })
            .collect()
    }
}
