use crate::chrome::settings::sidebar_search::SearchTarget as _;
use super::*;

pub(super) fn render_history(
    entries: &[crate::runtime::sync_runtime::HistoryEvent],
    scroll: &ScrollHandle,
    tokens: &crate::theme::NetcattyTokens,
    messages: &crate::chrome::i18n::Messages,
) -> impl IntoElement {
    use crate::runtime::sync_runtime::HistoryFailure;
    use gpui_kit::component::tooltip::Tooltip;
    use netcatty_domain::models::SyncHistoryAction;

    let offset = scroll.offset().y;
    let handle = scroll.clone();
    let mut list = div()
        .id("sync-history-rows")
        .debug_selector(|| "sync-history-rows".into())
        .w_full()
        .max_h(px(192.))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .on_scroll(move |event, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height()).y;
            if (delta < px(0.) && -offset < handle.max_offset().y)
                || (delta > px(0.) && offset < px(0.))
            {
                cx.stop_propagation();
            }
        });
    for (index, entry) in entries.iter().enumerate() {
        let label = messages.text(match entry.action {
            SyncHistoryAction::Upload => "cloudSync.history.upload",
            SyncHistoryAction::Download => "cloudSync.history.download",
            SyncHistoryAction::Merge | SyncHistoryAction::ConflictResolved => "cloudSync.history.resolved",
        });
        let provider = entry.provider.label();
        let timestamp = super::super::sync_dialogs::format_sync_timestamp_ms(Some(entry.timestamp), messages);
        let mut detail = format!("{provider} · {timestamp}");
        if let Some(name) = &entry.device_name {
            detail.push_str(" · ");
            detail.push_str(name);
        }
        let error = entry.failure.map(|failure| match failure {
            HistoryFailure::Http(code) => format!("{provider} · {}",
                super::super::sync_feedback::failure(&format!("HTTP {code}"), *messages)),
            HistoryFailure::Decrypt => messages.text("cloudSync.conflict.decryptFailed").to_owned(),
            HistoryFailure::Other => messages.text("cloudSync.sync.failed").to_owned(),
        });
        list = list.child(
            div()
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(px(16.))
                .when(index + 1 < entries.len(), |row| {
                    row.border_b_1().border_color(tokens.border.alpha(0.3))
                })
                .child(
                    div()
                        .size(px(8.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(if error.is_some() { 0xfb2c36 } else { 0x00c950 })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                                .child(div().text_color(tokens.muted_foreground).child(format!("v{}", entry.version))),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .text_color(tokens.muted_foreground)
                                .truncate()
                                .child(detail),
                        ),
                )
                .when_some(error, |row, text| {
                    row.child(
                        div()
                            .id(("sync-history-error", index))
                            .max_w(px(96.))
                            .text_color(rgb(0xfb2c36))
                            .truncate()
                            .child(messages.text("cloudSync.history.error"))
                            .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx)),
                    )
                }),
        );
    }
    div()
        .id("sync-webdav-history")
        .w_full()
        .flex_shrink_0()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.card)
        .text_color(tokens.foreground)
        .child(
            div()
                .px(px(12.))
                .py(px(8.))
                .border_b_1()
                .border_color(tokens.border.alpha(0.6))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(14.))
                .line_height(px(20.))
                .child(messages.text("cloudSync.history.title")),
        )
        .child(list)
}

