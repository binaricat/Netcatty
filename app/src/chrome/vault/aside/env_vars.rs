use super::*;
use netcatty_ui::i18n::Messages;

const ROW_PREFIX: &str = "host-aside.sub.env_row.";

fn row_key(index: usize, field: &str) -> String {
    format!("{ROW_PREFIX}{index}.{field}")
}

/// Capture the editable row controls before leaving the subpanel or shifting indexes.
pub(crate) fn save_rows(owner: WindowId, cx: &mut App) {
    let Some(mut rows) = HostAsideInteractiveState::snapshot(owner, cx).env_vars else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        if let Some(input) = UiInputRegistry::input(owner, &row_key(index, "name"), cx) {
            row.name = input.read(cx).value().to_string();
        }
        if let Some(input) = UiInputRegistry::input(owner, &row_key(index, "value"), cx) {
            row.value = input.read(cx).value().to_string();
        }
    }
    HostAsideInteractiveState::update(owner, cx, |draft| draft.env_vars = Some(rows));
    UiInputRegistry::remove_prefix(owner, ROW_PREFIX, cx);
}

pub(super) fn add_pending(window: &mut Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    let name = UiInputRegistry::value(owner, KEY_SUB_ENV_KEY, cx);
    if name.trim().is_empty() {
        return;
    }
    let variable = EnvVar {
        name: name.trim().to_owned(),
        value: UiInputRegistry::value(owner, KEY_SUB_ENV_VAL, cx),
    };
    HostAsideInteractiveState::update(owner, cx, |draft| {
        draft.env_vars.get_or_insert_with(Vec::new).push(variable);
    });
    UiInputRegistry::set_value(KEY_SUB_ENV_KEY, "", window, cx);
    UiInputRegistry::set_value(KEY_SUB_ENV_VAL, "", window, cx);
}

fn remove(owner: WindowId, index: usize, is_group: bool, cx: &mut App) {
    save_rows(owner, cx);
    HostAsideInteractiveState::update(owner, cx, |draft| {
        if let Some(rows) = draft.env_vars.as_mut().filter(|rows| index < rows.len()) {
            rows.remove(index);
            if rows.is_empty() && !is_group {
                draft.env_vars = None;
            }
        }
    });
}

fn field(key: impl Into<SharedString>, value: &str, label: &str, ui: &UiTokens) -> Div {
    let key = key.into();
    let name = key.clone();
    div().debug_selector(move || name.to_string()).child(
        NcRegisteredInput::new(key, value.to_owned(), label.to_owned(), ui)
            .aria_label(label.to_owned())
            .size(NcInputSize::HostField),
    )
}

fn remove_button(id: impl Into<SharedString>, label: &str, ui: &UiTokens) -> Stateful<Div> {
    let id = id.into();
    let selector = id.clone();
    let destructive = ui.destructive;
    div().id(id).debug_selector(move || selector.to_string())
        .role(Role::Button).aria_label(label.to_owned()).focusable().tab_index(0)
        .size(px(24.)).flex_shrink_0().flex().items_center().justify_center()
        .rounded(px(RADIUS_MD)).cursor_pointer().text_color(ui.muted_foreground)
        .hover(move |style| style.text_color(destructive))
        .child(Icon::new(IconName::X).size(px(14.)))
}

fn variable_card(title: &'static str, trailing: impl IntoElement, ui: &UiTokens) -> Div {
    div().w_full().p(px(12.)).rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .border_1().border_color(ui.border.alpha(0.8)).bg(ui.card).text_color(ui.card_foreground)
        .shadow(ui.card_shadow())
        .flex().flex_col().gap(px(8.))
        .child(div().flex().items_center().justify_between()
            .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(trailing))
}

pub(super) fn body(
    owner: WindowId,
    vars: &[EnvVar],
    target: &str,
    is_group: bool,
    ui: &UiTokens,
    cx: &App,
) -> Div {
    let m = Messages::current(cx);
    let name = m.text("hostDetails.envVars.variableName");
    let variable = m.text("hostDetails.envVars.variable");
    let value = m.text("hostDetails.envVars.value");
    let add = m.text("hostDetails.envVars.add");
    div().w_full().flex().flex_col().gap(px(16.))
        .child(div().text_size(px(14.)).text_color(ui.muted_foreground)
            .child(m.format("hostDetails.envVars.desc", &[("host", target)]))
            .child(div().mt(px(4.)).text_size(px(12.)).child(m.text("hostDetails.envVars.note"))))
        .child(NcButton::new("sub-env-add-btn", ui)
            .size(NcButtonSize::Default).icon(IconName::Plus).icon_size(px(14.))
            .label(add).accessibility_label(add).full_width()
            .disabled(UiInputRegistry::value(owner, KEY_SUB_ENV_KEY, cx).trim().is_empty())
            .on_click(|_, window, cx| add_pending(window, cx)))
        .children(vars.iter().enumerate().map(|(index, row)| {
            let remove_button = remove_button(format!("env-del-{index}"), m.text("common.delete"), ui)
                .on_click(move |_, _, cx| remove(owner, index, is_group, cx));
            variable_card(variable, remove_button, ui)
                .child(field(row_key(index, "name"), &row.name, variable, ui))
                .child(field(row_key(index, "value"), &row.value, value, ui))
        }))
        .child(variable_card(m.text("hostDetails.envVars.newVariable"), div().size(px(14.)), ui)
            .child(field(KEY_SUB_ENV_KEY, "", name, ui))
            .child(field(KEY_SUB_ENV_VAL, "", value, ui)))
}

pub(super) fn section<V: 'static>(
    id: &'static str,
    owner: WindowId,
    vars: &[EnvVar],
    ui: &UiTokens,
    on_action: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> NcSectionCard {
    let m = Messages::current(cx);
    let add = m.text("hostDetails.envVars.add");
    let mut entry = div().id(id).debug_selector(move || id.to_owned())
        .role(Role::Button).focusable().tab_index(0)
        .w_full().rounded(px(RADIUS_MD)).cursor_pointer()
        .flex().items_center()
        .on_click(cx.listener(move |view, _, window, cx| {
            on_action(view, VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars), window, cx);
        }));
    let hover = ui.secondary;
    if vars.is_empty() {
        entry = entry.aria_label(add).h(px(36.)).px(px(12.)).gap(px(8.))
            .hover(move |style| style.bg(hover))
            .text_size(px(14.)).child(Icon::new(IconName::Plus).size(px(14.))).child(add);
    } else {
        let mut summary = vars.iter().take(2)
            .map(|var| format!("{}={}", var.name, var.value)).collect::<Vec<_>>().join(", ");
        if vars.len() > 2 {
            summary.push_str("...");
        }
        entry = entry.aria_label(summary.clone()).p(px(8.)).gap(px(4.))
            .bg(ui.secondary.alpha(0.5)).hover(move |style| style.bg(hover))
            .child(div().flex_1().min_w_0().text_size(px(14.)).truncate().child(summary))
            .child(remove_button(format!("{id}-clear"), m.text("common.clear"), ui)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    HostAsideInteractiveState::update(owner, cx, |draft| draft.env_vars = None);
                }));
    }
    NcSectionCard::new(m.text("hostDetails.envVars"), ui)
        .icon(IconName::Variable)
        .child(entry)
}
