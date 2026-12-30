use super::*;

/// Render Unlock Master Key Dialog (`CloudSyncDialogs.tsx:755-830`).
pub(in crate::chrome::settings) fn render_unlock_master_key_dialog(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let form = view.state.sync_unlock_dialog.as_ref()?;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);

    let input = UiInputRegistry::ensure_masked(
        UNLOCK_DIALOG_INPUT,
        "",
        labels.text("cloudSync.unlock.placeholder"),
        window,
        cx,
    );
    let entity = cx.entity().downgrade();

    let mut dialog = NcDialog::new(
        "sync-unlock-key-dialog",
        labels.text("cloudSync.unlock.title"),
        &ui,
    )
    .description(labels.text("cloudSync.unlock.desc"))
    .width(420.0)
    .shadcn_layout()
    .content_gap(16.0)
    .on_close(cx.listener(|v, _, _, cx| {
        if !v.state.sync_unlock_dialog.as_ref().is_some_and(|f| f.busy) {
            v.close_unlock_dialog(cx);
        }
    }))
    .child(
        NcField::new(labels.text("cloudSync.unlock.masterKey"), &ui)
            .control(NcInput::new(&input, &ui)),
    )
    .child(
        NcCheckbox::new("sync-unlock-show-key", form.show_key, &ui)
            .label(labels.text("cloudSync.unlock.showKey"))
            .on_change(move |show, w, cx| {
                let _ = entity.update(cx, |v, cx| {
                    if let Some(f) = v.state.sync_unlock_dialog.as_mut() {
                        f.show_key = show;
                    }
                    UiInputRegistry::set_masked(UNLOCK_DIALOG_INPUT, !show, w, cx);
                    cx.notify();
                });
            }),
    );

    if let Some(err) = &form.error {
        dialog = dialog.child(
            div()
                .debug_selector(|| "sync-unlock-error".into())
                .text_size(px(12.0))
                .text_color(tokens.destructive)
                .child(err.clone()),
        );
    }

    let footer = div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .child(
            NcButton::new("sync-unlock-not-now", &ui)
                .variant(NcButtonVariant::Outline)
                .disabled(form.busy)
                .label(labels.text("cloudSync.unlock.notNow"))
                .on_click(cx.listener(|v, _, _, cx| v.close_unlock_dialog(cx))),
        )
        .child(
            NcButton::new("sync-unlock-submit", &ui)
                .variant(NcButtonVariant::Default)
                .disabled(form.busy)
                .icon(IconName::ShieldCheck)
                .label(labels.text("cloudSync.unlock.unlockButton"))
                .on_click(cx.listener(|v, _, w, cx| v.submit_unlock_dialog(w, cx))),
        );

    Some(dialog.footer(footer).into_any_element())
}

