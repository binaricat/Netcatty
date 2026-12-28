use gpui_kit::component::tooltip::Tooltip;
use super::*;
use super::super::sync_oauth;

mod dialog;
pub(in crate::chrome::settings) use dialog::render as provider_dialog;

mod labels;
pub(in crate::chrome::settings) mod revisions;
use labels::*;


pub(super) fn render_provider_card(
    view: &SettingsWindowView,
    p: &CloudProviderState,
    idx: usize,
    last_sync_ms: Option<u64>,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let icon_color = if p.connected {tokens.primary} else {tokens.muted_foreground};
    let logo = match p.id.as_str() {
        "github" => Some("icons/sync/github.svg"),
        "google" => Some("icons/sync/google-drive.svg"),
        "onedrive" => Some("icons/sync/one-drive.svg"),
        _ => None,
    };
    let icon = if let Some(path) = logo {
        svg().path(path).size(px(24.)).text_color(icon_color).into_any_element()
    } else {
        let glyph = match p.id.as_str() {
            "webdav" => IconName::Server,
            "s3" => IconName::Database,
            _ => IconName::Cloud,
        };
        Icon::new(glyph).size(px(24.)).text_color(icon_color).into_any_element()
    };
    let available = !p.is_plugin() || p.plugin.is_some();
    let dot_color = if p.last_error.is_some() { tokens.destructive } else if p.busy { tokens.primary } else if p.connected && available {
        rgb(0x00c950).into()
    } else {
        tokens.muted_foreground.alpha(0.45)
    };
    let pid = p.id.as_str();
    let oauth_id = if pid == "google" { "google" } else { "onedrive" };
    let connect_disabled = connection_blocked(view, p) || (pid == "github" && view.state.gist_history.is_some());
    let name = provider_name(p, messages);
    let is_browser_oauth_connecting = view
        .state
        .sync_browser_oauth
        .as_ref()
        .is_some_and(|flow| flow.provider_id == pid);
    let has_refresh_token = match pid {
        "google" => !p.creds.google_refresh_token.trim().is_empty(),
        "onedrive" => !p.creds.onedrive_refresh_token.trim().is_empty(),
        _ => false,
    };
    let display_error = p.last_error.as_deref().map(|err| provider_error(pid, &name, err, messages));
    // A retained address is also normal after an explicit disconnect. Even an
    // empty native roster supersedes the desktop connection status.
    let needs_login = pid == "webdav" && !p.connected && !p.busy && display_error.is_none()
        && view.settings_runtime.as_ref().is_some_and(|settings| {
            settings.local_ui::<serde_json::Value>("cloudProviderConnections").is_none()
                && settings.local_ui::<serde_json::Value>("desktopSyncDrafts")
                    .is_some_and(|drafts| drafts["webdav"]["wasConnected"] == true)
        });
    let subtitle = if needs_login {
        messages.text("cloudSync.task.credentials").into()
    } else {
        provider_subtitle(p, available, last_sync_ms, display_error.as_deref(), messages)
    };
    let can_stop = p.connected && p.busy && view.stop_sync_status() == Some(false);
    let busy = messages.text(if p.connected && view.stop_sync_status() == Some(true) { "sync.stopping" } else if p.connected { "sync.syncing" } else { "cloudSync.provider.connecting" });

    // A build without a browser client can still connect with a personal token.
    let manual = !is_browser_oauth_connecting && match pid {
        "github" => sync_oauth::github_oauth_client_id().is_empty(),
        "google" => sync_oauth::google_oauth_client_id().is_empty(),
        "onedrive" => sync_oauth::onedrive_oauth_client_id().is_empty(),
        _ => false,
    };
    let configure = matches!(pid, "webdav" | "s3") || manual;
    // Connected services expose several actions. Keep the name and
    // account readable when the sidebar leaves little horizontal space.
    let stacked = window.viewport_size().width < px(720.)
        || (p.connected && window.viewport_size().width < px(900.));
    let card = div()
        .w_full()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(if display_error.is_some() { tokens.destructive.alpha(0.55) } else {
            tokens.border
        })
        .bg(if p.connected {tokens.card} else {tokens.muted.alpha(0.3)})
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        // Header row
        .child(
            div()
                .w_full()
                .flex()
                .when(stacked, |row| row.flex_col().items_start())
                .when(!stacked, |row| row.flex_row().items_center().justify_between())
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(16.0))
                        .min_w_0()
                        .when(stacked, |info| info.w_full())
                        .when(!stacked, |info| info.flex_1())
                        .overflow_hidden()
                        .child(div().size(px(48.)).rounded(px(10.)).flex_shrink_0()
                            .bg(if p.connected {tokens.primary.alpha(0.1)} else {tokens.muted})
                            .flex().items_center().justify_center()
                            .child(icon))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(16.)).line_height(px(24.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tokens.foreground)
                                                .min_w_0()
                                                .truncate()
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .size(px(8.)).flex_shrink_0()
                                                .rounded(px(RADIUS_FULL))
                                                .bg(dot_color),
                                        )
                                        .when(p.busy, |el| {
                                            el.child(
                                                NcBadge::new(busy, ui)
                                                    .variant(NcBadgeVariant::Info),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0)).line_height(px(16.))
                                        .id(SharedString::from(format!("sync-provider-subtitle-{pid}")))
                                        .text_color(if display_error.is_some() { tokens.destructive } else { tokens.muted_foreground })
                                        .w_full()
                                        .truncate()
                                        .child(subtitle)
                                        .when_some(display_error.clone(), |row, text| {
                                            row.debug_selector(|| "sync-provider-error".into())
                                                .tooltip(move |window,cx| Tooltip::new(text.clone()).build(window,cx))
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_end()
                        .items_center()
                        .gap(px(8.0))
                        .when(stacked, |actions| actions.w_full())
                        .when(!stacked, |actions| actions.max_w(gpui_kit::relative(0.62)))
                        .when(!p.connected && !manual && pid == "github", |el| {
                            el.child(
                                NcButton::new("sync-provider-oauth-github", ui)
                                    .variant(NcButtonVariant::Default)
                                    .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                    .min_width(px(136.)).icon(IconName::Cloud).loading(p.busy)
                                    .disabled(connect_disabled || p.busy)
                                    .label(messages.text("cloudSync.provider.connect"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_github_device_flow(idx, None, None, window, cx);
                                    })),
                            )
                        })
                        .when(!p.connected && !manual && (pid == "google" || pid == "onedrive"), |el| {
                            if is_browser_oauth_connecting {
                                el.child(
                                    NcButton::new(
                                        SharedString::from(format!(
                                            "sync-provider-cancel-oauth-{pid}"
                                        )),
                                        ui,
                                    )
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                    .min_width(px(136.)).icon(IconName::X).label(messages.text("common.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_browser_oauth_connect(cx);
                                    })),
                                )
                            } else {
                                el.child(
                                    NcButton::new(
                                        SharedString::from(format!("sync-provider-oauth-{pid}")),
                                        ui,
                                    )
                                    .variant(NcButtonVariant::Default)
                                    .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                    .min_width(px(136.)).icon(IconName::Cloud).loading(p.busy)
                                    .disabled(connect_disabled || p.busy)
                                    .label(messages.text("cloudSync.provider.connect"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_browser_oauth_connect(
                                            idx, oauth_id, None, None, None, true, window, cx,
                                        );
                                    })),
                                )
                            }
                        })
                        .when(!p.connected && configure, |row| {
                            let id = if manual { format!("sync-provider-oauth-{pid}") } else { format!("sync-provider-connect-{pid}") };
                            row.child(NcButton::new(SharedString::from(id), ui)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .min_width(px(136.)).icon(IconName::Cloud).loading(p.busy)
                                .disabled(connect_disabled || p.busy)
                                .label(messages.text("cloudSync.provider.connect"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_provider_dialog(idx, window, cx);
                                })))
                        })
                        .when(p.connected && has_refresh_token, |el| {
                            el.child(
                                NcButton::new(
                                    SharedString::from(format!(
                                        "sync-provider-refresh-oauth-{pid}"
                                    )),
                                    ui,
                                )
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .disabled(p.busy)
                                .icon(IconName::RefreshCw)
                                .label(messages.text("common.refresh"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.refresh_oauth_provider_token(idx, None, None, window, cx);
                                })),
                            )
                        })
                        .when(p.is_plugin() && p.missing_slot.is_none(), |el| {
                            let id = p.id.clone();
                            el.child(NcButton::new(SharedString::from(format!("sync-provider-connect-{pid}")), ui)
                                .variant(if p.connected {NcButtonVariant::Outline} else {NcButtonVariant::Default})
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .disabled(connect_disabled || p.busy || p.plugin.is_none())
                                .label(messages.text(if p.connected { "common.edit" } else { "cloudSync.provider.connect" }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_sync_plugin(&id,cx);
                                })))
                        })
                        .when(p.connected && available, |row| {
                            row.child(NcButton::new(SharedString::from(format!("sync-provider-sync-{pid}")), ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .disabled(!can_stop && (view.state.sync_providers.iter().any(|item| item.busy)
                                    || view.stop_sync_status().is_some() || view.state.sync_manual_review.is_some() || view.state.sync_blocked_finding.is_some()))
                                .icon(IconName::RefreshCw).loading(p.busy && !can_stop)
                                .label(messages.text(if can_stop { "sync.stopSync" } else if p.busy && view.stop_sync_status() == Some(true) { "sync.stopping" } else { "cloudSync.provider.sync" }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if can_stop { this.request_stop_sync(cx); } else { this.sync_one_provider(idx, cx); }
                                })))
                        })
                        .when(pid == "github" && p.connected, |row| {
                            row.child(
                                NcButton::new("sync-provider-history-github", ui)
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                    .disabled(p.busy || view.state.gist_history.is_some())
                                    .accessibility_label(messages.text("cloudSync.revisionHistory.viewButton"))
                                    .content(div().flex().items_center().gap(px(4.))
                                        .child(svg().path("icons/ai/history.svg").size(px(14.)).text_color(tokens.foreground))
                                        .child(messages.text("cloudSync.revisionHistory.viewButton")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let Some(item) = this.state.sync_providers.get_mut(idx) else { return; };
                                        match build_sync_provider_config(&item.id, &item.creds) {
                                            Ok(cfg) => this.open_gist_history(cfg, cx),
                                            Err(msg) => {
                                                item.last_error = Some(msg);
                                                cx.notify();
                                            }
                                        }
                                    })),
                            )
                        })
                        .when(p.connected && configure, |row| {
                            row.child(NcButton::new(SharedString::from(format!("sync-provider-edit-{pid}")), ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .icon(IconName::Settings2)
                                .disabled(p.busy || view.state.gist_history.is_some())
                                .label(messages.text("action.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_provider_dialog(idx, window, cx);
                                })))
                        })
                        .when(p.connected || p.missing_slot.is_some(), |el| {
                            let id = p.id.clone();
                            el.child(
                                NcButton::new(
                                    SharedString::from(format!("sync-provider-disconnect-{pid}")),
                                    ui,
                                )
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .disabled(p.busy || (pid == "github" && view.state.gist_history.is_some()))
                                .icon(IconName::CloudOff)
                                .text_colors(tokens.muted_foreground, tokens.destructive)
                                .label(messages.text("cloudSync.provider.disconnect"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.request_disconnect(&id, cx);
                                })),
                            )
                        }),
                ),
        );

    card
}

