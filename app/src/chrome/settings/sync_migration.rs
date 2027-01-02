//! Preview, confirm, pause and resolve the same vault across all connected providers.
use super::sections::render_toggle;
use super::*;
use crate::runtime::{
    cloud_connections,
    sync_runtime::{convergent::{Prepared, Providers, REPLICA_PAUSED, ReplicaReview, VerifiedProvider}, stop},
};
use netcatty_domain::{
    DomainError,
    convergent_sync::{
        clock::dot_key,
        conflicts,
        types::{ConvergentConflictAddress, ConvergentFieldConflict},
    },
};

#[derive(Default)]
pub(super) struct Panel {
    pub busy: bool,
    review: Option<ReplicaReview>,
    observer: Option<Subscription>,
    pub initialized: bool,
    pub conflicts: Vec<ConvergentFieldConflict>,
    prepared: Option<std::sync::Arc<Prepared>>,
    error: Option<String>,
    confirm_downgrade: bool,
}

enum Action {
    Preview,
    Confirm(std::sync::Arc<Prepared>),
    Sync,
    Retry(ReplicaReview),
    One(usize, SyncProviderConfig, netcatty_domain::sync::CloudSyncStrategy),
    Downgrade,
    Pause(bool),
    Choose(ConvergentConflictAddress, String),
}

fn provider_ui_id(id: &str) -> &str {
    match id {
        "googleDrive" => "google",
        "oneDrive" => "onedrive",
        other => other,
    }
}

impl Panel {
    pub(super) fn discard_preview(&mut self) {
        self.prepared = None;
        self.error = None;
    }
}

impl SettingsWindowView {
    pub(super) fn refresh_replica_review(&mut self, cx: &mut Context<Self>) {
        if self.migration.observer.is_none() {
            self.migration.observer = Some(
                cx.observe_global::<super::sync_overview::LiveSyncStatus>(|view, cx| {
                    if view.active_tab == SettingsTab::SyncCloud && view.migration.initialized {
                        cx.notify();
                    }
                }),
            );
        }
        let Ok(runtime) = self.sync_runtime.try_lock() else {
            return;
        };
        let next = runtime.replica_review.as_ref().filter(|_| {
            self.migration.initialized
                && self.state.sync_master_key_unlocked
                && self.state.sync_convergent_enabled
        });
        if self.migration.review.as_ref() != next {
            self.state.sync_force_push_confirm_open = false;
            self.migration.review = next.cloned();
        }
    }

    pub(super) fn blocked_sync_finding(&self) -> Option<&netcatty_domain::sync::ShrinkFinding> {
        if self.migration.initialized {
            self.migration.review.as_ref().map(|r| &r.finding)
        } else {
            self.state.sync_blocked_finding.as_ref()
        }
    }

    pub(super) fn confirm_replica_review(&mut self, cx: &mut Context<Self>) {
        if let Some(review) = self.migration.review.clone() {
            self.run_replica_action(Action::Retry(review), cx);
        }
        cx.notify();
    }

