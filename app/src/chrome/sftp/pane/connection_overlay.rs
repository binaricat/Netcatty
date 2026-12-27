use super::*;

pub(super) fn loading(tab: &SftpTabState, p: &'static str, muted: Hsla) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("sftp-loading-{p}")))
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .text_color(muted)
        .child(directory_spinner(24., muted))
        .when(!tab.connection_logs.is_empty(), |body| {
            body.child(
                div()
                    .w_full()
                    .max_w(px(384.))
                    .mt(px(8.))
                    .px(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(tab.connection_logs.iter().enumerate().map(|(i, line)| {
                        div()
                            .debug_selector(move || format!("sftp-loading-log-{p}-{i}"))
                            .truncate()
                            .text_size(px(11.))
                            .child(line.clone())
                    })),
            )
        })
}

// Paint after the rows, outside their scroll container, so the prompt stays
// centered in the pane even when the list is scrolled to its last entry.
pub(super) fn overlay(
    tab: &SftpTabState,
    p: &'static str,
    initial_loading: bool,
    toolbar_interactive: bool,
    tokens: &NetcattyTokens,
    messages: netcatty_ui::i18n::Messages,
) -> Option<AnyElement> {
    let layer = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden();
    if tab.reconnecting {
        let title = messages.text("sftp.reconnecting.title");
        let desc = messages.text("sftp.reconnecting.desc");
        return Some(
            layer
                .id(SharedString::from(format!("sftp-reconnecting-{p}")))
                .debug_selector(move || format!("sftp-reconnecting-{p}"))
                .role(Role::Status)
                .aria_label(format!("{title} {desc}"))
                .occlude()
                .bg(tokens.background.alpha(0.8))
                .child(
                    div()
                        .debug_selector(move || format!("sftp-reconnect-card-{p}"))
                        .p(px(24.))
                        .min_w_0()
                        .rounded(px(12.))
                        .bg(tokens.secondary.alpha(0.9))
                        .border_1()
                        .border_color(tokens.border.alpha(0.6))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .child(directory_spinner(32., tokens.primary))
                        .child(
                            div()
                                .debug_selector(move || format!("sftp-reconnect-message-{p}"))
                                .max_w_full()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .text_center()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(div().child(title))
                                .child(
                                    div()
                                        .debug_selector(move || format!("sftp-reconnect-desc-{p}"))
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(tokens.muted_foreground)
                                        .child(desc),
                                ),
                        ),
                )
                .into_any_element(),
        );
    }
    let reusing = tab.connect_request.is_some() && tab.source_session_id.is_some();
    if !tab.loading || reusing || initial_loading {
        return None;
    }
    Some(
        layer
            .debug_selector(move || format!("sftp-navigation-loading-{p}"))
            .when(tab.view_mode == SftpViewMode::List, |el| {
                // A click on the current crumb refreshes it. Keep the toolbar
                // reachable for the second click that opens the path editor.
                if toolbar_interactive {
                    el.child(div().absolute().inset_0().top(px(SFTP_TOOLBAR_HEIGHT)).occlude())
                } else {
                    el.occlude()
                }
            })
            .bg(tokens.background.alpha(0.4))
            .child(loading(tab, p, tokens.muted_foreground))
            .into_any_element(),
    )
}
