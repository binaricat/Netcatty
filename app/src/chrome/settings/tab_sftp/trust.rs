use super::*;
use crate::chrome::settings::sections::render_select_owned_dropdown;
use serde_json::Value;

fn save(
    view: &mut SettingsWindowView,
    key: &str,
    policy: Option<&str>,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(runtime) = view.settings_runtime.as_mut() else {
        return;
    };
    let mut editor = view.state.sftp_external_editor.stored();
    let Some(hosts) = editor["trustedHosts"].as_object_mut() else {
        return;
    };
    if let Some(policy) = policy {
        hosts.insert(key.to_owned(), Value::from(policy));
    } else {
        hosts.remove(key);
    }
    // Use the window's three-way merge so a simultaneous approval on a
    // different terminal is not lost. Reject conflicts on this same host.
    if let Err(error) = runtime.save_window_form(|settings| {
        settings
            .extras
            .insert("externalEditor".into(), editor.clone());
    }) {
        crate::chrome::overlays::toast_error(error.to_string(), None);
    } else {
        view.state.sftp_external_editor.original = editor;
    }
    cx.notify();
}

pub(super) fn table(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let mut entries = view.state.sftp_external_editor.original["trustedHosts"]
        .as_object()?
        .iter()
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return None;
    }
    entries.sort_by_key(|(k, _)| k.to_lowercase());
    let m = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let row = || {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(8.))
            .text_size(px(12.))
    };
    let mut table = div()
        .w_full()
        .flex()
        .flex_col()
        .border_1()
        .border_color(tokens.border)
        .rounded_md()
        .child(
            row()
                .bg(tokens.muted.alpha(0.5))
                .font_weight(FontWeight::MEDIUM)
                .child(
                    div()
                        .flex_1()
                        .child(m.text("settings.externalEditor.trustedHosts.host")),
                )
                .child(
                    div()
                        .w(px(160.))
                        .child(m.text("settings.externalEditor.trustedHosts.policy")),
                )
                .child(div().w(px(28.))),
        );
    for (index, (host, policy)) in entries.into_iter().enumerate() {
        let key = host.clone();
        let remove = host.clone();
        let id = format!("sftp-host-trust-{index}");
        let options = [
            ("allow", "settings.externalEditor.trust.allow"),
            ("ask", "settings.externalEditor.trust.ask"),
            ("deny", "settings.externalEditor.trust.deny"),
        ]
        .map(|(p, k)| (p.to_string(), m.text(k).to_string()));
        table = table.child(
            row()
                .border_t_1()
                .border_color(tokens.border)
                .child(div().flex_1().min_w_0().truncate().child(host.clone()))
                .child(render_select_owned_dropdown(
                    &id,
                    view,
                    &tokens,
                    policy.as_str().unwrap_or("ask").to_owned(),
                    options.into(),
                    160.,
                    move |v, value, _, cx| save(v, &key, Some(value.as_ref()), cx),
                    cx,
                ))
                .child(
                    div()
                        .id(("sftp-trust-remove", index))
                        .debug_selector(move || format!("sftp-trust-remove-{index}"))
                        .child(
                            NcButton::new(("sftp-host-remove", index), &ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .icon(IconName::Trash)
                                .accessibility_label(m.text("action.remove"))
                                .on_click(
                                    cx.listener(move |v, _, _, cx| save(v, &remove, None, cx)),
                                ),
                        ),
                ),
        );
    }
    Some(table.into_any_element())
}
