//! Settings shares the shell's profile-scoped plugin runtime. Discovery never activates a worker.
use super::*;
use crate::runtime::cloud_connections::plugin::{
    self, Host, Operation, FAILED, SAVE_FAILED, UNAVAILABLE,
};
use netcatty_domain::{
    models::is_plugin_cloud_provider_id, plugin_sync::can_connect_without_prompt,
};
use netcatty_forms::NcMultilineTextarea;
use netcatty_transport::plugin_host::HostProvider;

const INPUT: &str = "settings.sync.plugin.configuration";
#[derive(Default)]
pub(super) struct Panel {
    host: Host,
    locale: &'static str,
    watch: Option<Task<()>>,
    task: Option<Task<()>>,
    dialog: Option<HostProvider>,
    active: Option<String>,
    committing: Arc<std::sync::atomic::AtomicBool>,
}

impl CloudProviderState {
    pub(super) fn unavailable(id: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            subtitle: UNAVAILABLE.into(),
            connected: false,
            account: None,
            last_error: None,
            busy: false,
            expanded: false,
            creds: Default::default(),
            host: Host::new(),
            missing_slot: None,
            plugin: None,
        }
    }
    pub(super) fn is_plugin(&self) -> bool {
        is_plugin_cloud_provider_id(&self.id)
    }
    pub(super) fn config(
        &self,
        creds: &SyncProviderCredentials,
    ) -> Result<SyncProviderConfig, String> {
        plugin::config(&self.host, self.plugin.as_ref(), &self.id, creds)
    }
}

impl SettingsWindowView {
    fn current_sync_host(&self, cx: &App) -> Host {
        self.vault_runtime
            .as_ref()
            .map(|v| plugin::for_profile(v.root_dir(), cx))
            .unwrap_or_default()
    }

    pub(super) fn cancel_sync_plugin(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.sync_plugins.active.as_ref() {
            if self
                .sync_plugins
                .committing
                .swap(true, std::sync::atomic::Ordering::AcqRel)
            {
                return;
            }
            if let Some(row) = self.state.sync_providers.iter_mut().find(|r| &r.id == id) {
                row.busy = false;
            }
            self.sync_plugins.task = None;
            self.sync_plugins.active = None;
        }
        self.close_sync_plugin(cx);
        cx.notify();
    }

    fn close_sync_plugin(&mut self, cx: &mut Context<Self>) {
        self.sync_plugins.dialog = None;
        UiInputRegistry::remove_textarea(self.input_owner, INPUT, cx);
    }

    pub(super) fn reset_sync_plugins(&mut self, cx: &mut Context<Self>) {
        self.close_sync_plugin(cx);
        self.sync_plugins
            .committing
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(id) = self.sync_plugins.active.take() {
            if let Some(p) = self.state.sync_providers.iter_mut().find(|p| p.id == id) {
                p.busy = false
            }
        }
        self.sync_plugins = Panel::default();
        self.update_sync_catalog(Vec::new(), cx);
    }

    fn update_sync_catalog(&mut self, mut providers: Vec<HostProvider>, cx: &mut Context<Self>) {
        if self
            .sync_plugins
            .dialog
            .as_ref()
            .is_some_and(|item| !providers.contains(item))
        {
            self.close_sync_plugin(cx);
        }
        // Connected entries and outstanding operations retain their indices across refreshes.
        // Only unconnected rows can be removed, and only while no queue/review owns an index.
        let stable = self.state.sync_manual_review.is_some()
            || self.state.sync_blocked_provider_idx.is_some()
            || self.state.sync_providers.iter().any(|p| p.busy);
        let host = &self.sync_plugins.host;
        for row in self
            .state
            .sync_providers
            .iter_mut()
            .filter(|p| p.is_plugin())
        {
            row.host = host.clone();
            row.plugin = None;
            row.subtitle = UNAVAILABLE.into();
            if let Some(index) = providers.iter().position(|item| item.provider_id == row.id) {
                let item = providers.remove(index);
                if !row.connected
                    || row
                        .creds
                        .plugin
                        .as_ref()
                        .is_some_and(|s| s.owner == item.plugin_id && s.provider_id == row.id)
                {
                    row.name = item.title.clone();
                    row.subtitle = item.plugin_name.clone();
                    row.plugin = Some(item);
                }
            }
        }
        if !stable {
            let saved = self
                .settings_runtime
                .as_ref()
                .map(crate::runtime::cloud_connections::list);
            self.state.sync_providers.retain(|p| {
                !p.is_plugin()
                    || p.connected
                    || p.plugin.is_some()
                    || saved
                        .as_ref()
                        .is_some_and(|entries| entries.contains_key(&p.id))
            });
        }
        for item in providers {
            if !is_plugin_cloud_provider_id(&item.provider_id)
                || self
                    .state
                    .sync_providers
                    .iter()
                    .any(|p| p.id == item.provider_id)
            {
                continue;
            }
            let mut row = CloudProviderState::unavailable(&item.provider_id, &item.title);
            row.subtitle = item.plugin_name.clone();
            row.plugin = Some(item);
            row.host = host.clone();
            self.state.sync_providers.push(row);
        }
    }

