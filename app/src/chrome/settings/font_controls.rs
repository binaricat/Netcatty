use super::sections::render_select_owned_dropdown;
use super::*;
use crate::theme::MONO_FONT_FAMILY;
use netcatty_ui::i18n::Messages;

pub(super) fn size(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let current = view.state.terminal_font_size;
    let ui = to_ui_tokens(tokens);
    let button = |id: &'static str, icon, target, disabled, cx: &Context<SettingsWindowView>| {
        NcButton::new(id, &ui)
            .variant(NcButtonVariant::Outline)
            .size(NcButtonSize::Icon)
            .icon(icon)
            .icon_size(px(14.0))
            .disabled(disabled)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.state.terminal_font_size = target;
                view.appearance.update(cx, |store, cx| {
                    store.set_terminal_font_size(target as f32, cx)
                });
                view.persist_settings(cx);
                cx.notify();
            }))
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(button(
            "term-font-size-dec",
            IconName::Minus,
            current.saturating_sub(1).max(10),
            current <= 10,
            cx,
        ))
        .child(
            div()
                .w(px(40.))
                .text_center()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(14.))
                .text_color(tokens.foreground)
                .child(format!("{current}px")),
        )
        .child(button(
            "term-font-size-inc",
            IconName::Plus,
            current.saturating_add(1).min(32),
            current >= 32,
            cx,
        ))
}

pub(super) fn weight(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    messages: Messages,
    bold: bool,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let (id, current, default) = if bold {
        (
            "term-font-weight-bold",
            view.state.terminal_font_weight_bold,
            700,
        )
    } else {
        ("term-font-weight", view.state.terminal_font_weight, 400)
    };
    let options = [
        "settings.terminal.font.weight.thin",
        "settings.terminal.font.weight.extraLight",
        "settings.terminal.font.weight.light",
        "settings.terminal.font.weight.normal",
        "settings.terminal.font.weight.medium",
        "settings.terminal.font.weight.semiBold",
        "settings.terminal.font.weight.bold",
        "settings.terminal.font.weight.extraBold",
        "settings.terminal.font.weight.black",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, key)| {
        let value = (index + 1) * 100;
        (
            value.to_string(),
            format!("{value} - {}", messages.text(key)),
        )
    })
    .collect();
    render_select_owned_dropdown(
        id,
        view,
        tokens,
        parse_font_weight_number(current, default).to_string(),
        options,
        160.0,
        move |view, chosen, _, cx| {
            let weight = parse_font_weight_number(&chosen, default);
            if bold {
                view.state.terminal_font_weight_bold = font_weight_label(weight);
                view.publish_terminal_text_options(cx);
            } else {
                view.state.terminal_font_weight = font_weight_label(weight);
                view.appearance
                    .update(cx, |store, cx| store.set_terminal_font_weight(weight, cx));
            }
            view.persist_settings(cx);
        },
        cx,
    )
}
