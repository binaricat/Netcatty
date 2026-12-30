use super::*;
use crate::runtime::sync_runtime::RotationError;

const CURRENT: &str = "settings.sync.rotate.current";
const NEW: &str = "settings.sync.rotate.new";
const CONFIRM: &str = "settings.sync.rotate.confirm";

#[derive(Default)]
pub(super) struct RotationForm {
    pub show_keys: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl SettingsWindowView {
    pub(super) fn close_rotation(&mut self, cx: &mut Context<Self>) {
        self.state.sync_rotation = None;
        UiInputRegistry::remove_prefix(self.input_owner, "settings.sync.rotate.", cx);
        cx.notify();
    }

    fn submit_rotation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        let Some(form) = self.state.sync_rotation.as_mut() else {
            return;
        };
        if form.busy {
            return;
        }
        let old = UiInputRegistry::value(input_owner, CURRENT, cx);
        let next = UiInputRegistry::value(input_owner, NEW, cx);
        let confirm = UiInputRegistry::value(input_owner, CONFIRM, cx);
        let labels = crate::chrome::i18n::Messages::current(cx);
        let invalid = if old.is_empty() || next.is_empty() || confirm.is_empty() {
            Some("cloudSync.changeKey.fillAll")
        } else if next.encode_utf16().count() < 8 {
            Some("cloudSync.changeKey.minLength")
        } else if next != confirm {
            Some("cloudSync.changeKey.notMatch")
        } else {
            None
        };
        if let Some(key) = invalid {
            form.error = Some(labels.text(key).to_owned());
            cx.notify();
            return;
        }
        let configs = self
            .state
            .sync_providers
            .iter()
            .filter(|p| p.connected)
            .map(|p| p.config(&p.creds))
            .collect::<Result<Vec<_>, _>>();
        let configs = match configs {
            Ok(list) => list,
            Err(error) => {
                form.error = Some(super::sync_feedback::failure(&error, labels));
                cx.notify();
                return;
            }
        };
        let payload = if configs.is_empty() {
            None
        } else {
            match self
                .vault_runtime
                .as_ref()
                .map(|vault| vault.cloud_payload_with_chats(self.state.sync_chat_history))
                .transpose()
            {
                Ok(Some(payload)) => Some(payload),
                Ok(None) => {
                    form.error = Some(labels.text("sync.credentialsUnavailable").into());
                    cx.notify();
                    return;
                }
                Err(error) => {
                    form.error = Some(super::sync_feedback::failure(&error.to_string(), labels));
                    cx.notify();
                    return;
                }
            }
        };
        let include_chats = self.state.sync_chat_history;
        let Ok(generation) = self.sync_runtime.try_lock().map(|rt| rt.security_generation()) else { return };
        form.error = None;
        form.busy = true;
        let runtime = self.sync_runtime.clone();
        let operation = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            let providers = configs
                .iter()
                .map(SyncRuntime::build_provider)
                .collect::<Result<Vec<_>, _>>()?;
            let mut runtime = runtime.lock().await;
            runtime.assert_security_generation(generation)?;
            if !providers.is_empty() {
                runtime.require_unpaused_sync()?;
            }
            runtime.include_chat_history = include_chats;
            let (_, errors) = runtime
                .rotate_connected_keys(&old, &next, providers, payload.as_ref())
                .await?;
            Ok::<_, RotationError>(errors)
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = operation
                .await
                .map_err(|_| labels.text("cloudSync.changeKey.failed").to_owned())
                .and_then(|answer| {
                    answer.map_err(|e| match e {
                        RotationError::UnreadableRemote => {
                            labels.text("cloudSync.conflict.decryptFailed").to_owned()
                        }
                        RotationError::Other(netcatty_domain::DomainError::DecryptionFailed) => {
                            labels
                                .text("cloudSync.changeKey.incorrectCurrent")
                                .to_owned()
                        }
                        RotationError::Other(other) => super::sync_feedback::failure(&other.to_string(), labels),
                    })
                });
            let _ = this.update_in(cx, |view, _, cx| {
                match result {
                    Ok(errors) => {
                        view.state.sync_last_status = if errors.is_empty() {
                            labels.text("cloudSync.changeKey.updatedToast").into()
                        } else {
                            format!(
                                "{} · {}",
                                labels.text("cloudSync.changeKey.partial"),
                                errors.iter().map(|error| super::sync_feedback::failure(error, labels)).collect::<Vec<_>>().join(" / ")
                            )
                        };
                        view.close_rotation(cx);
                    }
                    Err(error) => {
                        if let Some(form) = view.state.sync_rotation.as_mut() {
                            form.busy = false;
                            form.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
        cx.notify();
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let form = view.state.sync_rotation.as_ref()?;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let mut dialog = NcDialog::new(
        "sync-change-key-dialog",
        labels.text("cloudSync.changeKey.title"),
        &ui,
    )
    .description(labels.text("cloudSync.changeKey.desc"))
    .width(420.)
    .shadcn_layout()
    .backdrop_alpha(0.)
    .title_line_height(24.75)
    .content_gap(16.)
    .on_close(cx.listener(|v, _, _, cx| {
        if !v.state.sync_rotation.as_ref().is_some_and(|f| f.busy) {
            v.close_rotation(cx);
        }
    }));
    for (id, label, hint) in [
        (
            CURRENT,
            "cloudSync.changeKey.current",
            "cloudSync.changeKey.currentPlaceholder",
        ),
        (
            NEW,
            "cloudSync.changeKey.new",
            "cloudSync.changeKey.newPlaceholder",
        ),
        (
            CONFIRM,
            "cloudSync.changeKey.confirmNew",
            "cloudSync.changeKey.confirmPlaceholder",
        ),
    ] {
        let input = UiInputRegistry::ensure_masked(id, "", labels.text(hint), window, cx);
        dialog =
            dialog.child(NcField::new(labels.text(label), &ui).control(NcInput::new(&input, &ui)));
    }
    let entity = cx.entity().downgrade();
    dialog = dialog.child(
        NcCheckbox::new("sync-change-show-keys", form.show_keys, &ui)
            .label(labels.text("cloudSync.changeKey.showKeys"))
            .on_change(move |show, w, cx| {
                let _ = entity.update(cx, |v, cx| {
                    if let Some(form) = v.state.sync_rotation.as_mut() {
                        form.show_keys = show;
                    }
                    for key in [CURRENT, NEW, CONFIRM] {
                        UiInputRegistry::set_masked(key, !show, w, cx);
                    }
                    cx.notify();
                });
            }),
    );
    if let Some(err) = &form.error {
        dialog = dialog.child(
            div()
                .debug_selector(|| "sync-change-error".into())
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(tokens.destructive)
                .child(err.clone()),
        );
    }
    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            NcButton::new("sync-change-cancel", &ui)
                .variant(NcButtonVariant::Outline)
                .font_size(px(14.))
                .disabled(form.busy)
                .label(labels.text("common.cancel"))
                .on_click(cx.listener(|v, _, _, cx| v.close_rotation(cx))),
        )
        .child(
            NcButton::new("sync-change-submit", &ui)
                .font_size(px(14.))
                .icon(IconName::Key)
                .icon_size(px(16.))
                .gap_px(px(8.))
                .disabled(form.busy)
                .label(labels.text("cloudSync.changeKey.updateButton"))
                .on_click(cx.listener(|v, _, w, cx| v.submit_rotation(w, cx))),
        );
    Some(dialog.footer(footer).into_any_element())
}
