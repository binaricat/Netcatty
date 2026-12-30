use super::*;

pub(super) const UNLOCK_DIALOG_INPUT: &str = "settings.sync.unlock_dialog.key";

#[derive(Default)]
pub(in crate::chrome::settings) struct UnlockDialogState {
    pub show_key: bool,
    pub busy: bool,
    pub error: Option<String>,
}

/// Active v1 sync conflict state shown inside `ConflictModal` (`CloudSyncControls.tsx:567-708`).
pub(crate) struct ActiveConflictState {
    pub provider_idx: usize,
    pub info: netcatty_domain::models::ConflictInfo,
    pub remote_payload: SyncPayload,
}

pub(super) fn entity_label_key(key: CloudSyncPayloadEntityKey) -> &'static str {
    match key {
        CloudSyncPayloadEntityKey::Hosts => "sync.entityType.hosts",
        CloudSyncPayloadEntityKey::Keys => "sync.entityType.keys",
        CloudSyncPayloadEntityKey::Identities => "sync.entityType.identities",
        CloudSyncPayloadEntityKey::ProxyProfiles => "sync.entityType.proxyProfiles",
        CloudSyncPayloadEntityKey::Snippets => "sync.entityType.snippets",
        CloudSyncPayloadEntityKey::CustomGroups => "sync.entityType.customGroups",
        CloudSyncPayloadEntityKey::SnippetPackages => "sync.entityType.snippetPackages",
        CloudSyncPayloadEntityKey::Notes => "cloudSync.conflict.entity.notes",
        CloudSyncPayloadEntityKey::NoteGroups => "cloudSync.conflict.entity.noteGroups",
        CloudSyncPayloadEntityKey::PortForwardingRules => "sync.entityType.portForwardingRules",
        CloudSyncPayloadEntityKey::BrowserBookmarks => "cloudSync.conflict.entity.browserBookmarks",
        CloudSyncPayloadEntityKey::GroupConfigs => "sync.entityType.groupConfigs",
        CloudSyncPayloadEntityKey::MonitorPanels => "sync.entityType.monitorPanels",
        CloudSyncPayloadEntityKey::AiSessions => "ai.chatHistory.title",
    }
}

pub(super) fn conflict_entity_label_key(key: SyncChangeEntityKey) -> &'static str {
    match key {
        SyncChangeEntityKey::Hosts => "cloudSync.conflict.entity.hosts",
        SyncChangeEntityKey::Keys => "cloudSync.conflict.entity.keys",
        SyncChangeEntityKey::Identities => "cloudSync.conflict.entity.identities",
        SyncChangeEntityKey::ProxyProfiles => "cloudSync.conflict.entity.proxyProfiles",
        SyncChangeEntityKey::Snippets => "cloudSync.conflict.entity.snippets",
        SyncChangeEntityKey::Notes => "cloudSync.conflict.entity.notes",
        SyncChangeEntityKey::NoteGroups => "cloudSync.conflict.entity.noteGroups",
        SyncChangeEntityKey::CustomGroups => "cloudSync.conflict.entity.customGroups",
        SyncChangeEntityKey::SnippetPackages => "cloudSync.conflict.entity.snippetPackages",
        SyncChangeEntityKey::PortForwardingRules => "cloudSync.conflict.entity.portForwardingRules",
        SyncChangeEntityKey::BrowserBookmarks => "cloudSync.conflict.entity.browserBookmarks",
        SyncChangeEntityKey::GroupConfigs => "cloudSync.conflict.entity.groupConfigs",
        SyncChangeEntityKey::MonitorPanels => "monitor.title",
        SyncChangeEntityKey::AiSessions => "cloudSync.aiSessions.title",
        SyncChangeEntityKey::Settings => "cloudSync.conflict.entity.settings",
    }
}

