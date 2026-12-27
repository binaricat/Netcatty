use super::*;

pub(super) struct Confirmation {
    pub id: String,
    name: String,
    pub clear_private: bool,
    pub error: Option<String>,
}
impl Confirmation {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            clear_private: false,
            error: None,
        }
    }
}

pub(super) fn render(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let form = view.plugin_removal.as_ref()?;
    let busy = view.pending_plugin_ids.contains(&form.id);
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let entity = cx.entity().downgrade();
    let id = form.id.clone();
    let dialog = NcDialog::new(
        "plugin-remove-confirmation",
        format!(
            "{} · {}",
            labels.text("settings.plugins.manager.remove"),
            form.name
        ),
        &ui,
    )
    .description(labels.text("settings.plugins.manager.removeNote"))
    .width(448.)
    .hide_close_button(busy)
    .dismiss_on_backdrop(!busy)
    .dismiss_on_escape(!busy)
    .on_close(cx.listener(move |v, _, _, cx| {
        if !busy {
            v.plugin_removal = None;
            cx.notify();
        }
    }))
    .on_dismiss({
        let entity = cx.entity().downgrade();
        move |_, cx| {
            if !busy {
                let _ = entity.update(cx, |v, cx| {
                    v.plugin_removal = None;
                    cx.notify();
                });
            }
        }
    })
    .child(
        NcCheckbox::new("plugin-remove-private", form.clear_private, &ui)
            .disabled(busy)
            .label(labels.text("settings.plugins.sources.clearPrivate"))
            .on_change(move |checked, _, cx| {
                let _ = entity.update(cx, |v, cx| {
                    if let Some(f) = v.plugin_removal.as_mut() {
                        f.clear_private = checked;
                    }
                    cx.notify();
                });
            }),
    )
    .when_some(form.error.clone(), |el, error| {
        el.child(div().text_sm().text_color(tokens.destructive).child(error))
    })
    .footer(
        div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                NcButton::new("plugin-remove-cancel", &ui)
                    .variant(NcButtonVariant::Outline)
                    .disabled(busy)
                    .label(labels.text("common.cancel"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.plugin_removal = None;
                        cx.notify();
                    })),
            )
            .child(
                NcButton::new("plugin-remove-submit", &ui)
                    .variant(NcButtonVariant::Destructive)
                    .disabled(busy)
                    .label(labels.text("settings.plugins.manager.remove"))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.change_installed_plugin(id.clone(), None, cx);
                        cx.notify();
                    })),
            ),
    );
    Some(dialog.into_any_element())
}
