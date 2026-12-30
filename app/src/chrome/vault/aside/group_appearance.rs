use super::*;
use netcatty_terminal::themes::GlobalTerminalAppearance;
use netcatty_ui::i18n::Messages;

pub(super) fn theme(owner: WindowId, draft: &HostAsideInteractiveState, cx: &App) -> String {
    let selected = UiInputRegistry::value(owner, KEY_GROUP_THEME, cx);
    if !selected.is_empty() {
        return selected;
    }
    draft
        .group_protocols
        .inherited
        .theme
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| GlobalTerminalAppearance::current(cx).terminal_theme_id)
}

pub(super) fn card<V: 'static>(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> NcSectionCard {
    let m = Messages::current(cx);
    let global = GlobalTerminalAppearance::current(cx);
    let id = theme(owner, draft, cx);
    let selected = global.find_theme(&id);
    let bg = selected
        .as_ref()
        .and_then(|t| netcatty_terminal::themes::parse_hex_hsla(&t.background))
        .unwrap_or_else(|| rgb(0x100f0f).into());
    let fg = selected
        .as_ref()
        .and_then(|t| netcatty_terminal::themes::parse_hex_hsla(&t.ansi[2]))
        .unwrap_or_else(|| rgb(0xcecdc3).into());
    let reset = |key: &'static str| {
        override_reset(SharedString::from(format!("{key}-reset")), m.text("common.useGlobal"), NcButtonSize::IconSm, ui)
            .on_click(move |_, w, cx| {
                UiInputRegistry::set_value(key, "", w, cx);
                w.refresh();
            })
    };
    let preview = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .p(px(8.))
        .rounded(px(8.))
        .bg(ui.secondary.alpha(0.5))
        .child(
            div()
                .id("group-aside-open-theme")
                .debug_selector(|| "group-aside-open-theme".into())
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .child(
                    div()
                        .w(px(48.))
                        .h(px(32.))
                        .rounded(px(6.))
                        .bg(bg)
                        .border_1()
                        .border_color(ui.border.alpha(0.6))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(fg)
                        .text_size(px(6.))
                        .child("$"),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(14.))
                        .child(selected.map(|t| t.name).unwrap_or(id)),
                )
                .on_click(cx.listener(move |v, _, w, cx| {
                    action(
                        v,
                        VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::TerminalTheme),
                        w,
                        cx,
                    )
                })),
        )
        .when(
            !UiInputRegistry::value(owner, KEY_GROUP_THEME, cx).is_empty(),
            |d| d.child(reset(KEY_GROUP_THEME)),
        );
    let choices = crate::theme::terminal_appearance::available_fonts(cx);
    let value = UiInputRegistry::value(owner, KEY_GROUP_FONT, cx);
    let has_font = !value.is_empty();
    let inherited = draft
        .group_protocols
        .inherited
        .font_family
        .as_ref()
        .filter(|f| !f.is_empty())
        .unwrap_or(&global.terminal_font_family_id);
    let current = if has_font { value } else { inherited.clone() };
    let mut fonts: Vec<_> = choices
        .iter()
        .map(|f| (f.id.clone(), f.name.clone()))
        .collect();
    if !fonts.iter().any(|(id, _)| id == &current) {
        fonts.insert(
            0,
            (
                current.clone(),
                crate::theme::terminal_appearance::terminal_font_family_name(&current),
            ),
        );
    }
    let font = host_choice(KEY_GROUP_FONT, 40., current, fonts, ui, |id, w, cx| {
        UiInputRegistry::set_value(KEY_GROUP_FONT, id, w, cx);
        w.refresh();
    });
    NcSectionCard::new(m.text("hostDetails.section.appearance"), ui)
        .icon(IconName::Palette)
        .child(preview)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().min_w_0().flex_1().child(font))
                .when(has_font, |d| d.child(reset(KEY_GROUP_FONT))),
        )
        .child(help_setting_row(
            ui,
            m.text("vault.groups.details.fontSize"),
            None,
            font_size::FontSize { group: true, ui: *ui },
        ))
        .child(help_setting_row(
            ui,
            m.text("terminal.themeModal.fontWeight"),
            None,
            div().w(px(184.)).child(weight(owner, draft, ui, cx)),
        ))
}

// Preserve nonstandard imported weights until the user chooses a replacement.
// The standard choices mirror the terminal settings selector.
fn weight(
    owner: WindowId,
    draft: &HostAsideInteractiveState,
    ui: &UiTokens,
    cx: &App,
) -> impl IntoElement {
    let m = Messages::current(cx);
    let selected = UiInputRegistry::value(owner, KEY_GROUP_WEIGHT, cx);
    let fallback = match draft.group_protocols.inherited.font_weight {
        Some(v) => format!("{} ({v})", m.text("vault.groups.details.inherited")),
        None => format!(
            "{} ({})",
            m.text("common.useGlobal"),
            GlobalTerminalAppearance::current(cx).terminal_font_weight
        ),
    };
    let mut choices = vec![(String::new(), fallback)];
    for (index, key) in [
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
    {
        let value = (index + 1) * 100;
        choices.push((value.to_string(), format!("{value} - {}", m.text(key))));
    }
    if !choices.iter().any(|(id, _)| id == &selected) {
        choices.insert(1, (selected.clone(), selected.clone()));
    }
    host_choice(
        KEY_GROUP_WEIGHT,
        32.,
        selected,
        choices,
        ui,
        |value, w, cx| {
            UiInputRegistry::set_value(KEY_GROUP_WEIGHT, value, w, cx);
            w.refresh();
        },
    )
}