/// Format shrink-blocked reason text matching `SyncBlockedBanner.tsx:15-28`.
pub(crate) fn format_shrink_blocked_reason(
    finding: &ShrinkFinding,
    labels: &crate::chrome::i18n::Messages,
) -> String {
    let entity_label = finding
        .entity_type
        .map(|k| labels.text(entity_label_key(k)))
        .unwrap_or("items");
    let percent = if finding.base_count > 0 {
        ((finding.lost as f64 / finding.base_count as f64) * 100.0).round() as usize
    } else {
        0
    };
    match finding.reason {
        Some(ShrinkReason::BulkShrink) | None => labels
            .text("sync.blocked.reason.bulkShrink")
            .replace("{lost}", &finding.lost.to_string())
            .replace("{baseCount}", &finding.base_count.to_string())
            .replace("{entityType}", entity_label)
            .replace("{percent}", &percent.to_string()),
        Some(ShrinkReason::LargeShrink) => labels
            .text("sync.blocked.reason.largeShrink")
            .replace("{lost}", &finding.lost.to_string())
            .replace("{entityType}", entity_label),
    }
}

/// Format timestamp ms as a readable UTC/local label (or `"Never"` if None).
pub(crate) fn format_sync_timestamp_ms(
    ts_ms: Option<i64>,
    labels: &crate::chrome::i18n::Messages,
) -> String {
    let Some(ms) = ts_ms else {
        return labels.text("cloudSync.lastSync.never").to_string();
    };
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .map(|dt| {
            let pattern = match labels.locale() {
                "en" | "en-US" => "%-m/%-d/%Y, %-I:%M:%S %p",
                "zh-CN" => "%Y/%-m/%-d %H:%M:%S",
                _ => "%Y-%m-%d %H:%M:%S",
            };
            dt.with_timezone(&chrono::Local).format(pattern).to_string()
        })
        .unwrap_or_else(|| labels.text("cloudSync.lastSync.never").to_string())
}

/// Render `SyncBlockedBanner` (`components/sync/SyncBlockedBanner.tsx`).
pub(in crate::chrome::settings) fn render_sync_blocked_banner(
    finding: &ShrinkFinding,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let labels = crate::chrome::i18n::Messages::current(cx);
    let amber = hsl(38.0, 92.0, 50.0);
    let reason_text = format_shrink_blocked_reason(finding, &labels);

    div()
        .id("sync-blocked-banner")
        .role(Role::Alert)
        .debug_selector(|| "sync-blocked-banner".into())
        .w_full()
        .rounded(px(RADIUS_MD))
        .border_1()
        .border_color(amber.alpha(0.40))
        .bg(amber.alpha(0.10))
        .p(px(16.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .size(px(16.0))
                        .text_color(amber),
                )
                .child(
                    div()
                        .text_size(px(16.0))
                        .line_height(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.foreground)
                        .child(labels.text("sync.blocked.title")),
                ),
        )
        .child(
            div()
                .id("sync-blocked-reason")
                .debug_selector(|| "sync-blocked-reason".into())
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(tokens.foreground)
                .child(reason_text),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(tokens.foreground.alpha(0.7))
                .child(labels.text("sync.blocked.detail")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    NcButton::new("sync-blocked-restore-btn", ui)
                        .variant(NcButtonVariant::Default)
                        .size(NcButtonSize::Sm)
                        .font_size(px(14.))
                        .label(labels.text("sync.blocked.restoreButton"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sync_sub_tab = SyncSubTab::Status;
                            this.state.sync_last_status =
                                crate::chrome::i18n::Messages::current(cx).text("cloudSync.localBackups.title").into();
                            cx.notify();
                        })),
                )
                .child(
                    NcButton::new("sync-blocked-force-push-btn", ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Sm)
                        .font_size(px(14.))
                        .label(labels.text("sync.blocked.forcePushButton"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.sync_force_push_confirm_open = true;
                            cx.notify();
                        })),
                ),
        )
        .into_any_element()
}

