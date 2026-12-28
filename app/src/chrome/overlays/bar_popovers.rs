use super::*;
mod sync_activity;

fn provider_icon(provider: Option<&str>, color: Hsla) -> AnyElement {
    let path = match provider {
        Some("github") => "icons/sync/github.svg",
        Some("google") => "icons/sync/google-drive.svg",
        Some("onedrive") => "icons/sync/one-drive.svg",
        other => {
            let name = match other {
                Some("webdav") => IconName::Server,
                Some("s3") => IconName::Database,
                Some(_) => IconName::Plug,
                None => IconName::Cloud,
            };
            return Icon::new(name).size(px(16.)).text_color(color).into_any_element();
        }
    };
    svg().path(path).size(px(16.)).text_color(color).into_any_element()
}

/// Official `SyncStatusButton` popover (`components/SyncStatusButton.tsx:219-424`, `w-80` = 320px)
/// anchored below TopTabs with transparent click-outside backdrop.
pub fn render_sync_status_popover<V: 'static>(
    tokens: &NetcattyTokens,
    summary: &SyncPopoverSummary,
    runtime: Option<&crate::runtime::sync_runtime::SyncRuntime>,
    trigger:Option<Bounds<Pixels>>,window:&Window,
    on_action: impl Fn(&mut V, OverlayAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let labels=crate::chrome::i18n::Messages::current(cx);
    let now = chrono::Utc::now().timestamp_millis();
    let history = runtime.map(|rt| rt.visible_history()).unwrap_or_default();
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let border = tokens.border;
    let hover_bg = tokens.secondary.alpha(0.75);
    let on_dismiss = on_action.clone();
    let on_settings_hdr = on_action.clone();
    let on_settings_cta = on_action.clone();
    let on_sync_now = on_action;
    let target=trigger.map(|b|b.bottom_right()).unwrap_or(point(window.viewport_size().width-px(12.),px(32.)));
    let width=(window.viewport_size().width-px(16.)).clamp(px(1.),px(320.));
    let syncing=summary.is_syncing;
    let stopping = summary.stop == Some(true);
    let can_stop = summary.stop == Some(false);
    let sync_action_label = labels.text(if stopping { "sync.stopping" } else if can_stop { "sync.stopSync" } else { "sync.syncNow" });
    let connected = summary.provider_name.is_some();

    let status_title = if stopping { labels.text("sync.stopping") } else if summary.is_syncing {
        labels.text("sync.syncing")
    } else if summary.error_message.is_some() {
        labels.text("sync.error")
    } else if summary.has_pending() {
        labels.text("sync.pending")
    } else if connected {
        labels.text("sync.active")
    } else {
        labels.text("sync.notConfigured")
    };

    deferred(
        div()
            .id("top-tabs-sync-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, w, cx| {
                    on_dismiss(v, OverlayAction::CloseAll, w, cx);
                }),
            )
            .child(
                anchored().anchor(Anchor::TopRight).position(point(target.x,target.y+px(8.))).snap_to_window_with_margin(px(8.)).child(div()
                    .id("top-tabs-sync-popover").debug_selector(||"top-tabs-sync-popover".into())
                    .w(width)
                    .max_h((window.viewport_size().height - px(16.)).max(px(1.)))
                    .rounded(px(10.0))
                    .bg(tokens.popover)
                    .border_1()
                    .border_color(border.alpha(0.65))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    // Header (`px-3 py-2.5 border-b border-border/60`)
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(border.alpha(0.60))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div().flex().text_color(summary.indicator().unwrap_or(muted))
                                            .child(summary.icon(
                                                "sync-header-spinner",
                                                if connected || summary.error_message.is_some() { IconName::Cloud } else { IconName::CloudOff },
                                                16., window,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .child(status_title),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sync-popover-settings-icon").debug_selector(|| "sync-popover-settings-icon".into())
                                    .role(Role::Button)
                                    .aria_label(labels.text("sync.settings"))
                                    .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(
                                        labels.text("sync.settings"),
                                    ).build(w, cx))
                                    .size(px(22.))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .hover(move |s| s.bg(hover_bg).text_color(fg))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        on_settings_hdr(v, OverlayAction::OpenSyncSettings, w, cx);
                                    }))
                                    .child(Icon::new(IconName::Settings).size(px(14.0))),
                            ),
                    )
                    // Body (`p-3`)
                    .child(
                        div().p(px(12.0)).child(if !connected {
                            div()
                                .py(px(16.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(
                                    div().debug_selector(|| "sync-disconnected-icon".into())
                                        .mb(px(8.)).size(px(32.))
                                        .child(Icon::new(IconName::CloudOff).size(px(32.)).text_color(muted)),
                                )
                                .child(
                                    div()
                                        .mb(px(4.)).text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .child(labels.text("sync.notConfigured")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .text_center()
                                        .child(labels.text("sync.autoSync.noProvider")),
                                )
                                .child(
                                    div()
                                        .id("sync-popover-open-settings-btn").debug_selector(||"sync-popover-open-settings-btn".into())
                                        .role(Role::Button).aria_label(labels.text("sync.settings"))
                                        .mt(px(12.))
                                        .w_full()
                                        .h(px(36.))
                                        .rounded(px(6.0))
                                        .bg(tokens.primary)
                                        .text_color(tokens.primary_foreground)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            on_settings_cta(
                                                v,
                                                OverlayAction::OpenSyncSettings,
                                                w,
                                                cx,
                                            );
                                        }))
                                        .child(labels.text("sync.settings")),
                                )
                                .into_any_element()
                        } else {
                            let provider_label =
                                summary.provider_name.clone().unwrap_or_default();
                            let account = summary
                                .account_label
                                .clone()
                                .unwrap_or_else(|| labels.text("sync.connected").to_string());
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .p(px(8.0))
                                        .rounded(px(8.0))
                                        .bg(tokens.muted.alpha(0.30))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(12.))
                                        .child(
                                            div()
                                                .debug_selector(|| "sync-provider-badge".into()).w(px(40.))
                                                .h(px(40.))
                                                .rounded(px(8.0))
                                                .bg(tokens.primary.alpha(0.10))
                                                .text_color(tokens.primary)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(provider_icon(summary.provider_id.as_deref(), tokens.primary)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .text_size(px(14.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(fg)
                                                        .flex().items_center().gap(px(8.))
                                                        .child(div().min_w_0().truncate().child(provider_label))
                                                        .child(div().debug_selector(|| "sync-provider-status".into())
                                                            .size(px(8.)).flex_shrink_0().rounded_full()
                                                            .bg(summary.indicator().unwrap_or(muted.alpha(0.30)))),
                                                )
                                                .child(
                                                    div()
                                                        .mt(px(2.)).truncate().text_size(px(12.))
                                                        .text_color(muted)
                                                        .child(account),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .grid()
                                        .grid_cols(2)
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .p(px(8.0))
                                                .rounded(px(8.0))
                                                .bg(tokens.muted.alpha(0.30))
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .text_size(px(10.0))
                                                        .text_color(muted)
                                                        .child(labels.text("cloudSync.conflict.local")),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(fg)
                                                        .child(format!("v{}", summary.local_version)),
                                                )
                                                .when_some(runtime, |el, rt| el.child(sync_activity::updated(
                                                    rt.state().local_updated_at_ms, now, labels, muted,
                                                ))),
                                        )
                                        .child(
                                            div()
                                                .p(px(8.0))
                                                .rounded(px(8.0))
                                                .bg(tokens.muted.alpha(0.30))
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .text_size(px(10.0))
                                                        .text_color(muted)
                                                        .child(labels.text("cloudSync.conflict.cloud")),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(14.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(fg)
                                                        .child(summary.remote_version.map(|v| format!("v{v}")).unwrap_or_else(|| "—".into())),
                                                )
                                                .when_some(runtime, |el, rt| el.child(sync_activity::updated(
                                                    rt.state().remote_updated_at_ms, now, labels, muted,
                                                ))),
                                        ),
                                )
                                .when(!history.is_empty(), |el| el.child(sync_activity::recent(&history, now, labels, tokens)))
                                .when_some(summary.error_message.as_deref(), |el, err| {
                                    el.child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(tokens.destructive)
                                            .child(crate::chrome::settings::sync_feedback::failure(err,labels)),
                                    )
                                })
                                .child(
                                    div()
                                        .id("sync-popover-sync-now-btn").debug_selector(||"sync-popover-sync-now-btn".into())
                                        .role(Role::Button).aria_label(sync_action_label)
                                        .w_full()
                                        .h(px(36.))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(border)
                                        .bg(tokens.background)
                                        .hover(move |s| s.bg(hover_bg))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            if can_stop { on_sync_now(v, OverlayAction::StopSync, w, cx); }
                                            else if !syncing {on_sync_now(v, OverlayAction::SyncNow, w, cx);}
                                        }))
                                        .when(syncing && !can_stop,|el|el.opacity(0.5))
                                        .child(summary.icon("sync-now-spinner", IconName::RefreshCw, 14., window))
                                        .child(sync_action_label),
                                )
                                .into_any_element()
                        }),
                    )),
            ),
    )
    .with_priority(Z_POPOVER)
}