/// Manual transfers use the saved connection, independently of the setup dialog.
pub(super) fn transfer_rows(
    view: &SettingsWindowView,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> Vec<AnyElement> {
    let messages = netcatty_ui::i18n::Messages::current(cx);
    let mut rows = Vec::new();
    for (idx, p) in view.state.sync_providers.iter().enumerate() {
        if !p.connected || p.is_plugin() {
            continue;
        }
        let id = &p.id;
        let mut transfers = div().flex().gap(px(8.));
        for (action, key, icon) in [
            ("pull", "cloudSync.provider.pull", IconName::Download),
            ("push", "cloudSync.provider.push", IconName::Cloud),
        ] {
            transfers = transfers.child(
                NcButton::new(
                    SharedString::from(format!("sync-provider-{action}-{id}")),
                    &ui,
                )
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Sm)
                .label(messages.text(key))
                .icon(icon)
                .disabled(p.busy || connection_blocked(view, p))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let p = &mut this.state.sync_providers[idx];
                    match build_sync_provider_config(&p.id, &p.creds) {
                        Ok(config) => {
                            if action == "pull" {
                                this.spawn_sync_pull(idx, config, cx);
                            } else {
                                this.spawn_sync_push(idx, config, cx);
                            }
                        }
                        Err(err) => {
                            p.last_error = Some(err);
                            cx.notify();
                        }
                    }
                })),
            );
        }
        rows.push(setting_row(tokens, provider_name(p, messages), p.account.as_deref(), transfers));
    }
    rows
}
