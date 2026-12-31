use super::*;

impl SettingsWindowView {
    pub(super) fn open_provider_dialog(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let provider = &mut self.state.sync_providers[idx];
        provider.last_error = None;
        self.state.sync_provider_dialog = Some(provider.id.clone());
        let field = match provider.id.as_str() {
            "webdav" => "settings.sync.webdav.url",
            "s3" => "settings.sync.s3.endpoint",
            "github" => "settings.sync.github.token",
            "google" => "settings.sync.google.token",
            _ => "settings.sync.onedrive.token",
        };
        window.on_next_frame(move |window, cx| UiInputRegistry::focus(field, window, cx));
        cx.notify();
    }

    pub(in crate::chrome::settings) fn close_provider_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.state.sync_provider_dialog.take() else {
            return;
        };
        self.open_select_id = None;
        self.state.storage_draft = Default::default();
        UiInputRegistry::remove_prefix(self.input_owner, &format!("settings.sync.{id}."), cx);
        if self.state.pending_provider_restore.is_some() {
            let current = self.settings_runtime.as_ref()
                .map(|settings| crate::runtime::cloud_connections::list(settings))
                .unwrap_or_default();
            crate::chrome::settings::sync_overview::reconcile_pending(&mut self.state, &id, &current);
            self.publish_sync_overview(cx);
        }
    }

    pub(in crate::chrome::settings) fn dismiss_provider_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self
            .state
            .sync_providers
            .iter_mut()
            .find(|p| Some(&p.id) == self.state.sync_provider_dialog.as_ref())
        {
            if p.busy {
                return;
            }
            if matches!(p.id.as_str(), "webdav" | "s3") {
                p.last_error = None;
            }
        }
        self.close_provider_dialog(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn submit_provider_dialog(&mut self, index: usize, cx: &mut Context<Self>) {
        let p = &mut self.state.sync_providers[index];
        let creds = read_provider_creds_from_inputs(
            self.input_owner,
            &p.id,
            &p.creds,
            &self.state.storage_draft,
            cx,
        );
        match build_sync_provider_config(&p.id, &creds) {
            Ok(config) => self.spawn_sync_test_connection(index, config, creds, cx),
            Err(error) => {
                p.last_error = Some(error);
                cx.notify();
            }
        }
    }
}

pub(in crate::chrome::settings) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let id = view.state.sync_provider_dialog.as_deref()?;
    let (idx, p) = view
        .state
        .sync_providers
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == id)?;
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let name = provider_name(p, messages);
    let (width, title, description) = match id {
        "webdav" => (
            460.,
            messages.text("cloudSync.webdav.title").to_owned(),
            Some("cloudSync.webdav.desc"),
        ),
        "s3" => (
            520.,
            messages.text("cloudSync.s3.title").to_owned(),
            Some("cloudSync.s3.desc"),
        ),
        _ => (460., name.clone(), None),
    };
    let disabled = p.busy || connection_blocked(view, p);
    let dismiss = cx.weak_entity();
    let mut dialog = NcDialog::new(
        SharedString::from(format!("sync-provider-dialog-{id}")),
        title,
        &ui,
    )
    .shadcn_layout()
    .width(width)
    .max_height_fraction(0.8)
    .dismiss_on_escape(view.open_select_id.is_none())
    .on_dismiss(move |window, cx| {
        let _ = dismiss.update(cx, |v, cx| v.dismiss_provider_dialog(window, cx));
    });
    if let Some(description) = description {
        dialog = dialog.description(messages.text(description));
    }
    dialog = dialog.child(render_provider_credential_fields(
        view, p, idx, &tokens, &ui, window, cx,
    ));
    let error_id = format!("sync-provider-error-{id}");
    Some(
        dialog
            .footer(
                div()
                    .flex()
                    .gap(px(8.))
                    .w_full()
                    .items_center()
                    .justify_end()
                    .when_some(p.last_error.as_deref(), |row, error| {
                        row.child(
                            div()
                                .id(SharedString::from(error_id.clone()))
                                .debug_selector(move || error_id.clone())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(tokens.destructive)
                                .child(provider_error(id, &name, error, messages)),
                        )
                    })
                    .child(
                        NcButton::new("sync-provider-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .disabled(p.busy)
                            .label(messages.text("common.cancel"))
                            .on_click(cx.listener(|v, _, w, cx| v.dismiss_provider_dialog(w, cx))),
                    )
                    .child(
                        NcButton::new(SharedString::from(format!("sync-provider-test-{id}")), &ui)
                            .disabled(disabled)
                            .loading(p.busy)
                            .label(messages.text("common.save"))
                            .on_click(
                                cx.listener(move |v, _, _, cx| v.submit_provider_dialog(idx, cx)),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
