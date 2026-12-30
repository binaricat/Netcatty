use super::*;
use crate::chrome::settings::GistHistoryModalState;

pub(in crate::chrome::settings) fn dialog(
    view: &SettingsWindowView,
    window: &Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    use crate::chrome::settings::{SettingsTab, SyncSubTab};
    if view.active_tab != SettingsTab::SyncCloud
        || view.state.sync_sub_tab != SyncSubTab::Providers
        || !view.state.sync_master_key_unlocked
    {
        return None;
    }
    let history = view.state.gist_history.as_ref()?;
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    // Electron's floating dialog has a tighter ambient shadow than the large settings modals.
    let mut shadow = ui.dialog_shadow();
    if let Some(ambient) = shadow.first_mut() {
        ambient.blur_radius = px(25.);
        ambient.offset.y = px(18.);
    }
    let panel = div()
        .id("sync-gist-history-scroll")
        .w(px(520.))
        .max_w_full()
        .max_h(window.viewport_size().height * 0.8)
        .overflow_y_scroll()
        .rounded(px(10.))
        .bg(tokens.background)
        .shadow(shadow)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(render(history, &tokens, &ui, window, cx));
    let backdrop = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, _, _, cx| {
                if !view
                    .state
                    .gist_history
                    .as_ref()
                    .is_some_and(|h| h.restoring)
                {
                    view.state.gist_history = None;
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        )
        .child(panel);
    Some(netcatty_ui::overlay::window_dialog_overlay(backdrop, window).into_any_element())
}

fn render(
    history: &GistHistoryModalState,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    window: &Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let mut panel = div()
        .id("sync-gist-history-panel")
        .debug_selector(|| "sync-gist-history-panel".into())
        .w_full()
        .p(px(24.))
        .rounded(px(10.))
        .bg(tokens.background)
        .border_1()
        .border_color(tokens.border)
        .flex()
        .flex_col()
        .relative()
        .gap(px(16.))
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(tokens.muted_foreground)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pr(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .line_height(px(24.))
                        .text_color(tokens.foreground)
                        .child(
                            svg()
                                .path("icons/ai/history.svg")
                                .size(px(18.))
                                .flex_shrink_0()
                                .text_color(tokens.foreground),
                        )
                        .child(m.text("cloudSync.revisionHistory.title")),
                )
                .child(m.text("cloudSync.revisionHistory.description")),
        )
        .child(
            div().absolute().top(px(16.)).right(px(16.)).child(
                NcButton::new("sync-gist-history-close", ui)
                    .size(NcButtonSize::IconXs)
                    .height(px(24.))
                    .variant(NcButtonVariant::Ghost)
                    .disabled(history.restoring)
                    .icon(IconName::X)
                    .icon_size(px(16.))
                    .text_colors(tokens.muted_foreground, tokens.foreground)
                    .accessibility_label(m.text("common.close"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.gist_history = None;
                        cx.notify();
                    })),
            ),
        );
    if let Some(err) = &history.error {
        panel = panel.child(
            div()
                .debug_selector(|| "sync-gist-history-error".into())
                .border_1()
                .border_color(tokens.destructive.alpha(0.2))
                .bg(tokens.destructive.alpha(0.1))
                .rounded(px(10.))
                .p(px(12.))
                .text_color(tokens.destructive)
                .child(crate::chrome::settings::sync_feedback::failure(err, m)),
        );
    }
    let spinner = || {
        Icon::new(IconName::LoaderCircle)
            .size(px(24.))
            .with_animation(
                "sync-gist-loading",
                Animation::new(std::time::Duration::from_secs(1)).repeat(),
                |icon, phase| icon.transform(Transformation::rotate(percentage(phase))),
            )
    };
    if history.loading {
        return panel.child(div().py(px(32.)).flex().justify_center().child(spinner()));
    }
    if let (Some(sha), Some(summary)) = (&history.selected_sha, &history.preview_summary) {
        let short = sha.chars().take(8).collect::<String>();
        let sha = sha.clone();
        return panel
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(tokens.border)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.foreground)
                            .child(m.text("cloudSync.revisionHistory.revisionPreview")),
                    )
                    .when_some(summary.device.clone().filter(|s| !s.is_empty()), |col, device| {
                        col.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .truncate()
                                .child(format!(
                                    "{}: {} · v{}",
                                    m.text("cloudSync.revisionHistory.device"),
                                    device,
                                    summary.version
                                )),
                        )
                    })
                    .child(
                        div().w_full().grid().grid_cols(2).gap(px(8.)).children(
                            [
                                "cloudSync.revisionHistory.hosts",
                                "cloudSync.revisionHistory.keys",
                                "cloudSync.revisionHistory.snippets",
                                "cloudSync.revisionHistory.notes",
                                "cloudSync.revisionHistory.identities",
                            ]
                            .into_iter()
                            .zip(summary.counts)
                            .map(|(key, count)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .bg(tokens.muted.alpha(0.3))
                                    .rounded(px(4.))
                                    .px(px(8.))
                                    .py(px(4.))
                                    .child(m.text(key))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.foreground)
                                            .child(count.to_string()),
                                    )
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(16.))
                    .child(
                        NcButton::new("sync-gist-history-back", ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Default)
                            .font_size(px(14.))
                            .disabled(history.restoring)
                            .label(m.text("common.back"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(h) =
                                    this.state.gist_history.as_mut().filter(|h| !h.restoring)
                                {
                                    h.selected_sha = None;
                                    h.preview_summary = None;
                                    h.error = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        NcButton::new(SharedString::from(format!("sync-gist-restore-{short}")), ui)
                            .size(NcButtonSize::Default)
                            .font_size(px(14.))
                            .icon(IconName::Download)
                            .icon_size(px(14.))
                            .gap_px(px(4.))
                            .loading(history.restoring)
                            .disabled(!history.can_restore(&sha))
                            .label(m.text("cloudSync.revisionHistory.restoreButton"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.restore_gist_revision(sha.clone(), cx)
                            })),
                    ),
            );
    }
    if history.revisions.is_empty() {
        return panel.child(
            div()
                .py(px(32.))
                .flex()
                .justify_center()
                .child(m.text("cloudSync.revisionHistory.empty")),
        );
    }
    let preview_loading = history.selected_sha.is_some();
    // Keep the title and close affordance visible when the history is long.
    let mut list = div()
        .id("sync-gist-revisions")
        .max_h((window.viewport_size().height * 0.8 - px(116.)).max(px(58.)))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(4.));
    for (idx, rev) in history.revisions.iter().enumerate() {
        let sha = rev.version.clone();
        let short = sha.chars().take(8).collect::<String>();
        let label = if idx == 0 {
            m.text("cloudSync.revisionHistory.current").to_owned()
        } else {
            format!(
                "{} #{}",
                m.text("cloudSync.revisionHistory.revision"),
                history.revisions.len() - idx
            )
        };
        let date = chrono::DateTime::parse_from_rfc3339(&rev.committed_at)
            .map(|time| {
                crate::chrome::settings::sync_dialogs::format_sync_timestamp_ms(
                    Some(time.timestamp_millis()),
                    &m,
                )
            })
            .unwrap_or_else(|_| rev.committed_at.clone());
        let selector = format!("sync-gist-preview-{short}");
        let hash = sha.chars().take(7).collect::<String>();
        list = list.child(
            div()
                .id(SharedString::from(sha.clone()))
                .flex_shrink_0()
                .debug_selector(move || selector.clone())
                .when(!preview_loading, |row| {
                    row.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        this.preview_gist_revision(sha.clone(), cx)
                    }))
                })
                .w_full()
                .rounded(px(10.))
                .p(px(10.))
                .border_1()
                .border_color(if idx == 0 {
                    tokens.primary.alpha(0.2)
                } else {
                    tokens.border.alpha(0.)
                })
                .bg(if idx == 0 {
                    tokens.primary.alpha(0.05)
                } else {
                    tokens.background
                })
                .hover(move |row| row.bg(tokens.list_item_hover_bg()).border_color(tokens.border))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_color(tokens.foreground)
                                .font_weight(FontWeight::MEDIUM)
                                .child(label),
                        )
                        .child(div().text_size(px(12.)).line_height(px(16.)).child(date)),
                )
                .child(
                    div()
                        .font_family(if cfg!(target_os = "macos") {
                            "Menlo"
                        } else {
                            crate::theme::MONO_FONT_FAMILY
                        })
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .child(hash),
                ),
        );
    }
    panel.child(list).when(preview_loading, |panel| {
        panel.child(
            div()
                .debug_selector(|| "sync-gist-preview-loading".into())
                .absolute()
                .inset_0()
                .rounded(px(10.))
                .bg(tokens.background.alpha(0.5))
                .flex()
                .items_center()
                .justify_center()
                .child(spinner()),
        )
    })
}