    pub(super) fn observe_sync_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab != SettingsTab::SyncCloud && self.sync_plugins.dialog.is_some() {
            self.close_sync_plugin(cx);
        }
        // A settings window on a different tab can still receive Sync Now from the main toolbar.
        if !self.state.sync_master_key_unlocked
            || (self.active_tab != SettingsTab::SyncCloud
                && !self
                    .state
                    .sync_providers
                    .iter()
                    .any(|p| p.connected && p.is_plugin()))
        {
            if self.sync_plugins.watch.is_some() {
                self.reset_sync_plugins(cx);
            }
            return;
        }
        let host = self.current_sync_host(cx);
        let locale = crate::chrome::i18n::Messages::current(cx).locale();
        if self.sync_plugins.watch.is_some() {
            if self.sync_plugins.host.ptr_eq(&host) && self.sync_plugins.locale == locale {
                return;
            }
            self.reset_sync_plugins(cx);
        }
        let Some(service) = host.upgrade() else {
            return;
        };
        self.sync_plugins.host = host.clone();
        self.sync_plugins.locale = locale;
        let runtime = TokioRuntime::handle(cx);
        self.sync_plugins.watch = Some(cx.spawn_in(window, async move |this, cx| loop {
            let changed = service.provider_changes();
            let source = service.clone();
            let list = runtime
                .spawn_blocking(move || source.providers("sync", locale))
                .await;
            if changed.is_cancelled() {
                continue;
            }
            let current = this.update_in(cx, |view, _, cx| {
                if !view.current_sync_host(cx).ptr_eq(&host) {
                    return false;
                }
                view.update_sync_catalog(list.ok().and_then(Result::ok).unwrap_or_default(), cx);
                cx.notify();
                true
            });
            if !matches!(current, Ok(true)) {
                break;
            }
            changed.cancelled().await;
        }));
    }

    pub(super) fn open_sync_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(p) = self.state.sync_providers.iter().find(|p| p.id == id) else {
            return;
        };
        let Some(item) = p.plugin.clone() else { return };
        if self.sync_plugins.active.is_some() || p.busy || !self.state.sync_master_key_unlocked {
            return;
        }
        if !p.connected && can_connect_without_prompt(item.configuration_schema.as_ref()) {
            self.connect_sync_plugin(item, json!({}), cx);
        } else {
            self.close_sync_plugin(cx);
            self.sync_plugins.dialog = Some(item);
            cx.notify();
        }
    }

    fn submit_sync_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.sync_plugins.dialog.clone() else {
            return;
        };
        let raw = zeroize::Zeroizing::new(UiInputRegistry::value(self.input_owner, INPUT, cx));
        if raw.len() <= 64 * 1024 {
            if let Ok(value) = serde_json::from_str(&raw) {
                let Some(row) = self
                    .state
                    .sync_providers
                    .iter_mut()
                    .find(|p| p.plugin.as_ref() == Some(&item))
                else {
                    return;
                };
                let retained = row
                    .creds
                    .plugin
                    .as_ref()
                    .and_then(|c| c.credential.as_ref())
                    .is_some_and(|r| {
                        r["kind"] == "secret"
                            && netcatty_domain::plugin_sync::valid_durable_reference(r)
                    });
                if netcatty_domain::plugin_sync::valid_sync_input(
                    &value,
                    item.configuration_schema.as_ref(),
                    retained,
                ) {
                    self.connect_sync_plugin(item, value, cx);
                } else {
                    row.last_error = Some(
                        netcatty_ui::i18n::Messages::current(cx)
                            .text("cloudSync.pluginConfig.schemaInvalid")
                            .into(),
                    );
                    cx.notify();
                }
                return;
            }
        }
        if let Some(row) = self
            .state
            .sync_providers
            .iter_mut()
            .find(|p| p.id == item.provider_id)
        {
            row.last_error = Some(format!(
                "{} (≤ 64 KiB)",
                netcatty_ui::i18n::Messages::current(cx).text("cloudSync.pluginConfig.invalidJson")
            ));
        }
        cx.notify();
    }
}