pub(super) fn render_sync_status_and_backups(
    view: &SettingsWindowView,
    tokens: &crate::theme::NetcattyTokens,
    ui: &UiTokens,
    cx: &mut Context<SettingsWindowView>,
) -> impl IntoElement {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let any_connected = view.state.sync_providers.iter().any(|p| p.connected);
    let strategy_id = match view.state.sync_strategy {
        netcatty_domain::sync::CloudSyncStrategy::SmartMerge => "smartMerge",
        netcatty_domain::sync::CloudSyncStrategy::SmartMergePreserve => "smartMergePreserve",
        netcatty_domain::sync::CloudSyncStrategy::PreferCloud => "preferCloud",
        netcatty_domain::sync::CloudSyncStrategy::PreferLocal => "preferLocal",
    };
    use super::super::sections::{SelectLayout, render_settings_select};
    let options: Vec<_> = [
        (
            "smartMerge",
            "cloudSync.strategy.smartMerge",
            "cloudSync.strategy.smartMergeDesc",
        ),
        (
            "smartMergePreserve",
            "cloudSync.strategy.smartMergePreserve",
            "cloudSync.strategy.smartMergePreserveDesc",
        ),
        (
            "preferCloud",
            "cloudSync.strategy.preferCloud",
            "cloudSync.strategy.preferCloudDesc",
        ),
        (
            "preferLocal",
            "cloudSync.strategy.preferLocal",
            "cloudSync.strategy.preferLocalDesc",
        ),
    ]
    .into_iter()
    .map(|(id, title, description)| {
        NcSelectOption::new(id, messages.text(title)).description(messages.text(description))
    })
    .collect();
    let current_label = options
        .iter()
        .find(|option| option.value.as_ref() == strategy_id)
        .map(|option| option.label.clone())
        .unwrap_or_else(|| strategy_id.into());
    let heading = |title: &'static str, desc: String, gap: f32| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(gap))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(tokens.muted_foreground)
                    .child(desc),
            )
    };
    let convergent_panel = super::super::sync_migration::render(view, tokens, cx);
    let rows: Vec<AnyElement> = vec![
        div()
            .id("sync-auto-row")
            .debug_selector(|| "sync-auto-row".to_owned())
            .w_full()
            .flex()
            .items_center()
            .py(px(16.))
            .child(heading(
                messages.text("cloudSync.autoSync.title"),
                messages.text("cloudSync.autoSync.desc").to_owned(),
                0.,
            ))
            .child(NcSwitch::new("sync-auto", view.state.sync_auto_enabled, ui)
                .size(NcSwitchSize::Compact)
                .disabled(!any_connected)
                .on_change(view_value_cb(cx, |this, _: bool, _, cx| {
                    this.state.sync_auto_enabled = !this.state.sync_auto_enabled;
                    this.state.sync_prefs_dirty_keys.insert("autoSyncEnabled");
                    this.persist_settings(&*cx);
                    cx.notify();
                })))
            .at_setting("sync-auto-sync", view, cx),
        div()
            .w_full()
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                heading(
                    messages.text("cloudSync.strategy.title"),
                    messages.text("cloudSync.strategy.desc").to_owned(),
                    0.,
                )
                .flex_none()
                .w_full(),
            )
            .child(render_settings_select(
                "sync-strategy-select",
                view,
                tokens,
                strategy_id.into(),
                current_label,
                options,
                SelectLayout::FullWidth,
                None,
                |this, selected, _, cx| {
                    let next = netcatty_domain::sync::normalize_cloud_sync_strategy(Some(
                        selected.as_ref(),
                    ));
                    this.state.sync_strategy = next;
                    this.state.sync_prefs_dirty_keys.insert("syncStrategy");
                    if let Ok(mut rt) = this.sync_runtime.try_lock() {
                        let _ = rt.set_strategy(next);
                    }
                    this.persist_settings(&*cx);
                },
                cx,
            ))
            .at_setting("sync-strategy", view, cx),
        div()
            .w_full()
            .py(px(16.))
            .flex()
            .items_start()
            .gap(px(12.))
            .child(heading(
                messages.text("cloudSync.aiSessions.title"),
                format!(
                    "{} {}",
                    messages.text("cloudSync.aiSessions.desc"),
                    messages.text("cloudSync.aiSessions.compatibility")
                ),
                4.,
            ).when(view.state.sync_chat_loading, |row| {
                row.child(div().text_size(px(12.)).text_color(tokens.primary)
                    .child(messages.text("cloudSync.aiSessions.checking")))
            }).when_some(view.state.sync_chat_error.clone(), |row, reason| {
                row.child(div().debug_selector(|| "sync-chat-error".into())
                    .text_size(px(12.)).line_height(px(16.)).text_color(tokens.destructive)
                    .child(reason))
            }))
            .child(
                render_toggle(
                    "sync-chat-history",
                    tokens,
                    view.state.sync_chat_history,
                    |this, _, cx| {
                        this.toggle_chat_sync(cx);
                    },
                    cx,
                )
                .size(NcSwitchSize::Standard)
                .disabled(view.state.sync_chat_loading),
            )
            .at_setting("sync-ai-sessions", view, cx),
    ];

    let version_card = |label: &'static str, version: u64, updated: Option<i64>| {
        let date = match updated {
            None if version > 0 => "—".to_owned(),
            _ => super::super::sync_dialogs::format_sync_timestamp_ms(updated, &messages),
        };
        div()
            .p(px(12.))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(tokens.border)
            .bg(tokens.card)
            .flex()
            .flex_col()
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(div().mb(px(4.)).child(label))
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.foreground)
                    .child(format!("v{version}")),
            )
            .child(date)
    };
    let partial = messages.text("cloudSync.changeKey.partial");
    let localized_status = super::super::sync_feedback::status(&view.state, messages);
    let stop = view.stop_sync_status();
    let status = if stop == Some(true) { messages.text("sync.stopping") }
    else if view.state.sync_webdav_key_pending
        && !view.state.sync_last_status.starts_with(partial)
    {
        partial
    } else {
        &localized_status
    };
    let stop_label = messages.text(match stop { Some(true) => "sync.stopping", Some(false) => "sync.stopSync", None => "sync.syncNow" });
    let status_row = setting_row(
        tokens,
        messages.text("cloudSync.status.title"),
        Some(status),
        render_outline_button(
            "sync-now-btn",
            tokens,
            stop_label,
            Some(IconName::RefreshCw),
            |this, _, cx| {
                if !this.request_stop_sync(cx) { this.start_manual_sync(cx); }
            },
            cx,
        ),
    );
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(convergent_panel)
        .children(rows.into_iter().map(|row| setting_card(tokens, vec![row])))
        .when(any_connected, |panel| {
            panel.child(
                div()
                    .id("sync-version-info-cards")
                    .debug_selector(|| "sync-version-info-cards".into())
                    .w_full()
                    .grid()
                    .grid_cols(2)
                    .gap(px(12.))
                    .child(version_card(
                        messages.text("cloudSync.status.localVersion"),
                        view.state.sync_local_version,
                        view.state.sync_local_updated_at_ms,
                    ))
                    .child(version_card(
                        messages.text("cloudSync.status.remoteVersion"),
                        view.state.sync_remote_version,
                        view.state.sync_remote_updated_at_ms,
                    )),
            )
        })
        .when(!view.state.sync_history.is_empty(), |panel| {
            panel.child(div().mt(px(-4.)).child(render_history(
                &view.state.sync_history,
                &view.sync_history_scroll,
                tokens,
                &messages,
            )))
        })
        .when(
            any_connected || view.state.sync_webdav_key_pending,
            |panel| {
                let mut rows = vec![status_row];
                rows.extend(transfer_rows(view, tokens, ui, cx));
                panel.child(setting_card(tokens, rows))
            },
        )
        .child(
            render_local_backups_panel(view, tokens, ui, false, cx).at_setting(
                "sync-local-backups",
                view,
                cx,
            ),
        )
        .child(clear_local::panel(view, cx))
}