/// Render Force-Push Confirmation Modal (`CloudSyncDialogs.tsx:867-938`).
pub(in crate::chrome::settings) fn render_force_push_confirm_dialog(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if !view.state.sync_force_push_confirm_open {
        return None;
    }
    let finding = view.blocked_sync_finding()?;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let entity_label = finding
        .entity_type
        .map(|k| labels.text(entity_label_key(k)))
        .unwrap_or("items");
    let body = labels
        .text("sync.forcePush.body")
        .replace("{lost}", &finding.lost.to_string())
        .replace("{entityType}", entity_label);

    let footer = div()
        .flex()
        .flex_row()
        .justify_end()
        .gap(px(8.0))
        .child(
            NcButton::new("sync-force-push-cancel", &ui)
                .variant(NcButtonVariant::Outline)
                .font_size(px(14.))
                .label(labels.text("sync.forcePush.cancel"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.state.sync_force_push_confirm_open = false;
                    cx.notify();
                })),
        )
        .child(
            NcButton::new("sync-force-push-confirm", &ui)
                .variant(NcButtonVariant::Destructive)
                .font_size(px(14.))
                .label(labels.text("sync.forcePush.confirm"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.confirm_force_push(cx);
                })),
        );

    let dialog = NcDialog::new(
        "sync-force-push-dialog",
        labels.text("sync.forcePush.title"),
        &ui,
    )
    .width(512.)
    .shadcn_layout()
    .backdrop_alpha(0.)
    .title_line_height(24.75)
    .on_close(cx.listener(|v, _, _, cx| {
        v.state.sync_force_push_confirm_open = false;
        cx.notify();
    }))
    .child(
        div()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(tokens.foreground)
            .child(body),
    )
    .footer(footer);

    Some(dialog.into_any_element())
}

