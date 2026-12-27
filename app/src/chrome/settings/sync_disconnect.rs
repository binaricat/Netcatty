//! Use the same confirmation for built-in and installed storage providers.
//! Only retain the identity of the connection the user saw, never its secrets.
use super::*;
use crate::runtime::cloud_connections;
use netcatty_ui::i18n::Messages;

pub(super) struct Request {
    id: String,
    slot: String,
    provider: Option<netcatty_transport::plugin_host::HostProvider>,
}

impl SettingsWindowView {
    pub(super) fn request_disconnect(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(settings) = self.settings_runtime.as_ref() else {
            return;
        };
        let Some(connection) = cloud_connections::list(settings).remove(id) else {
            return;
        };
        let Some(row) = self.state.sync_providers.iter().find(|p| p.id == id) else {
            return;
        };
        self.sync_disconnect = Some(Request {
            provider: row.plugin.clone(),
            id: id.into(),
            slot: connection.credential_slot,
        });
        cx.notify();
    }
    fn disconnect_target(&self) -> Option<usize> {
        let request = self.sync_disconnect.as_ref()?;
        if self.active_tab != SettingsTab::SyncCloud
            || self.state.sync_sub_tab != SyncSubTab::Providers
            || !self.state.sync_master_key_unlocked
            || cloud_connections::list(self.settings_runtime.as_ref()?)
                .get(&request.id)?
                .credential_slot
                != request.slot
        {
            return None;
        }
        self.state.sync_providers.iter().position(|p| {
            p.id == request.id
                && p.plugin == request.provider
                && !p.busy
                && (p.connected || p.missing_slot.as_ref() == Some(&request.slot))
        })
    }
}

pub(super) fn completed(name: &str, cx: &App) {
    let t = Messages::current(cx);
    crate::chrome::overlays::toast_info(
        t.format(
            "cloudSync.provider.disconnect.cloudRemains",
            &[("name", name)],
        ),
        Some(t.text("cloudSync.provider.disconnect.toastTitle").into()),
    );
}

pub(super) fn render(
    view: &mut SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let Some(index) = view.disconnect_target() else {
        view.sync_disconnect = None;
        return None;
    };
    let name = view.state.sync_providers[index].name.as_str();
    let t = Messages::current(cx);
    let dismiss = cx.entity().downgrade();
    let accept = dismiss.clone();
    let ui = to_ui_tokens(&view.tokens(cx).security_surface());
    Some(
        NcConfirmDialog::new(
            "sync-disconnect",
            t.format(
                "cloudSync.provider.disconnect.confirmTitle",
                &[("name", name)],
            ),
            t.format(
                "cloudSync.provider.disconnect.confirmMessage",
                &[("name", name)],
            ),
            &ui,
        )
        .destructive(true)
        .confirm_label(t.text("cloudSync.provider.disconnect.confirmAction"))
        .cancel_label(t.text("common.cancel"))
        .on_dismiss(move |_, cx| {
            let _ = dismiss.update(cx, |v, cx| {
                v.sync_disconnect = None;
                cx.notify();
            });
        })
        .on_confirm(move |_, _, cx| {
            let _ = accept.update(cx, |v, cx| {
                let target = v.disconnect_target();
                v.sync_disconnect = None;
                if let Some(index) = target {
                    v.disconnect_provider(index, cx);
                }
                cx.notify();
            });
        })
        .into_any_element(),
    )
}
