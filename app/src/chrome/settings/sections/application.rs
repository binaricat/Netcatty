use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn render_application_tab(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let hover_bg = tokens.secondary.alpha(0.65);

    let app_version = env!("CARGO_PKG_VERSION");
    let report_issue_url = build_github_issue_url(app_version, std::env::consts::OS);
    let action_rows: Vec<(&str, &str, IconName, &str, &str, String)> = vec![
        (
            "app-report-problem", "application-report-problem",
            IconName::Bug,
            messages.text("settings.application.reportProblem"),
            messages.text("settings.application.reportProblem.subtitle"),
            report_issue_url,
        ),
        (
            "app-community", "application-community",
            IconName::MessageCircle,
            messages.text("settings.application.community"),
            messages.text("settings.application.community.subtitle"),
            "https://github.com/binaricat/Netcatty/discussions".to_string(),
        ),
        (
            "app-github", "application-github",
            IconName::Github,
            messages.text("settings.application.github"),
            messages.text("settings.application.github.subtitle"),
            "https://github.com/binaricat/Netcatty".to_string(),
        ),
        (
            "app-whats-new", "application-whats-new",
            IconName::Newspaper,
            messages.text("settings.application.whatsNew"),
            messages.text("settings.application.whatsNew.subtitle"),
            "https://github.com/binaricat/Netcatty/releases".to_string(),
        ),
    ];

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(40.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(24.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(16.0))
                        .child(crate::chrome::app_logo(64., 14., tokens.primary))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(crate::chrome::app_wordmark(32., tokens.foreground, Some("Netcatty")))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(tokens.muted_foreground)
                                        .child(app_version),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            NcButton::new("settings-app-check-updates", &ui)
                                .variant(NcButtonVariant::Secondary)
                                .size(NcButtonSize::Default)
                                .icon(IconName::RefreshCcw)
                                .icon_size(px(16.0))
                                .font_size(px(14.0))
                                .gap_px(px(8.0))
                                .label(messages.text(if app_version.is_empty() || app_version == "0.0.0" {
                                    "settings.update.releaseNotes"
                                } else {
                                    "settings.update.checkForUpdates"
                                }))
                                .disabled(view.state.update_download.phase == netcatty_domain::release_check::UpdatePhase::Checking)
                                .on_click(cx.listener(|this, _, _, cx| this.check_release(cx)))
                                .at_setting("application-check-updates", view, cx),
                        )
                        .when_some(view.state.update_status.clone(), |el, status| {
                            el.child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.muted_foreground)
                                    .child(status),
                            )
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(action_rows.into_iter().map(
                    |(id, anchor, icon, title, subtitle, url)| {
                        let click_url = url.clone();
                        div()
                            .id(id)
                            .w_full()
                            .rounded(px(RADIUS_MD))
                            .px(px(12.0))
                            .py(px(12.0))
                            .gap(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&click_url)))
                            .child(
                                Icon::new(icon)
                                    .size(px(18.0))
                                    .text_color(tokens.muted_foreground),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .line_height(px(17.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(tokens.muted_foreground)
                                            .child(subtitle),
                                    ),
                            ).at_setting(anchor, view, cx)
                    },
                )),
        )
}
