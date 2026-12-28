use super::*;
use gpui_kit::component::tooltip::Tooltip;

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
    let input_owner = window.window_handle().window_id();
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
    let subtitle = provider_subtitle(p, available, last_sync_ms, display_error.as_deref(), messages);
    let can_stop = p.connected && p.busy && view.stop_sync_status() == Some(false);
    let busy = messages.text(if p.connected && view.stop_sync_status() == Some(true) { "sync.stopping" } else if p.connected { "sync.syncing" } else { "cloudSync.provider.connecting" });

    let config_label = messages.text(if p.expanded { "common.close" } else { "cloudSync.provider.configure" });
    // Connected services expose several actions. Keep the name and
    // account readable when the sidebar leaves little horizontal space.
    let stacked = window.viewport_size().width < px(720.)
        || (p.connected && window.viewport_size().width < px(900.));
    let mut card = div()
        .w_full()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(if display_error.is_some() { tokens.destructive.alpha(0.55) } else if p.expanded {
            tokens.primary.alpha(0.55)
        } else {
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
                                        // Native manual credentials remain available even when adding
                                        // a second connection is blocked by the single-provider policy.
                                        .when(!p.is_plugin(), |el| el.child(
                                            div().id(SharedString::from(format!("sync-provider-settings-{pid}")))
                                                .tooltip(move |w,cx| Tooltip::new(config_label).build(w,cx))
                                                .child(NcButton::new(SharedString::from(format!("sync-provider-toggle-{pid}")), ui)
                                                    .accessibility_label(config_label)
                                                    .variant(NcButtonVariant::Ghost)
                                                    .size(NcButtonSize::IconXs).height(px(24.)).icon_size(px(14.))
                                                    .text_colors(tokens.muted_foreground, tokens.foreground)
                                                    .icon(if p.expanded {IconName::X} else {IconName::Settings2})
                                                    .disabled(p.busy)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(item) = this.state.sync_providers.get_mut(idx) {
                                                            if item.expanded && matches!(item.id.as_str(), "webdav" | "s3") {
                                                                this.clear_storage_form(idx, cx);
                                                            } else {
                                                                item.expanded = !item.expanded;
                                                            }
                                                        }
                                                        cx.notify();
                                                    })))
                                        ))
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
                        .when(!p.connected && pid == "github", |el| {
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
                        .when(!p.connected && (pid == "google" || pid == "onedrive"), |el| {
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
                        .when(!p.connected && !p.expanded && matches!(pid, "webdav" | "s3"), |row| {
                            row.child(NcButton::new(SharedString::from(format!("sync-provider-connect-{pid}")), ui)
                                .size(NcButtonSize::Sm).gap_px(px(4.)).font_size(px(14.))
                                .min_width(px(136.)).icon(IconName::Cloud).loading(p.busy)
                                .disabled(connect_disabled || p.busy)
                                .label(messages.text("cloudSync.provider.connect"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(item) = this.state.sync_providers.get_mut(idx) {
                                        item.expanded = true;
                                    }
                                    cx.notify();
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
                                            Ok(cfg) => this.open_gist_history(idx, cfg, cx),
                                            Err(msg) => {
                                                item.last_error = Some(msg);
                                                cx.notify();
                                            }
                                        }
                                    })),
                            )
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

    if p.expanded {
        let fields_el = render_provider_credential_fields(view, p, idx, tokens, ui, window, cx);
        card = card.child(
            div()
                .w_full()
                .pt(px(10.0))
                .border_t_1()
                .border_color(tokens.border.alpha(0.7))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .when(matches!(pid, "webdav" | "s3"), |form| {
                    let description = if pid == "webdav" { "cloudSync.webdav.desc" } else { "cloudSync.s3.desc" };
                    form.child(div().text_size(px(12.)).text_color(tokens.muted_foreground)
                        .child(messages.text(description)))
                })
                .child(fields_el)
                .when_some(display_error.clone(), |el, err| {
                    let provider = pid.to_owned();
                    el.child(
                        div()
                            .debug_selector(move || format!("sync-provider-error-{provider}"))
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.destructive.alpha(0.35))
                            .bg(tokens.destructive.alpha(0.08))
                            .text_size(px(11.5))
                            .text_color(tokens.destructive)
                            .child(err),
                    )
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(
                            NcButton::new(
                                SharedString::from(format!("sync-provider-test-{pid}")),
                                ui,
                            )
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Compact)
                            .disabled(connect_disabled || p.busy)
                            .icon(if matches!(pid, "webdav" | "s3") { IconName::Cloud } else { IconName::Zap })
                            .label(messages.text(if matches!(pid, "webdav" | "s3") { "common.save" } else { "cloudSync.provider.test" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let updated_creds = {
                                    let Some(item) = this.state.sync_providers.get(idx) else {
                                        return;
                                    };
                                    read_provider_creds_from_inputs(input_owner, &item.id, &item.creds, &this.state.storage_draft, &*cx)
                                };
                                if let Some(item) = this.state.sync_providers.get_mut(idx) {
                                    match build_sync_provider_config(&item.id, &updated_creds) {
                                        Ok(cfg) => {
                                            this.spawn_sync_test_connection(idx, cfg, updated_creds, cx);
                                        }
                                        Err(msg) => {
                                            item.last_error = Some(msg);
                                            cx.notify();
                                        }
                                    }
                                }
                            })),
                        )
                        .child(
                            NcButton::new(
                                SharedString::from(format!("sync-provider-pull-{pid}")),
                                ui,
                            )
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Compact)
                            .disabled(connect_disabled || p.busy)
                            .icon(IconName::Download)
                            .label(messages.text("cloudSync.provider.pull"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let updated_creds = {
                                    let Some(item) = this.state.sync_providers.get(idx) else {
                                        return;
                                    };
                                    read_provider_creds_from_inputs(input_owner, &item.id, &item.creds, &this.state.storage_draft, &*cx)
                                };
                                if let Some(item) = this.state.sync_providers.get_mut(idx) {
                                    match build_sync_provider_config(&item.id, &updated_creds) {
                                        Ok(cfg) => {
                                            item.creds = updated_creds;
                                            this.spawn_sync_pull(idx, cfg, cx);
                                        }
                                        Err(msg) => {
                                            item.last_error = Some(msg);
                                            cx.notify();
                                        }
                                    }
                                }
                            })),
                        )
                        .child(
                            NcButton::new(
                                SharedString::from(format!("sync-provider-push-{pid}")),
                                ui,
                            )
                            .variant(NcButtonVariant::Default)
                            .size(NcButtonSize::Compact)
                            .disabled(connect_disabled || p.busy)
                            .icon(IconName::Cloud)
                            .label(messages.text("cloudSync.provider.push"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let updated_creds = {
                                    let Some(item) = this.state.sync_providers.get(idx) else {
                                        return;
                                    };
                                    read_provider_creds_from_inputs(input_owner, &item.id, &item.creds, &this.state.storage_draft, &*cx)
                                };
                                if let Some(item) = this.state.sync_providers.get_mut(idx) {
                                    match build_sync_provider_config(&item.id, &updated_creds) {
                                        Ok(cfg) => {
                                            item.creds = updated_creds;
                                            this.spawn_sync_push(idx, cfg, cx);
                                        }
                                        Err(msg) => {
                                            item.last_error = Some(msg);
                                            cx.notify();
                                        }
                                    }
                                }
                            })),
                        ),
                ),
        );
    }
    card
}
