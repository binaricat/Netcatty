use super::browser_downloads::action_button;
use super::*;

pub(super) fn navigation(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    disabled: bool,
    tokens: &NetcattyTokens,
    action: SidePanelAction,
    dispatch: SidePanelDispatcher,
) -> Stateful<Div> {
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let hover = tokens.secondary.alpha(0.7);
    let button = div()
        .id(id)
        .debug_selector(move || id.into())
        .size(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_color(muted)
        .child(
            Icon::new(icon).size(px(if matches!(action, SidePanelAction::BrowserStop) {
                12.
            } else {
                14.
            })),
        );
    if disabled {
        return button.role(Role::Button).aria_label(label).opacity(0.4);
    }
    action_button(
        button
            .cursor_pointer()
            .hover(move |s| s.bg(hover).text_color(fg))
            .focus_visible(move |s| s.bg(hover))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)),
        label,
        action,
        dispatch,
    )
}

pub(super) fn notice(
    text: String,
    tokens: &NetcattyTokens,
    close: &'static str,
    certificate: Option<&'static str>,
    dispatch: SidePanelDispatcher,
) -> AnyElement {
    let fg = tokens.foreground;
    let hover = tokens.secondary.alpha(0.7);
    div()
        .id("hb-notice")
        .debug_selector(|| "hb-notice".into())
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .px(px(12.))
        .py(px(8.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(tokens.muted_foreground)
        .child(div().min_w_0().flex_1().child(text))
        .when_some(certificate, |row, label| {
            row.child(action_button(
                div().id("hb-trust-device").debug_selector(|| "hb-trust-device".into())
                    .rounded(px(4.)).px(px(6.)).py(px(4.)).text_color(fg).cursor_pointer()
                    .hover(move |s| s.bg(hover)).focus_visible(move |s| s.bg(hover))
                    .child(label),
                label, SidePanelAction::BrowserChooseCertificate, dispatch.clone(),
            ))
        })
        .child(action_button(
            div()
                .id("hb-dismiss")
                .debug_selector(|| "hb-dismiss".into())
                .size(px(13.))
                .flex_shrink_0()
                .cursor_pointer()
                .hover(move |s| s.text_color(fg))
                .focus_visible(move |s| s.bg(hover))
                .child(Icon::new(IconName::X).size(px(13.))),
            close,
            SidePanelAction::BrowserDismissError,
            dispatch,
        ))
        .into_any_element()
}