impl SettingsWindowView {
    pub(crate) fn open_unlock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let labels = crate::chrome::i18n::Messages::current(cx);
        UiInputRegistry::ensure_masked(
            UNLOCK_DIALOG_INPUT,
            "",
            labels.text("cloudSync.unlock.placeholder"),
            window,
            cx,
        );
        UiInputRegistry::focus(UNLOCK_DIALOG_INPUT, window, cx);
        self.state.sync_unlock_dialog = Some(UnlockDialogState::default());
        cx.notify();
    }

    pub(crate) fn close_unlock_dialog(&mut self, cx: &mut Context<Self>) {
        self.state.sync_unlock_dialog = None;
        UiInputRegistry::remove_prefix(self.input_owner, "settings.sync.unlock_dialog.", cx);
        cx.notify();
    }

    pub(crate) fn submit_unlock_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        let Some(form) = self.state.sync_unlock_dialog.as_mut() else {
            return;
        };
        if form.busy {
            return;
        }
        let labels = crate::chrome::i18n::Messages::current(cx);
        let pass = UiInputRegistry::value(input_owner, UNLOCK_DIALOG_INPUT, cx);
        if pass.is_empty() {
            form.error = Some(labels.text("cloudSync.unlock.empty").to_string());
            cx.notify();
            return;
        }
        form.error = None;
        form.busy = true;
        let runtime = self.sync_runtime.clone();
        let bg = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            let mut rt = runtime.lock().await;
            let derived = rt.unlock_master_key(&pass)?;
            let status = rt.replica_status(&derived)?;
            let conflicts = rt.replica_conflicts(&derived)?;
            Ok::<_, netcatty_domain::DomainError>((status, conflicts))
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = bg
                .await
                .map_err(|_| labels.text("cloudSync.unlock.failed").to_string())
                .and_then(|r| {
                    r.map_err(|err| match err {
                        netcatty_domain::DomainError::DecryptionFailed => {
                            labels.text("cloudSync.unlock.incorrect").to_string()
                        }
                        other => super::super::sync_feedback::failure(&other.to_string(), labels),
                    })
                });
            let _ = this.update_in(cx, |view, _, cx| {
                match result {
                    Ok((status, conflicts)) => {
                        view.migration.initialized = status.0;
                        view.state.sync_convergent_enabled = status.1;
                        view.migration.conflicts = conflicts;
                        view.state.sync_master_key_configured = true;
                        view.state.sync_master_key_unlocked = true;
                        view.state.sync_unlock_prompted = false;
                        view.state.sync_last_status =
                            labels.text("cloudSync.unlock.readyToast").to_string();
                        view.close_unlock_dialog(cx);
                    }
                    Err(err) => {
                        if let Some(f) = view.state.sync_unlock_dialog.as_mut() {
                            f.busy = false;
                            f.error = Some(err);
                        }
                    }
                }
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
        cx.notify();
    }

    /// Trigger force-push override from Force-Push Confirmation Modal (`CloudSyncDialogs.tsx:886-930`).
    pub(crate) fn confirm_force_push(&mut self, cx: &mut Context<Self>) {
        self.state.sync_force_push_confirm_open = false;
        if self.migration.initialized {
            self.confirm_replica_review(cx);
            return;
        }
        let Some(provider_idx) = self.state.sync_blocked_provider_idx else {
            cx.notify();
            return;
        };
        if let Some(review) = &self.state.sync_manual_review {
            if let Some(finding) = &self.state.sync_blocked_finding {
                self.retry_manual(
                    ManualChoice::ConfirmShrink(finding.clone(), review.snapshot.clone()),
                    cx,
                );
            }
            cx.notify();
            return;
        }
        let Some(item) = self.state.sync_providers.get(provider_idx) else {
            cx.notify();
            return;
        };
        match item.config(&item.creds) {
            Ok(cfg) => self.spawn_sync_push_with_force(provider_idx, cfg, true, cx),
            Err(msg) => {
                if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                    p.last_error = Some(msg.clone());
                }
                self.state.sync_last_status = super::super::sync_feedback::failure(&msg, crate::chrome::i18n::Messages::current(cx));
                cx.notify();
            }
        }
    }

    /// Resolve active v1 conflict (`USE_LOCAL` or `USE_REMOTE`) via `SyncRuntime::resolve_conflict`
    /// (`CloudSyncControls.tsx:567-708`, `domain/sync.ts:46-68`).
    pub(crate) fn resolve_active_sync_conflict(
        &mut self,
        resolution: ConflictResolution,
        cx: &mut Context<Self>,
    ) {
        if let Some(review) = self
            .state
            .sync_manual_review
            .as_ref()
            .filter(|r| r.conflict.is_some())
        {
            self.retry_manual(
                ManualChoice::Resolve(resolution, review.snapshot.clone()),
                cx,
            );
            return;
        }
        let Some(active) = self.state.sync_active_conflict.as_ref() else {
            return;
        };
        let m = crate::chrome::i18n::Messages::current(cx);
        let Some(mut rt) = self.sync_runtime.try_lock().ok()
            .filter(|_| !self.state.sync_providers.iter().any(|p| p.busy)) else {
            self.state.sync_last_status = m.text("cloudSync.task.busy").into();
            cx.notify();
            return;
        };
        let chats = self.state.sync_chat_history;
        let Some(local_payload) = self.vault_runtime.as_ref().and_then(|v| v.cloud_payload_with_chats(chats).ok()) else {
            self.state.sync_last_status = m.text("cloudSync.provider.vaultUnavailable").into();
            cx.notify();
            return;
        };
        let resolved = rt.resolve_conflict(resolution, &local_payload, &active.remote_payload);
        drop(rt);
        match resolved {
            Ok(mut payload) => {
                if resolution == ConflictResolution::UseRemote {
                    if let Some(vr) = self.vault_runtime.as_mut() {
                        payload.ai_sessions = if chats {
                            netcatty_domain::sync::restore_local_chat_data(
                                local_payload.ai_sessions.as_deref(), payload.ai_sessions.as_deref(),
                            )
                        } else {
                            local_payload.ai_sessions.clone()
                        };
                        if vr.replace_payload_if_chats_unchanged(payload, &local_payload).is_err() {
                            self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.applyFailed").into();
                            cx.notify();
                            return;
                        }
                        cx.set_global(super::super::sync_overview::VaultSyncApplied(
                            vr.root_dir().into(),
                        ));
                    }
                    self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.resolve.downloaded").into();
                } else {
                    self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.resolve.uploaded").into();
                    if let Some(p) = self.state.sync_providers.get(active.provider_idx) {
                        if let Ok(cfg) = p.config(&p.creds) {
                            self.spawn_sync_push_with_force(active.provider_idx, cfg, true, cx);
                        }
                    }
                }
                self.state.sync_active_conflict = None;
            }
            Err(err) => {
                self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
            }
        }
        self.publish_sync_overview(cx);
        cx.notify();
    }

    pub(crate) fn dismiss_active_sync_conflict(&mut self, cx: &mut Context<Self>) {
        if self.state.sync_providers.iter().any(|p| p.busy) {
            return;
        }
        self.state.sync_manual_review = None;
        self.state.sync_active_conflict = None;
        if let Ok(mut rt) = self.sync_runtime.try_lock() {
            rt.clear_pending_conflict();
        }
        cx.notify();
    }
}