    fn migration_providers(
        &self,
        review: Option<&ReplicaReview>,
        verified: &mut std::collections::BTreeMap<String, (String, SyncProviderCredentials)>,
    ) -> Result<Providers, DomainError> {
        let settings = self
            .settings_runtime
            .as_ref()
            .ok_or_else(|| DomainError::Storage("Settings unavailable".into()))?;
        let vault = self
            .vault_runtime
            .as_ref()
            .ok_or_else(|| DomainError::Storage("Vault unavailable".into()))?;
        let connections = cloud_connections::list(settings);
        let connected = self
            .state
            .sync_providers
            .iter()
            .enumerate()
            .filter(|(_, p)| p.connected);
        let rows = if let Some(review) = review {
            review
                .providers
                .iter()
                .map(|id| {
                    let ui_id = provider_ui_id(id);
                    connected
                        .clone()
                        .find(|(_, p)| p.id == ui_id)
                        .map(|(i, _)| i)
                        .ok_or_else(|| {
                            DomainError::SyncBlocked("Cloud connection changed. Sync again.".into())
                        })
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            connected.map(|(i, _)| i).collect()
        };
        rows.into_iter()
            .map(|index| {
                let p = &self.state.sync_providers[index];
                let connection = connections
                    .get(&p.id)
                    .ok_or_else(|| DomainError::Storage("Cloud connection is missing".into()))?;
                let creds = vault
                    .cloud_credentials::<SyncProviderCredentials>(&connection.credential_slot)?
                    .ok_or_else(|| DomainError::Storage("Cloud credentials are missing".into()))?;
                let config = p.config(&creds).map_err(DomainError::Validation)?;
                // Retain the checked slot separately from any unsaved form edits.
                verified.insert(p.id.clone(), (connection.credential_slot.clone(), creds));
                SyncRuntime::build_provider(&config)
            })
            .collect()
    }

    pub(super) fn single_replica_sync(
        &mut self,
        index: usize,
        config: SyncProviderConfig,
        strategy: netcatty_domain::sync::CloudSyncStrategy,
        cx: &mut Context<Self>,
    ) {
        self.run_replica_action(Action::One(index, config, strategy), cx);
    }

    pub(super) fn manual_replica_sync(&mut self, cx: &mut Context<Self>) {
        self.run_replica_action(Action::Sync, cx);
    }

    fn run_replica_action(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.migration.busy || self.state.sync_providers.iter().any(|p| p.busy) {
            return;
        }
        let Some((key, password)) = self.sync_credentials() else {
            self.migration.error = Some("Unlock the vault first.".into());
            cx.notify();
            return;
        };
        let retry = match &action {
            Action::Retry(review) => Some(review),
            _ => None,
        };
        let only = match &action {
            Action::One(index, _, _) => Some(*index),
            Action::Retry(review) if review.providers.len() == 1 => {
                self.state.sync_providers.iter().position(|p| p.id == provider_ui_id(&review.providers[0]))
            }
            _ => None,
        };
        let mut checked = std::collections::BTreeMap::new();
        if let Action::One(index, _, _) = &action {
            let Ok(saved) = self.checked_webdav_transfer(*index, cx) else { return };
            if let Some(login) = saved {
                checked.insert("webdav".to_owned(), login);
            }
        }
        let prepared = (|| {
            let vault = self
                .vault_runtime
                .as_ref()
                .ok_or_else(|| DomainError::Storage("Vault unavailable".into()))?
                .reopen()?;
            let providers = if matches!(action, Action::One(..)) {
                Vec::new()
            } else {
                self.migration_providers(retry, &mut checked)?
            };
            Ok::<_, DomainError>((vault, providers))
        })();
        let (mut vault, providers) = match prepared {
            Ok(v) => v,
            Err(e) => {
                self.migration.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let root = vault.root_dir();
        let manual = matches!(action, Action::Sync | Action::One(..));
        let lease = if manual {
            let Some(lease) = stop::Lease::acquire(root) else { return; };
            Some(lease)
        } else {
            if stop::status(root).is_some() { return; }
            None
        };
        let job_lease = lease.clone();
        self.migration.busy = true;
        // Neither toggling pause nor clicking Sync while paused retries a provider failure.
        let preserve_error = matches!(action, Action::Pause(_))
            || (manual && self.migration.initialized && !self.state.sync_convergent_enabled);
        if !preserve_error {
            self.migration.error = None;
        }
        for (i,p) in self.state.sync_providers.iter_mut().enumerate() {
            if p.connected && only.is_none_or(|index| i == index) {
                p.busy = true;
                if !preserve_error {
                    p.last_error = None;
                }
            }
        }
        self.publish_sync_overview(cx);
        cx.notify();
        let runtime = self.sync_runtime.clone();
        let chats = self.state.sync_chat_history;
        let owner = cx.entity();
        let job = TokioRuntime::spawn(cx, async move {
            let mut rt = runtime.lock().await;
            rt.include_chat_history = chats;
            let result = stop::scope(job_lease.clone(), async {
                let mut prepared = None;
                let mut verified = Vec::<VerifiedProvider>::new();
                match action {
                    Action::Preview => {
                        prepared = Some(
                            rt.prepare_migration(
                                &providers,
                                &vault.cloud_payload_with_chats(chats)?,
                                &password,
                                &key,
                            )
                            .await?,
                        )
                    }
                    Action::Pause(pause) => rt.pause_replica(&key, pause)?,
                    Action::Confirm(plan) => {
                        rt.initialize_replica(&plan, &mut vault, &key)?;
                        verified = rt
                            .sync_replica(&providers, &mut vault, &password, &key)
                            .await?;
                    }
                    Action::Sync => {
                        verified = rt
                            .sync_replica(&providers, &mut vault, &password, &key)
                            .await?
                    }
                    Action::Retry(review) => {
                        verified = rt.sync_replica_reviewed(
                            &providers, &mut vault, &password, &key, review.strategy, Some(review),
                        ).await?;
                    }
                    Action::One(_, config, strategy) => {
                        let single = vec![SyncRuntime::build_provider(&config)?];
                        verified = rt
                            .sync_replica_with_strategy(
                                &single, &mut vault, &password, &key, strategy,
                            )
                            .await?;
                    }
                    Action::Downgrade => {
                        verified = rt
                            .downgrade_replica(&providers, &mut vault, &password, &key)
                            .await?;
                    }
                    Action::Choose(addr, dot) => {
                        rt.choose_replica(&mut vault, &key, &addr, &dot)?;
                        verified = rt
                            .sync_replica(&providers, &mut vault, &password, &key)
                            .await?;
                    }
                }
                Ok::<_, DomainError>((prepared, verified))
            }).await;
            if matches!(&result, Err(DomainError::SyncStopped)) || (result.is_ok() && job_lease.as_ref().is_some_and(stop::Lease::requested)) {
                rt.schedule.stopped(std::time::Instant::now());
            }
            let status = rt.replica_status(&key).and_then(|(initialized, enabled)| {
                Ok((initialized, enabled, rt.replica_conflicts(&key)?))
            });
            // The same preflight guard also blocks a pending history restore.
            let paused = manual && !rt.gist_restore_pending
                && matches!(&status, Ok((true, false, _)))
                && matches!(&result, Err(DomainError::SyncBlocked(reason)) if reason == REPLICA_PAUSED);
            let failed_providers = rt.last_failed_providers().clone();
            (result, status, paused, failed_providers)
        });
        cx.spawn(async move |_, cx| {
            let result = job.await;
            let requested = lease.as_ref().is_some_and(stop::Lease::requested);
            drop(lease);
            owner.update(cx, |view, cx| {
                view.migration.busy = false;
                view.migration.confirm_downgrade = false;
                for (i,p) in view.state.sync_providers.iter_mut().enumerate() {
                    if only.is_none_or(|index| i == index) { p.busy = false; }
                }
                if let Ok((_, Ok((initialized, enabled, conflicts)), _, _)) = &result {
                    // Publication may fail after local initialization. Never offer
                    // the old migration plan against an initialized replica.
                    if *initialized {
                        view.migration.prepared = None;
                    }
                    view.migration.initialized = *initialized;
                    view.state.sync_convergent_enabled = *enabled;
                    view.migration.conflicts = conflicts.clone();
                }
                let stopped = matches!(&result, Ok((Err(DomainError::SyncStopped), _, _, _)));
                let paused = matches!(&result, Ok((_, _, true, _)));
                let failed_providers = match &result {
                    Ok((_, _, _, failed)) => failed.clone(),
                    Err(_) => std::collections::BTreeMap::new(),
                };
                let result = result
                    .map_err(|e| e.to_string())
                    .and_then(|(r, status, _, _)| status.and(r).map_err(|e| e.to_string()));
                match result {
                    Ok((prepared, verified)) => {
                        view.migration.prepared = prepared.map(std::sync::Arc::new);
                        for done in verified {
                            let ui_id = provider_ui_id(&done.id);
                            if let Some(index) =
                                view.state.sync_providers.iter().position(|p| p.id == ui_id)
                            {
                                let p = &mut view.state.sync_providers[index];
                                let mut saved = checked.remove(ui_id);
                                if let Some(resource) = done.resource_id {
                                    let update = |creds: &mut SyncProviderCredentials| {
                                        if ui_id == "github" {
                                            creds.github_gist_id = resource.clone();
                                        } else if ui_id == "google" {
                                            creds.google_file_id = resource.clone();
                                        }
                                    };
                                    update(&mut p.creds);
                                    if let Some((_, creds)) = saved.as_mut() {
                                        update(creds);
                                    }
                                }
                                view.remember_checked_provider(index, Some(done.version), saved);
                            }
                        }
                        if !failed_providers.is_empty() {
                            for (provider_key, err) in &failed_providers {
                                let ui_id = provider_ui_id(provider_key);
                                if let Some(p) =
                                    view.state.sync_providers.iter_mut().find(|p| p.id == ui_id)
                                {
                                    p.last_error = Some(err.clone());
                                }
                            }
                            let summary = failed_providers
                                .iter()
                                .map(|(id, err)| format!("{id}: {err}"))
                                .collect::<Vec<_>>()
                                .join("; ");
                            view.migration.error = Some(summary);
                        }
                        if requested {
                            view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("sync.stopped").into();
                        } else if view.migration.initialized {
                            view.state.sync_last_status =
                                crate::chrome::i18n::Messages::current(cx)
                                    .text(if view.state.sync_convergent_enabled {
                                        "cloudSync.convergent.active"
                                    } else {
                                        "cloudSync.convergent.paused"
                                    })
                                    .into();
                        }
                    }
                    Err(_) if stopped => {
                        view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("sync.stopped").into();
                    }
                    Err(_) if paused => {
                        view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx)
                            .text("cloudSync.convergent.paused").into();
                    }
                    Err(error) => {
                        view.migration.error = Some(error.clone());
                        view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error, crate::chrome::i18n::Messages::current(cx));
                        for (i,p) in view.state.sync_providers.iter_mut().enumerate() {
                            if p.connected && only.is_none_or(|index| i == index) {
                                p.last_error = Some(error.clone());
                            }
                        }
                    }
                }
                if view.migration.initialized && !stopped {
                    if let Some(vault) = &view.vault_runtime {
                        cx.set_global(super::sync_overview::VaultSyncApplied(
                            vault.root_dir().into(),
                        ));
                    }
                }
                view.publish_sync_overview(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

fn field_name(
    address: &ConvergentConflictAddress,
    labels: crate::chrome::i18n::Messages,
) -> String {
    use ConvergentConflictAddress::*;
    let presence = labels.text("cloudSync.convergent.field.presence");
    let position = labels.text("cloudSync.convergent.field.position");
    match address {
        EntityPresence {
            collection,
            entity_id,
        } => format!("{collection}/{entity_id} · {presence}"),
        EntityPosition {
            collection,
            entity_id,
        } => format!("{collection}/{entity_id} · {position}"),
        EntityField {
            collection,
            entity_id,
            field,
        } => format!("{collection}/{entity_id} · {field}"),
        Setting { path } => format!("settings.{}", path.join(".")),
        SettingStructure { paths } => paths
            .iter()
            .map(|p| format!("settings.{}", p.join(".")))
            .collect::<Vec<_>>()
            .join(" ↔ "),
        StringEntryPresence { collection, value } => format!("{collection}/{value} · {presence}"),
        StringEntryPosition { collection, value } => format!("{collection}/{value} · {position}"),
    }
}

fn candidate_text(value: &serde_json::Value) -> String {
    let text = value.to_string();
    if text.encode_utf16().count() <= 180 {
        return text;
    }
    let prefix: Vec<_> = text.encode_utf16().take(177).collect();
    format!("{}...", String::from_utf16_lossy(&prefix))
}

pub(super) fn render(
    view: &SettingsWindowView,
    tokens: &NetcattyTokens,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    use netcatty_ui::prelude::*;
    let labels = crate::chrome::i18n::Messages::current(cx);
    let ui = to_ui_tokens(tokens);
    let busy = view.migration.busy || view.state.sync_providers.iter().any(|p| p.busy);
    let mut panel = div()
        .id("sync-replica-panel")
        .debug_selector(|| "convergent-sync-panel".into())
        .w_full()
        .rounded(px(netcatty_ui::tokens::RADIUS_LG))
        .border_1()
        .border_color(tokens.border)
        .bg(tokens.card)
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(16.));
    let heading = div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .debug_selector(|| "convergent-sync-icon".into())
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .mt(px(2.))
                .size(px(36.))
                .rounded(px(8.))
                .bg(tokens.muted)
                .child(
                    svg()
                        .path("icons/sync/flask.svg")
                        .size(px(18.))
                        .text_color(tokens.muted_foreground),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.foreground)
                                .child(labels.text("cloudSync.convergent.title")),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .rounded(px(5.))
                                .bg(tokens.muted)
                                .px(px(6.))
                                .py(px(2.))
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.muted_foreground)
                                .child(labels.text("cloudSync.convergent.experimental")),
                        ),
                )
                .child(
                    div()
                        .max_w(px(768.))
                        .text_size(px(12.))
                        .line_height(px(19.5))
                        .text_color(tokens.muted_foreground)
                        .child(labels.text("cloudSync.convergent.desc")),
                ),
        );
    panel = panel.child(heading.child(render_toggle(
        "sync-convergent",
        tokens,
        view.state.sync_convergent_enabled,
        |v, _, cx| {
            if v.migration.initialized {
                v.run_replica_action(Action::Pause(v.state.sync_convergent_enabled), cx);
            } else {
                v.run_replica_action(Action::Preview, cx);
            }
        },
        cx,
    ).disabled(busy)));
    if view.migration.initialized {
        panel = panel.child(div().flex().items_center().gap(px(8.)).text_xs().text_color(tokens.muted_foreground)
            .child(Icon::new(IconName::ShieldCheck).size(px(14.)).text_color(rgb(0x22c55e)))
            .child(
            labels.text(if view.state.sync_convergent_enabled {
                "cloudSync.convergent.active"
            } else {
                "cloudSync.convergent.paused"
            }),
        ));
    }
    if let Some(prepared) = &view.migration.prepared {
        let preview = &prepared.plan.preview;
        let mut block = div()
            .when(!busy, |panel| panel.debug_selector(|| "sync-replica-preview".into()))
            .rounded(px(6.))
            .bg(tokens.muted.alpha(0.4))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(labels.text("cloudSync.convergent.preview.title")),
            );
        let mut totals = div().flex().gap(px(8.));
        for (key, n) in [
            (
                "cloudSync.convergent.preview.entities",
                preview.entity_counts.values().sum::<usize>(),
            ),
            (
                "cloudSync.convergent.preview.providers",
                preview.providers.len(),
            ),
            (
                "cloudSync.convergent.preview.conflicts",
                preview.conflict_count,
            ),
        ] {
            totals = totals.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().text_lg().child(n.to_string()))
                    .child(div().text_size(px(10.)).text_color(tokens.muted_foreground).child(labels.text(key))),
            );
        }
        block = block.child(totals).child(
            div()
                .text_xs()
                .text_color(tokens.muted_foreground)
                .child(labels.text("cloudSync.convergent.preview.compatibility")),
        );
        for p in &preview.providers {
            let status = labels.text(match p.status.as_str() {
                "blocked" => "cloudSync.convergent.preview.status.blocked",
                "empty" => "cloudSync.convergent.preview.status.empty",
                "ready" => "cloudSync.convergent.preview.status.ready",
                _ => "cloudSync.convergent.preview.status.unavailable",
            });
            let schema = p.schema_version.as_str().map(str::to_owned)
                .unwrap_or_else(|| p.schema_version.to_string());
            let mut detail = format!("{status} · {} {schema}", labels.text("cloudSync.convergent.preview.schema"));
            if let Some(message) = p.message.as_deref().filter(|m| !m.is_empty()) {
                detail.push_str(" · ");
                detail.push_str(message);
            }
            block = block.child(
                div().flex().items_start().justify_between().gap(px(12.))
                    .px(px(8.)).py(px(6.)).text_xs()
                    .child(div().font_weight(FontWeight::MEDIUM).child(p.provider.clone()))
                    .child(div().min_w_0().text_right().text_color(tokens.muted_foreground).child(detail)),
            );
        }
        if !preview.blocked_reasons.is_empty() {
            block = block.child(
                div().rounded(px(6.)).bg(tokens.destructive.alpha(0.05)).p(px(8.))
                    .text_xs().text_color(tokens.destructive).child(preview.blocked_reasons.join(" · ")),
            );
        }
        block = block.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    NcButton::new("sync-replica-cancel", &ui)
                        .variant(NcButtonVariant::Ghost).size(NcButtonSize::Compact)
                        .label(labels.text("common.cancel"))
                        .disabled(busy)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.migration.discard_preview();
                            cx.notify();
                        })),
                )
                .child(
                    NcButton::new("sync-replica-confirm", &ui)
                        .size(NcButtonSize::Compact)
                        .label(labels.text("cloudSync.convergent.preview.confirm"))
                        .disabled(!preview.can_initialize || busy)
                        .on_click(cx.listener(|v, _, _, cx| {
                            // Share the immutable snapshot until initialization succeeds.
                            // A rejected confirmation must preserve the user's choices.
                            if let Some(p) = v.migration.prepared.clone() {
                                v.run_replica_action(Action::Confirm(p), cx);
                            }
                        })),
                ),
        );
        panel = panel.child(block);
    }
    if let Some(message) = &view.migration.error {
        panel = panel.child(
            div().debug_selector(|| "sync-replica-error".into())
                .flex().items_start().gap(px(8.)).rounded(px(6.)).p(px(8.))
                .bg(tokens.destructive.alpha(0.05)).text_xs().text_color(tokens.destructive)
                .child(Icon::new(IconName::TriangleAlert).size(px(14.)))
                .child(div().min_w_0().child(super::sync_feedback::failure(message, labels))),
        );
    }
    let conflicts = view
        .migration
        .prepared
        .as_ref()
        .map(|p| p.plan.preview.conflicts.as_slice())
        .unwrap_or(&view.migration.conflicts);
    if !conflicts.is_empty() {
        panel = panel.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(
            labels.format(
                "cloudSync.convergent.conflicts.title",
                &[("count", &conflicts.len().to_string())],
            ),
        ));
    }
    for (i, conflict) in conflicts.iter().enumerate() {
        panel = panel.child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child(field_name(&conflict.address, labels)),
        );
        for (j, candidate) in conflict.candidates.iter().enumerate() {
            let address = conflict.address.clone();
            let dot = dot_key(&candidate.dot);
            let display = if candidate.tombstone {
                labels
                    .text("cloudSync.convergent.conflict.empty")
                    .to_owned()
            } else if conflicts::is_secret(conflict) {
                labels
                    .text(
                        if candidate
                            .value
                            .as_ref()
                            .is_none_or(serde_json::Value::is_null)
                        {
                            "cloudSync.convergent.conflict.empty"
                        } else {
                            "cloudSync.convergent.conflict.secretSet"
                        },
                    )
                    .to_owned()
            } else {
                candidate
                    .value
                    .as_ref()
                    .map(candidate_text)
                    .unwrap_or_default()
            };
            let (date, time) = netcatty_domain::session_log::date_and_clock(
                i64::try_from(candidate.hlc.wall_time).unwrap_or(i64::MAX),
                labels.locale(),
            );
            let mut device_info = format!("{} · {date} {time}", candidate.dot.device_id);
            if candidate.selected {
                device_info.push_str(" · ");
                device_info.push_str(labels.text("cloudSync.convergent.conflict.current"));
            }
            let id = SharedString::from(format!("sync-replica-choose-{i}-{j}"));
            panel = panel.child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(display),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(tokens.muted_foreground)
                                    .child(device_info),
                            ),
                    )
                    .child(
                        NcButton::new(id, &ui)
                            .variant(if candidate.selected {
                                NcButtonVariant::Secondary
                            } else {
                                NcButtonVariant::Ghost
                            })
                            .size(NcButtonSize::Compact)
                            .disabled(busy)
                            .label(labels.text("cloudSync.convergent.conflict.choose"))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(p) = v.migration.prepared.as_mut() {
                                    let Some(p) = std::sync::Arc::get_mut(p) else { return };
                                    v.migration.error = p.choose(&address, &dot).err().map(|e| e.to_string());
                                    cx.notify();
                                } else {
                                    v.run_replica_action(
                                        Action::Choose(address.clone(), dot.clone()),
                                        cx,
                                    );
                                }
                            })),
                    ),
            );
        }
    }
    if view.migration.initialized {
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(tokens.muted_foreground)
                    .child(labels.text(if view.migration.confirm_downgrade {
                        "cloudSync.convergent.downgrade.confirm"
                    } else {
                        "cloudSync.convergent.downgrade.desc"
                    })),
            );
        if view.migration.confirm_downgrade {
            row = row.child(
                NcButton::new("sync-replica-downgrade-cancel", &ui)
                    .variant(NcButtonVariant::Ghost)
                    .label(labels.text("common.cancel"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.migration.confirm_downgrade = false;
                        cx.notify();
                    })),
            );
        }
        row = row.child(
            NcButton::new("sync-replica-downgrade", &ui)
                .variant(if view.migration.confirm_downgrade {
                    NcButtonVariant::Destructive
                } else {
                    NcButtonVariant::Ghost
                })
                .size(NcButtonSize::Compact)
                .disabled(busy)
                .label(labels.text("cloudSync.convergent.downgrade.button"))
                .on_click(cx.listener(|v, _, _, cx| {
                    if v.migration.confirm_downgrade {
                        v.run_replica_action(Action::Downgrade, cx);
                    } else {
                        v.migration.confirm_downgrade = true;
                        cx.notify();
                    }
                })),
        );
        panel = panel.child(row);
    }
    panel.into_any_element()
}