impl SettingsWindowView {
    fn connect_sync_plugin(&mut self, item: HostProvider, value: Value, cx: &mut Context<Self>) {
        let Some(index) = self
            .state
            .sync_providers
            .iter()
            .position(|p| p.plugin.as_ref() == Some(&item))
        else {
            return;
        };
        self.run_sync_plugin(index, Some(value), cx);
    }

    pub(super) fn disconnect_sync_plugin(&mut self, index: usize, cx: &mut Context<Self>) {
        self.run_sync_plugin(index, None, cx);
    }

    fn run_sync_plugin(
        &mut self,
        index: usize,
        configuration: Option<Value>,
        cx: &mut Context<Self>,
    ) {
        if self.sync_plugins.active.is_some() || !self.state.sync_master_key_unlocked {
            return;
        }
        let Some(host) = self.current_sync_host(cx).upgrade() else {
            return;
        };
        let Some(p) = self.state.sync_providers.get_mut(index) else {
            return;
        };
        if p.busy
            || !p.is_plugin()
            || (!p.connected && p.missing_slot.is_none() && configuration.is_none())
        {
            return;
        }
        let Ok(lock) = self.sync_runtime.clone().try_lock_owned() else {
            p.last_error = Some("Sync in progress. Try again when it finishes.".into());
            cx.notify();
            return;
        };
        if lock.unlocked_credentials().is_none() {
            return;
        }
        let Some(vault) = self.vault_runtime.as_ref().and_then(|v| v.reopen().ok()) else {
            p.last_error = Some(SAVE_FAILED.into());
            cx.notify();
            return;
        };
        let id = p.id.clone();
        self.sync_plugins.committing = Default::default();
        let request = Operation {
            committing: self.sync_plugins.committing.clone(),
            id: id.clone(),
            item: p.plugin.clone(),
            previous: p.creds.plugin.clone(),
            missing_slot: p.missing_slot.clone(),
            host,
            vault,
            lock,
        };
        p.busy = true;
        p.last_error = None;
        self.sync_plugins.active = Some(id.clone());
        let job = TokioRuntime::spawn(cx, request.run(configuration));
        self.sync_plugins.task = Some(cx.spawn(async move |this, cx| {
            let result = job.await.unwrap_or(Err(FAILED));
            let _ = this.update(cx, |view, cx| {
                let outcome = result.and_then(|(settings, connection)| {
                    let current = view
                        .settings_runtime
                        .as_mut()
                        .filter(|s| s.root_dir() == settings.root_dir())
                        .ok_or(UNAVAILABLE)?;
                    if current.revision() <= settings.revision() {
                        *current = settings
                    }
                    let p = view
                        .state
                        .sync_providers
                        .get_mut(index)
                        .filter(|p| p.id == id)
                        .ok_or(UNAVAILABLE)?;
                    p.connected = connection.is_some();
                    p.missing_slot = None;
                    let (creds, account) = connection.unwrap_or_default();
                    p.creds = creds;
                    p.account = account;
                    if view.state.sync_blocked_provider_idx == Some(index) {
                        view.state.sync_blocked_provider_idx = None;
                        view.state.sync_blocked_finding = None;
                    }
                    if view
                        .state
                        .sync_manual_review
                        .as_ref()
                        .is_some_and(|r| r.provider_idx == index)
                    {
                        view.state.sync_manual_review = None;
                    }
                    view.migration.discard_preview();
                    Ok(())
                });
                view.finish_sync_plugin(&id, outcome, cx);
            });
        }));
        cx.notify();
    }