pub(in crate::chrome::settings) fn local_backup_reason_text(reason: &str) -> &'static str {
    match reason {
        "app_version_change" => "Before app version change",
        "before_restore" => "Before restore",
        _ => "Manual backup",
    }
}

pub(in crate::chrome::settings) fn format_local_backup_time(
    created_at_ms: i64,
    locale: &str,
) -> String {
    let pattern = match locale {
        "zh-CN" | "zh-TW" => "%Y/%m/%d %H:%M:%S",
        "en" => "%m/%d/%Y, %H:%M:%S",
        "es" => "%d/%m/%Y, %H:%M:%S",
        "ru" => "%d.%m.%Y, %H:%M:%S",
        _ => "%Y-%m-%d %H:%M:%S",
    };
    chrono::Local
        .timestamp_millis_opt(created_at_ms)
        .single()
        .map_or_else(
            || created_at_ms.to_string(),
            |time| time.format(pattern).to_string(),
        )
}

pub(in crate::chrome::settings) fn local_backup_counts_text(
    backup: &netcatty_domain::models::VaultBackupInfo,
    m: crate::chrome::i18n::Messages,
) -> String {
    let mut counts = m.format(
        "cloudSync.localBackups.counts",
        &[
            ("hosts", &backup.host_count.to_string()),
            ("keys", &backup.key_count.to_string()),
            ("snippets", &backup.snippet_count.to_string()),
            ("notes", &backup.note_count.to_string()),
        ],
    );
    if backup.ai_session_count > 0 || backup.setting_count > 0 {
        counts.push_str("  ·  ");
        counts.push_str(&m.format(
            "cloudSync.localBackups.aiCounts",
            &[
                ("sessions", &backup.ai_session_count.to_string()),
                ("settings", &backup.setting_count.to_string()),
            ],
        ));
    }
    counts
}

