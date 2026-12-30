//! The destructive status-page action is deliberately separate from clearing
//! backup files. Keep the exact vault seen when the user opened confirmation.
use super::*;
use crate::chrome::settings::{sidebar_search::SearchTarget as _, sync_overview};

impl SettingsWindowView {
    pub(crate) fn ask_clear_local(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        match vault.reopen() {
            Ok(snapshot) => self.pending_local_reset = Some(snapshot),
            Err(error) => {
                crate::chrome::overlays::toast_error(error.to_string(), None);
            }
        }
        cx.notify();
    }

    fn confirm_clear_local(&mut self, cx: &mut Context<Self>) {
        let Some(mut vault) = self.pending_local_reset.take() else {
            return;
        };
        let result = match self.sync_runtime.try_lock() {
            Ok(mut runtime)
                if !self
                    .state
                    .sync_providers
                    .iter()
                    .any(|provider| provider.busy) =>
            {
                runtime.clear_local_vault(&mut vault)
            }
            _ => Err(netcatty_domain::DomainError::SyncBlocked(
                "Sync is running. Try again when it finishes.".into(),
            )),
        };
        match result {
            Ok(()) => {
                let root = vault.root_dir().to_owned();
                self.vault_runtime = Some(vault);
                self.state.sync_manual_review = None;
                self.state.sync_blocked_finding = None;
                self.state.sync_blocked_provider_idx = None;
                self.state.sync_local_version = 0;
                self.state.sync_local_updated_at_ms = None;
                self.state.sync_history.clear();
                self.migration = Default::default();
                self.restore_sync_unlock();
                let m = crate::chrome::i18n::Messages::current(cx);
                self.state.sync_last_status = m.text("cloudSync.clearLocal.toast.desc").to_owned();
                self.publish_sync_overview(cx);
                cx.set_global(sync_overview::VaultSyncApplied(root));
                crate::chrome::overlays::toast_success(
                    self.state.sync_last_status.clone(),
                    Some(m.text("cloudSync.clearLocal.toast.title").into()),
                );
            }
            Err(error) => {
                self.state.sync_last_status = super::super::sync_feedback::failure(
                    &error.to_string(), crate::chrome::i18n::Messages::current(cx),
                );
                crate::chrome::overlays::toast_error(self.state.sync_last_status.clone(), None);
            }
        }
        cx.notify();
    }
}

pub(super) fn panel(view: &SettingsWindowView, cx: &mut Context<SettingsWindowView>) -> AnyElement {
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let m = crate::chrome::i18n::Messages::current(cx);
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .p(px(16.))
        .border_1()
        .border_color(tokens.destructive.alpha(0.3))
        .bg(tokens.destructive.alpha(0.05))
        .rounded(px(8.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(m.text("cloudSync.clearLocal.title")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(m.text("cloudSync.clearLocal.desc")),
                ),
        )
        .child(
            div().debug_selector(|| "sync-reset-open".into()).child(
                NcButton::new("sync-reset-open", &ui)
                    .variant(NcButtonVariant::Destructive)
                    .size(NcButtonSize::Sm)
                    .icon(IconName::Trash)
                    .icon_size(px(14.))
                    .label(m.text("cloudSync.clearLocal.button"))
                    .disabled(
                        view.vault_runtime.is_none()
                            || view.state.sync_providers.iter().any(|p| p.busy),
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.ask_clear_local(cx))),
            ),
        )
        .at_setting("sync-clear-local", view, cx)
}

pub(in crate::chrome::settings) fn dialog(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    view.pending_local_reset.as_ref()?;
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let m = crate::chrome::i18n::Messages::current(cx);
    let entity = cx.entity();
    Some(
        NcDialog::new(
            "sync-reset-dialog",
            m.text("cloudSync.clearLocal.dialog.title"),
            &ui,
        )
        .shadcn_layout()
        .width(400.)
        .backdrop_alpha(0.)
        .title_prefix(
            Icon::new(IconName::TriangleAlert)
                .size(px(20.))
                .text_color(tokens.destructive),
        )
        .title_color(tokens.destructive)
        .title_line_height(20.)
        .on_dismiss(move |_, cx| {
            entity.update(cx, |v, cx| {
                v.pending_local_reset = None;
                cx.notify();
            })
        })
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(tokens.muted_foreground)
                .child(m.text("cloudSync.clearLocal.dialog.desc")),
        )
        .footer(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    div().debug_selector(|| "sync-reset-cancel".into()).child(
                        NcButton::new("sync-reset-cancel", &ui)
                            .variant(NcButtonVariant::Outline)
                            .label(m.text("cloudSync.clearLocal.dialog.cancel"))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.pending_local_reset = None;
                                cx.notify();
                            })),
                    ),
                )
                .child(
                    div().debug_selector(|| "sync-reset-confirm".into()).child(
                        NcButton::new("sync-reset-confirm", &ui)
                            .variant(NcButtonVariant::Destructive)
                            .icon(IconName::Trash)
                            .icon_size(px(14.))
                            .label(m.text("cloudSync.clearLocal.dialog.confirm"))
                            .on_click(cx.listener(|v, _, _, cx| v.confirm_clear_local(cx))),
                    ),
                ),
        )
        .into_any_element(),
    )
}
