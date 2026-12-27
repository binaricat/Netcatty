//! SettingsSystemTab's credential status reflects the active vault store.
//! Never infer keychain access from a successful settings.json read.
use super::*;

impl SettingsWindowView {
    fn refresh_credential_protection(&mut self, cx: &mut Context<Self>) {
        if self.credential_check {
            return;
        }
        let Some(store) = self.vault_runtime.as_ref().map(|v| v.secrets().clone()) else {
            self.credential_availability = None;
            cx.notify();
            return;
        };
        self.credential_check = true;
        cx.notify();
        let work = crate::tokio_bridge::TokioRuntime::handle(cx)
            .spawn_blocking(move || store.protection_available(true));
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let result = work.await.ok().flatten();
            let _ = view.update(cx, |view, cx| {
                view.credential_check = false;
                view.credential_availability = result;
                cx.notify();
            });
        }));
    }
}

pub(super) fn section(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Div {
    let t = view.tokens(cx);
    let ui = to_ui_tokens(&t);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let (label, color) = match (view.credential_check, view.credential_availability) {
        (true, _) => ("settings.system.credentials.checking", t.muted_foreground),
        (_, Some(true)) => (
            "settings.system.credentials.available",
            gpui_kit::rgb(0x059669).into(),
        ),
        (_, Some(false)) => (
            "settings.system.credentials.unavailable",
            gpui_kit::rgb(0xd97706).into(),
        ),
        _ => ("settings.system.credentials.unknown", t.foreground),
    };
    section_block(
        &t,
        messages.text("settings.system.credentials.title"),
        setting_card(
            &t,
            vec![
                div()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_start()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .child(
                                        div().text_color(t.muted_foreground).child(
                                            messages.text("settings.system.credentials.status"),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .id("sys-credentials-result")
                                            .debug_selector(move || label.into())
                                            .text_color(color)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(messages.text(label)),
                                    ),
                            )
                            .child(
                                NcButton::new("sys-credentials-refresh", &ui)
                                    .size(NcButtonSize::Sm)
                                    .variant(NcButtonVariant::Outline)
                                    .icon(IconName::RefreshCw)
                                    .label(messages.text("settings.system.refresh"))
                                    .disabled(view.credential_check)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.refresh_credential_protection(cx)
                                    })),
                            ),
                    )
                    .when(
                        !view.credential_check && view.credential_availability == Some(false),
                        |el| {
                            el.child(div().text_size(px(12.)).text_color(color).child(
                                messages.text("settings.system.credentials.unavailableHint"),
                            ))
                        },
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(t.muted_foreground)
                            .child(messages.text("settings.system.credentials.portabilityHint")),
                    )
                    .into_any_element(),
            ],
        ),
    )
}