impl SettingsWindowView {
    pub(crate) fn open_gist_history(
        &mut self,
        config: crate::runtime::sync_runtime::SyncProviderConfig,
        cx: &mut Context<Self>,
    ) {
        if self.state.gist_history.as_ref().is_some_and(|h| h.restoring) { return; }
        let Some(connection) = self.settings_runtime.as_ref().and_then(|settings|
            crate::runtime::cloud_connections::list(settings).remove("github")) else { return };
        let request_id = uuid::Uuid::new_v4();
        self.state.gist_history = Some(super::super::GistHistoryModalState {
            request_id,
            credential_slot: connection.credential_slot,
            config: config.clone(),
            loading: true,
            revisions: Vec::new(),
            selected_sha: None,
            preview_summary: None,
            restoring: false,
            error: None,
        });
        cx.notify();
        let job = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            crate::runtime::sync_runtime::SyncRuntime::list_gist_revisions(&config).await
        });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let outcome = job.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(history) = this.state.gist_history.as_mut().filter(|h| h.request_id == request_id) {
                    history.loading = false;
                    match outcome {
                        Ok(Ok(revisions)) => {
                            history.revisions = revisions;
                            history.error = None;
                        }
                        Ok(Err(err)) => {
                            history.error = Some(err.to_string());
                        }
                        Err(err) => {
                            history.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn preview_gist_revision(&mut self, sha: String, cx: &mut Context<Self>) {
        let labels = netcatty_ui::i18n::Messages::current(cx);
        let credentials = self.sync_runtime.try_lock().ok().and_then(|runtime| {
            let (_, password) = runtime.unlocked_credentials()?;
            Some((runtime.security_generation(), password))
        });
        let Some((security_generation, master_password)) = credentials else {
            if let Some(history) = self.state.gist_history.as_mut() {
                history.error = Some(labels.text("cloudSync.unlock.empty").into());
            }
            cx.notify();
            return;
        };
        let Some((request_id, config)) = self.state.gist_history.as_ref()
            .filter(|h| !h.loading && !h.restoring && h.selected_sha.is_none() && h.revisions.iter().any(|rev| rev.version == sha))
            .map(|h| (h.request_id, h.config.clone())) else {
            return;
        };
        if let Some(history) = self.state.gist_history.as_mut() {
            history.selected_sha = Some(sha.clone());
            history.preview_summary = None;
            history.error = None;
        }
        cx.notify();
        let sha_for_task = sha.clone();
        let job = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            crate::runtime::sync_runtime::SyncRuntime::gist_revision_with_metadata(
                &config,
                &sha_for_task,
                &master_password,
            )
            .await
        });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let outcome = job.await;
            let _ = view.update(cx, |this, cx| {
                let labels = netcatty_ui::i18n::Messages::current(cx);
                if let Some(history) = this.state.gist_history.as_mut()
                    .filter(|h| h.request_id == request_id && h.selected_sha.as_deref() == Some(sha.as_str())) {
                    match outcome {
                        Ok(Ok((payload, version, device))) => {
                            history.preview_summary = Some(super::super::GistPreview {
                                version, device,
                                counts: [payload.hosts.len(), payload.keys.len(), payload.snippets.len(),
                                         payload.notes.len(), payload.identities.len()],
                                payload: std::sync::Arc::new(payload),
                                security_generation,
                            });
                            history.error = None;
                        }
                        Ok(Err(err)) => {
                            use netcatty_domain::DomainError;
                            history.selected_sha = None;
                            history.error = Some(match err {
                                DomainError::DecryptionFailed | DomainError::Crypto(_) =>
                                    labels.text("cloudSync.revisionHistory.decryptFailed").into(),
                                DomainError::Storage(ref message) if message.ends_with("does not contain a sync payload.") =>
                                    labels.text("cloudSync.revisionHistory.revisionNotFound").into(),
                                _ => err.to_string(),
                            });
                        }
                        Err(err) => {
                            history.selected_sha = None;
                            history.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn restore_gist_revision(&mut self, sha: String, cx: &mut Context<Self>) {
        let labels = netcatty_ui::i18n::Messages::current(cx);
        let Some(history) = self.state.gist_history.as_mut().filter(|h| h.can_restore(&sha)) else {
            return;
        };
        let Some(preview) = history.preview_summary.clone() else { return };
        let Some(vault) = self.vault_runtime.as_ref() else {
            history.error = Some(labels.text("cloudSync.provider.vaultUnavailable").into());
            cx.notify();
            return;
        };
        let slot = history.credential_slot.clone();
        let vault = vault.reopen();
        let request_id = history.request_id;
        history.restoring = true;
        history.error = None;
        let runtime = self.sync_runtime.clone();
        let chats = self.state.sync_chat_history;
        cx.notify();
        let job = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            let mut runtime = runtime.lock().await;
            runtime.assert_security_generation(preview.security_generation)?;
            let (key, _) = runtime.unlocked_credentials().ok_or_else(||
                netcatty_domain::DomainError::SyncBlocked(labels.text("cloudSync.unlock.empty").into())
            )?;
            runtime.include_chat_history = chats;
            let mut vault = vault?;
            let settings = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(vault.root_dir().into())?;
            if crate::runtime::cloud_connections::list(&settings).get("github")
                .is_none_or(|row| row.credential_slot != slot) {
                return Err(netcatty_domain::DomainError::SyncBlocked(labels.text("cloudSync.task.connectionChanged").into()));
            }
            runtime.restore_gist_preview(&preview.payload, &key, &mut vault)?;
            Ok::<_, netcatty_domain::DomainError>(vault)
        });
        self.bg_tasks.push(cx.spawn(async move |view, cx| {
            let outcome = job.await;
            let _ = view.update(cx, |this, cx| {
                let current = this.state.gist_history.as_mut().filter(|h| h.request_id == request_id);
                if let Some(history) = current {
                    history.restoring = false;
                } else if !matches!(outcome, Ok(Ok(_))) {
                    return;
                }
                match outcome {
                    Ok(Ok(vault)) => {
                        let root_dir = vault.root_dir().to_path_buf();
                        this.vault_runtime = Some(vault);
                        cx.set_global(super::super::sync_overview::VaultSyncApplied(root_dir));
                        this.state.sync_last_status = netcatty_ui::i18n::Messages::current(cx)
                            .text("cloudSync.revisionHistory.restored").into();
                        this.state.gist_history = None;
                    }
                    Ok(Err(err)) => {
                        if let Some(history) = this.state.gist_history.as_mut() {
                            history.error = Some(err.to_string());
                        }
                    }
                    Err(err) => {
                        if let Some(history) = this.state.gist_history.as_mut() {
                            history.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        }));
    }
}

impl super::super::GistHistoryModalState {
    pub(super) fn can_restore(&self, sha: &str) -> bool {
        !self.loading && !self.restoring && self.preview_summary.is_some()
            && self.selected_sha.as_deref() == Some(sha)
            && self.revisions.iter().any(|revision| revision.version == sha)
    }
}