/// Render `ConflictModal` (`CloudSyncControls.tsx:567-708`).
pub(in crate::chrome::settings) fn render_conflict_modal(
    view: &SettingsWindowView,
    window: &Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let review = view.state.sync_manual_review.as_ref();
    let info = review
        .and_then(|r| r.conflict.as_ref())
        .or_else(|| view.state.sync_active_conflict.as_ref().map(|c| &c.info))?;
    let busy = view.state.sync_providers.iter().any(|p| p.busy);
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let amber = hsl(38.0, 92.0, 50.0);

    let mut change_rows: Vec<(String, String)> = Vec::new();
    if let Some(ref summary) = info.change_summary {
        for (&entity_key, counts) in &summary.by_entity {
            let local_total = counts.added.local + counts.modified.local + counts.deleted.local;
            let remote_total = counts.added.remote + counts.modified.remote + counts.deleted.remote;
            let conflict_total = summary
                .conflicts
                .iter()
                .filter(|c| c.entity_type == entity_key)
                .count();
            if local_total > 0 || remote_total > 0 || conflict_total > 0 {
                let entity_name = labels
                    .text(conflict_entity_label_key(entity_key))
                    .to_string();
                let counts_str = labels
                    .text("cloudSync.conflict.detailsCounts")
                    .replace("{local}", &local_total.to_string())
                    .replace("{cloud}", &remote_total.to_string())
                    .replace("{conflicts}", &conflict_total.to_string());
                change_rows.push((entity_name, counts_str));
            }
        }
    }

    let version_card = |title: &'static str, version: u64, timestamp, device: Option<String>| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .p(px(16.))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.muted.alpha(0.3))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .mb(px(8.))
                    .child(title),
            )
            .child(
                div()
                    .text_color(tokens.foreground)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .mb(px(4.))
                    .child(format!("v{version}")),
            )
            .child(if timestamp > 0 {
                format_sync_timestamp_ms(Some(timestamp), &labels)
            } else {
                "—".to_owned()
            })
            .when_some(device, |card, name| card.child(name))
    };
    let title = labels.text("cloudSync.conflict.title");
    let body = div()
        .id("sync-conflict-body")
        .min_h_0()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .pr(px(4.))
                .pb(px(24.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .mb(px(16.))
                        .child(
                            div()
                                .size(px(40.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(amber.alpha(0.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .size(px(20.))
                                        .text_color(amber),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .line_height(px(28.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .text_color(tokens.muted_foreground)
                                        .child(labels.text("cloudSync.conflict.desc")),
                                ),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap(px(16.))
                        .when(window.viewport_size().width < px(640.), |row| {
                            row.flex_col()
                        })
                        .child(version_card(
                            labels.text("cloudSync.conflict.local"),
                            info.local_version,
                            info.local_updated_at,
                            info.local_device_name.clone(),
                        ))
                        .child(version_card(
                            labels.text("cloudSync.conflict.cloud"),
                            info.remote_version,
                            info.remote_updated_at,
                            info.remote_device_name.clone(),
                        )),
                )
                .when(!change_rows.is_empty(), |body| {
                    body.child(
                        div()
                            .w_full()
                            .mt(px(24.))
                            .p(px(12.))
                            .rounded(px(RADIUS_LG))
                            .border_1()
                            .border_color(tokens.border)
                            .bg(tokens.muted.alpha(0.2))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(tokens.muted_foreground)
                            .child(labels.text("cloudSync.conflict.detailsTitle"))
                            .children(change_rows.into_iter().map(|(entity, counts)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_size(px(14.))
                                            .line_height(px(20.))
                                            .text_color(tokens.foreground)
                                            .child(entity),
                                    )
                                    .child(counts)
                            })),
                    )
                })
                .when_some(review.and_then(|r| r.error.clone()), |body, error| {
                    body.child(
                        div()
                            .mt(px(12.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(tokens.destructive)
                            .child(super::super::sync_feedback::failure(&error,labels)),
                    )
                }),
        );
    let footer = div()
        .w_full()
        .flex_shrink_0()
        .pt(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            NcButton::new("sync-conflict-keep-local", &ui)
                .variant(NcButtonVariant::Outline)
                .full_width()
                .disabled(busy || (review.is_some() && info.change_summary.is_none()))
                .font_size(px(14.))
                .icon(IconName::Cloud)
                .icon_size(px(14.))
                .gap_px(px(8.))
                .label(labels.text("cloudSync.conflict.keepLocal"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.resolve_active_sync_conflict(ConflictResolution::UseLocal, cx)
                })),
        )
        .child(
            NcButton::new("sync-conflict-use-cloud", &ui)
                .full_width()
                .disabled(busy)
                .font_size(px(14.))
                .icon(IconName::Download)
                .icon_size(px(14.))
                .gap_px(px(8.))
                .label(labels.text("cloudSync.conflict.useCloud"))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.resolve_active_sync_conflict(ConflictResolution::UseRemote, cx)
                })),
        );
    let card = div()
        .id("sync-conflict-modal")
        .debug_selector(|| "sync-conflict-modal".into())
        .role(Role::Dialog)
        .aria_label(title)
        .relative()
        .w(px(512.))
        .max_w_full()
        .max_h((window.viewport_size().height - px(32.)).max(px(1.)))
        .flex()
        .flex_col()
        .p(px(24.))
        .bg(tokens.background)
        .text_color(tokens.foreground)
        .rounded(px(RADIUS_LG))
        .shadow(ui.dialog_shadow())
        .child(body)
        .child(footer)
        .child(
            div()
                .id("sync-conflict-close")
                .absolute()
                .top(px(16.))
                .right(px(16.))
                .cursor_pointer()
                .text_color(tokens.muted_foreground)
                .hover(move |s| s.text_color(tokens.foreground))
                .child(Icon::new(IconName::X).size(px(18.)))
                .on_click(cx.listener(|v, _, _, cx| v.dismiss_active_sync_conflict(cx))),
        );
    let backdrop = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(hsla(0., 0., 0., 0.5))
        .child(card);
    Some(netcatty_ui::overlay::window_dialog_overlay(backdrop, window).into_any_element())
}