    fn finish_sync_plugin(
        &mut self,
        id: &str,
        outcome: Result<(), &'static str>,
        cx: &mut Context<Self>,
    ) {
        self.sync_plugins.active = None;
        if let Some(p) = self.state.sync_providers.iter_mut().find(|p| p.id == id) {
            p.busy = false;
            p.last_error = outcome.err().map(String::from);
            self.state.sync_last_status = if let Some(error) = &p.last_error {
                crate::chrome::settings::sync_feedback::failure(&error, crate::chrome::i18n::Messages::current(cx))
            } else if p.connected {
                format!("{} · {}",crate::chrome::i18n::Messages::current(cx).text("sync.connected"),p.name)
            } else {
                super::sync_disconnect::completed(&p.name, cx);
                format!("{} · {}",crate::chrome::i18n::Messages::current(cx).text("cloudSync.provider.disconnect.toastTitle"),p.name)
            };
        }
        if outcome.is_ok() {
            self.close_sync_plugin(cx)
        }
        self.publish_sync_overview(cx);
        cx.notify();
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let item = view.sync_plugins.dialog.as_ref()?;
    let t = netcatty_ui::i18n::Messages::current(cx);
    let row = view
        .state
        .sync_providers
        .iter()
        .find(|p| p.plugin.as_ref() == Some(item))?;
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let seed = row
        .creds
        .plugin
        .as_ref()
        .map(|s| serde_json::to_string_pretty(&s.configuration).unwrap_or_default())
        .unwrap_or_else(|| "{}".into());
    let input = UiInputRegistry::ensure_textarea(INPUT, &seed, "{}", window, cx);
    let mut dialog = NcDialog::new(
        "sync-plugin-config-dialog",
        t.format("cloudSync.pluginConfig.title", &[("name", &item.title)]),
        &ui,
    )
    .width(512.)
    .shadcn_layout()
    .on_close(cx.listener(|v, _, _, cx| {
        v.cancel_sync_plugin(cx);
    }))
    .child(
        div()
            .text_size(px(13.))
            .text_color(tokens.muted_foreground)
            .child(t.text("cloudSync.pluginConfig.desc")),
    );
    if let Some(schema) = &item.configuration_schema {
        let text = serde_json::to_string_pretty(schema).unwrap_or_default();
        dialog = dialog.child(
            div()
                .id("sync-plugin-schema")
                .max_h(px(106.))
                .overflow_y_scroll()
                .text_size(px(12.))
                .text_color(tokens.muted_foreground)
                .child(text),
        );
    }
    dialog = dialog.child(
        div().h(px(150.)).w_full().child(
            NcMultilineTextarea::new(&input, &ui)
                .aria_label(t.text("cloudSync.pluginConfig.label"))
                .monospace(true)
                .disabled(row.busy)
                .h_full(),
        ),
    );
    if let Some(error) = row.last_error.as_ref() {
        dialog = dialog.child(
            div()
                .text_size(px(13.))
                .text_color(tokens.destructive)
                .child(crate::chrome::settings::sync_feedback::failure(&error, crate::chrome::i18n::Messages::current(cx))),
        );
    }
    Some(
        dialog
            .footer(
                div()
                    .flex()
                    .gap(px(8.))
                    .justify_end()
                    .child(
                        NcButton::new("sync-plugin-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .label(t.text("common.cancel"))
                            .on_click(cx.listener(|v, _, _, cx| v.cancel_sync_plugin(cx))),
                    )
                    .child(
                        NcButton::new("sync-plugin-submit", &ui)
                            .label(t.text(if row.busy {
                                "cloudSync.provider.connecting"
                            } else {
                                "cloudSync.provider.connect"
                            }))
                            .disabled(row.busy)
                            .on_click(cx.listener(|v, _, _, cx| v.submit_sync_plugin(cx))),
                    ),
            )
            .into_any_element(),
    )
}