pub(in crate::chrome::settings) fn render_restore_confirm_dialog(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let selected = view.state.pending_restore.clone()?;
    let path = &selected.path;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let backup = view
        .state
        .sync_backups
        .iter()
        .find(|backup| **backup == selected);
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);
    let mut dialog_ui = ui.clone();
    dialog_ui.foreground = tokens.destructive;
    let details = match backup {
        Some(backup) => div()
            .w_full()
            .flex()
            .flex_col()
            .p(px(12.))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .bg(tokens.muted.alpha(0.3))
            .gap(px(4.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(tokens.muted_foreground)
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.foreground)
                    .child(
                        backup
                            .versions
                            .sync_data_version
                            .map(|v| format!("v{v}"))
                            .unwrap_or_else(|| {
                                format_local_backup_time(backup.created_at_ms, labels.locale())
                            }),
                    ),
            )
            .child({
                let reason = match backup.reason.as_str() {
                    "app_version_change" => {
                        labels.text("cloudSync.localBackups.reason.appVersionChange")
                    }
                    "before_restore" => labels.text("cloudSync.localBackups.reason.beforeRestore"),
                    _ => local_backup_reason_text(&backup.reason),
                };
                let mut parts = vec![reason.to_owned()];
                if backup.versions.sync_data_version.is_some() {
                    parts.push(format_local_backup_time(
                        backup.created_at_ms,
                        labels.locale(),
                    ));
                }
                if let (Some(from), Some(to)) = (
                    &backup.versions.source_app_version,
                    &backup.versions.target_app_version,
                ) {
                    parts.push(labels.format(
                        "cloudSync.localBackups.versionChange",
                        &[("from", from), ("to", to)],
                    ));
                }
                parts.join(" · ")
            })
            .child(local_backup_counts_text(backup, labels))
            .into_any_element(),
        None => div()
            .text_sm()
            .child(path.display().to_string())
            .into_any_element(),
    };
    Some(
        NcDialog::new(
            "sync-restore-confirm",
            labels.text("cloudSync.localBackups.restoreConfirmTitle"),
            &dialog_ui,
        )
        .description(labels.text("cloudSync.localBackups.restoreConfirmDesc"))
        .shadcn_layout()
        .backdrop_alpha(0.)
        .title_line_height(24.75)
        .title_prefix(
            Icon::new(IconName::TriangleAlert)
                .size(px(20.))
                .text_color(tokens.destructive),
        )
        .width(440.)
        .confirm_keyboard(&view.backup_controls.restore_close, cx.listener(SettingsWindowView::backup_restore_key))
        .on_close(cx.listener(|view, _, w, cx| view.finish_backup_restore(false, w, cx)))
        .child(details)
        .footer(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    NcButton::new("sync-restore-cancel", &ui)
                        .track_focus(&view.backup_controls.restore_cancel)
                        .accessibility_label(labels.text("cloudSync.localBackups.restoreConfirmCancel"))
                        .variant(NcButtonVariant::Outline)
                        .font_size(px(14.))
                        .label(labels.text("cloudSync.localBackups.restoreConfirmCancel"))
                        .on_click(cx.listener(|view, _, w, cx| view.finish_backup_restore(false, w, cx))),
                )
                .child(
                    NcButton::new("sync-restore-confirm", &ui)
                        .track_focus(&view.backup_controls.restore_apply)
                        .accessibility_label(labels.text("cloudSync.localBackups.restoreConfirmButton"))
                        .variant(NcButtonVariant::Destructive)
                        .font_size(px(14.))
                        .icon(IconName::Download)
                        .icon_size(px(14.))
                        .gap_px(px(8.))
                        .label(labels.text("cloudSync.localBackups.restoreConfirmButton"))
                        .on_click(cx.listener(|view, _, w, cx| view.finish_backup_restore(true, w, cx))),
                ),
        )
        .into_any_element(),
    )
}

pub(in crate::chrome::settings) fn render_clear_backups_dialog(
    view: &SettingsWindowView,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    if !view.state.pending_clear_backups {
        return None;
    }
    let tokens = view.tokens(cx);
    let ui = to_ui_tokens(&tokens);
    let messages = crate::chrome::i18n::Messages::current(cx);
    let view_entity = cx.entity();
    // Electron `ConfirmDialog`: `sm:max-w-[380px]`, `p-6` + `gap-4`, title, `text-sm` message,
    // outline Cancel + destructive confirm, undimmed overlay.
    Some(
        NcDialog::new(
            "sync-clear-backups-confirm",
            messages.text("cloudSync.localBackups.clearConfirmTitle").to_string(),
            &ui,
        )
        .shadcn_layout()
        .title_line_height(24.75)
        .backdrop_alpha(0.0)
        .width(380.0)
        .confirm_keyboard(&view.backup_controls.close_clear, cx.listener(SettingsWindowView::backup_clear_key))
        .on_dismiss(move |w, cx| {
            view_entity.update(cx, |view, cx| view.finish_backup_clear(false, w, cx));
        })
        .child(
            div()
                .text_size(px(14.0))
                .line_height(px(20.0))
                .text_color(tokens.muted_foreground)
                .child(messages.text("cloudSync.localBackups.clearConfirmDesc")),
        )
        .footer(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    NcButton::new("sync-clear-backups-cancel", &ui)
                        .track_focus(&view.backup_controls.keep)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Default)
                        .font_size(px(14.0))
                        .label(messages.text("common.cancel"))
                        .on_click(cx.listener(|view, _, w, cx| view.finish_backup_clear(false, w, cx))),
                )
                .child(
                    NcButton::new("sync-clear-backups-confirm", &ui)
                        .track_focus(&view.backup_controls.remove)
                        .variant(NcButtonVariant::Destructive)
                        .size(NcButtonSize::Default)
                        .font_size(px(14.0))
                        .label(messages.text("cloudSync.localBackups.clear"))
                        .on_click(cx.listener(|view, _, w, cx| view.finish_backup_clear(true, w, cx))),
                ),
        )
        .into_any_element(),
    )
}
