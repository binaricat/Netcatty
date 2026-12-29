use super::*;
use crate::chrome::settings::sync_overview::{VaultSyncApplied, publish_checked, publish_profile, publish_idle_preserving_pending};
use crate::runtime::sync_runtime::{CloudInspection, ProfileProgress, RecoveryPreview, stop};
use netcatty_sync_core::Tick;
use crate::theme::NetcattyTokens;
use netcatty_domain::models::SecurityState;
use netcatty_ui::prelude::{NcButton, NcButtonVariant, NcDialog};

#[derive(Default)]
pub(super) struct PendingEdits {
    generation: u64,
    input: Option<(Option<std::time::SystemTime>, u64, bool)>,
    due: Option<Instant>,
    initial_hash: Option<String>,
    applied_skip_hash: Option<String>,
    #[cfg(test)]
    pub(super) capture_actions: Option<Vec<Tick>>,
}

impl PendingEdits {
    fn cancel(&mut self, storage: &SettingsRuntime, cx: &mut App) {
        if self.input.take().is_some() {
            self.generation = self.generation.wrapping_add(1);
            self.due = None;
            self.initial_hash = None;
            self.applied_skip_hash = None;
            crate::chrome::settings::sync_overview::set_pending(storage, false, cx);
        }
    }
}

pub(super) struct Preferences {
    restore_until: Option<i64>,
    modified: Option<std::time::SystemTime>,
    connected: bool,
    portable: Option<serde_json::Value>,
    portable_changed: Option<std::time::SystemTime>,
    auto: bool,
    minutes: u64,
}

impl NetcattyShell {
    pub(super) fn restore_sync_session(&self, cx: &mut Context<Self>) {
        let lock = self.app_lock_runtime.read(cx);
        if self.window_role != ShellWindowRole::Primary || self.app_locked || lock.is_locked() {
            return;
        }
        let epoch = lock.version();
        let runtime = self.sync_runtime.clone();
        cx.spawn(async move |this, cx| {
            // Queue behind an older epoch, then recheck before reading any secret.
            let mut runtime = runtime.lock_owned().await;
            let Ok(Some(task)) = this.update(cx, |shell, cx| {
                let lock = shell.app_lock_runtime.read(cx);
                if shell.app_locked || lock.is_locked() || lock.version() != epoch
                    || (!runtime.desktop_pending && !runtime.can_restore_session())
                {
                    return None;
                }
                let hosts: Vec<String> = if runtime.desktop_pending && !cfg!(target_os = "macos") {
                    shell.vault_runtime.as_ref()?.snapshot().payload.hosts.iter().map(|h| h.id.clone()).collect()
                } else { Vec::new() };
                Some(cx.background_executor().spawn(async move {
                    let importing = runtime.desktop_pending;
                    let candidate = if importing {
                        runtime.prepare_desktop(&hosts).ok().flatten()
                    } else { runtime.prepare_session() };
                    // An intervening app lock defers publication to prepare_session.
                    let imported = (importing && !runtime.desktop_pending)
                        || candidate.as_ref().is_some_and(SyncRuntime::importing_desktop);
                    (runtime, candidate, imported)
                }))
            }) else { return };
            // Never install a result that crossed an app lock or outlived the window.
            let (mut runtime, candidate, imported) = task.await;
            let _ = this.update(cx, |shell, cx| {
                let lock = shell.app_lock_runtime.read(cx);
                if !shell.app_locked && !lock.is_locked() && lock.version() == epoch {
                    if let Some(candidate) = candidate {
                        let profile = shell.settings_runtime.as_mut().zip(shell.vault_runtime.as_ref());
                        runtime.restore_session(candidate, profile);
                    }
                    if let Some(settings) = shell.settings_runtime.as_ref().filter(|_| imported) {
                        cx.set_global(crate::chrome::settings::sync_overview::DesktopSyncImported(
                            settings.root_dir().into(),
                        ));
                    }
                }
                drop(runtime);
                shell.request_visible_sync_check();
                cx.refresh_windows();
            });
        }).detach();
    }

    pub(super) fn request_visible_sync_check(&self) {
        if crate::upgrade_pending() || self.app_locked || self.sync_recovery.is_some()
            || !self.auto_sync_prefs.as_ref().is_some_and(|p| p.connected && p.auto && p.restore_until.is_none())
        {
            return;
        }
        if let Ok(mut runtime) = self.sync_runtime.try_lock() {
            if runtime.state().security_state == SecurityState::Unlocked {
                runtime.schedule.on_window_visible();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn tick_auto_sync(&mut self, now: Instant, cx: &mut Context<Self>) {
        self.tick_with_online(now, cx, || false);
    }

    pub(super) fn tick_with_online(&mut self, now: Instant, cx: &mut Context<Self>, take_online: impl FnOnce() -> bool) {
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        if crate::upgrade_startup::probe::event("sync") { return; }
        self.tick_at(now, chrono::Utc::now().timestamp_millis(), cx, take_online);
    }

    fn tick_at(&mut self, now: Instant, now_ms: i64, cx: &mut Context<Self>, take_online: impl FnOnce() -> bool) {
        if crate::upgrade_pending() {
            return;
        }
        if self.app_locked {
            take_online();
            return;
        }
        let (Some(storage), Some(local)) =
            (self.settings_runtime.as_ref(), self.vault_runtime.as_ref())
        else {
            take_online();
            return;
        };
        let runtime = self.sync_runtime.clone();
        let Ok(mut gate) = runtime.try_lock() else {
            return;
        };
        let online = take_online();
        if online {
            // Forwarding recovery is independent of cloud sync and its lock.
            self.recover_port_forwards_on_network_restore(cx);
        }
        if gate.state().security_state != SecurityState::Unlocked || gate.gist_restore_pending {
            self.pending_sync.cancel(storage, cx);
            if self.sync_recovery.take().is_some() {
                cx.notify();
            }
            return;
        }
        if self.sync_recovery.is_some() {
            return;
        }
        let modified = storage.settings_modified();
        if self
            .auto_sync_prefs
            .as_ref()
            .is_none_or(|p| p.modified != modified || p.restore_until.is_some_and(|deadline| {
                !netcatty_domain::sync::evaluate_restore_in_progress(Some(deadline), now_ms).0
            }))
        {
            let Ok(mut settings) = SettingsRuntime::open_in_dir(storage.root_dir().into()) else {
                return;
            };
            settings.clear_expired_restore(now_ms);
            let prefs = settings.settings().extras.get("syncPrefs");
            let mut projected = netcatty_domain::models::SyncPayload::default();
            if settings.export_cloud_preferences(&mut projected).is_err() {
                return;
            }
            let portable = projected.raw_settings_json;
            let portable_changed = self.auto_sync_prefs.as_ref().and_then(|prior| {
                if prior.portable == portable {
                    prior.portable_changed
                } else {
                    modified
                }
            });
            let connected_map = crate::runtime::cloud_connections::automatic(&settings, false);
            let primary_provider = netcatty_domain::sync::pick_connected_auto_sync_provider(
                connected_map.keys().map(String::as_str),
            );
            self.auto_sync_prefs = Some(Preferences {
                portable,
                portable_changed,
                modified,
                connected: primary_provider.is_some(),
                restore_until: settings.active_restore_deadline(now_ms),
                auto: settings.auto_sync_enabled(),
                minutes: prefs
                    .and_then(|p| p["autoSyncInterval"].as_u64())
                    .unwrap_or(5),
            });
        }
        let prefs = self.auto_sync_prefs.as_ref().unwrap();
        if !prefs.connected || prefs.restore_until.is_some() {
            self.pending_sync.cancel(storage, cx);
            gate.schedule = Default::default();
            return;
        }
        let (auto, minutes) = (prefs.auto, prefs.minutes);
        if online && auto {
            gate.schedule.on_window_visible();
        }
        let portable_changed = prefs.portable_changed;
        let stamp = local.vault_modified().max(portable_changed);
        let input = (stamp, gate.revision_number(), gate.include_chat_history);
        if self.pending_sync.input != Some(input) {
            self.pending_sync.generation = self.pending_sync.generation.wrapping_add(1);
            self.pending_sync.input = Some(input);
            self.pending_sync.due = Some(now + std::time::Duration::from_millis(200));
        } else if self.pending_sync.due.is_some_and(|at| now >= at) && gate.schedule.is_ready() {
            let generation = self.pending_sync.generation;
            self.pending_sync.due = None;
            if let Ok(vault) = local.reopen() {
                let observer = runtime.clone();
                let job =
                    TokioRuntime::spawn(
                        cx,
                        async move { observer.lock().await.pending_hashes(&vault) },
                    );
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok((current, base))) = job.await {
                        let _ = this.update(cx, |shell, cx| {
                            if shell.pending_sync.generation != generation {
                                return;
                            }
                            let initial = shell
                                .pending_sync
                                .initial_hash
                                .get_or_insert_with(|| current.clone());
                            let last_synced = base.as_deref().unwrap_or(initial.as_str());
                            let decision = netcatty_domain::sync::resolve_auto_sync_hash_decision(
                                &current,
                                last_synced,
                                shell.pending_sync.applied_skip_hash.as_deref(),
                            );
                            if decision == netcatty_domain::sync::AutoSyncHashDecision::SkipApplied
                            {
                                shell.pending_sync.applied_skip_hash = None;
                            }
                            let pending =
                                decision == netcatty_domain::sync::AutoSyncHashDecision::Sync;
                            if let Some(settings) = &shell.settings_runtime {
                                crate::chrome::settings::sync_overview::set_pending(
                                    settings, pending, cx,
                                );
                            }
                        });
                    }
                })
                .detach();
            }
        }
        if stop::status(storage.root_dir()).is_some() { return; }
        let Some(action) = gate.schedule.due(now, stamp, auto, minutes) else {
            return;
        };
        #[cfg(test)]
        if let Some(actions) = &mut self.pending_sync.capture_actions {
            actions.push(action);
            match action {
                Tick::Inspect => gate.schedule.inspected(now, stamp, stamp),
                Tick::Edits => gate.schedule.completed(now, true, stamp, stamp),
            }
            return;
        }
        let mut settings = match SettingsRuntime::open_in_dir(storage.root_dir().into()) {
            Ok(s) => s,
            Err(_) => {
                gate.schedule.completed(now, false, stamp, stamp);
                return;
            }
        };
        let mut vault = match local.reopen() {
            Ok(vault) => vault,
            Err(_) => {
                gate.schedule.completed(now, false, stamp, stamp);
                return;
            }
        };
        let generation = gate.security_generation();
        let version = gate.state().local_version;
        let Some(lease) = stop::Lease::acquire(settings.root_dir()) else {
            gate.schedule.stopped(now);
            return;
        };
        let job_lease = lease.clone();
        drop(gate);
        publish_profile(&settings, version, true, None, &[], cx);
        let root = settings.root_dir().to_owned();
        let plugin_host = crate::runtime::cloud_connections::plugin::for_profile(settings.root_dir(), cx);
        let job = TokioRuntime::spawn(cx, async move {
            let mut sync = runtime.lock().await;
            sync.plugin_host = plugin_host;
            let mut progress = ProfileProgress::default();
            let mut skipped_edit = false;
            let result = stop::scope(Some(job_lease.clone()), async {
                if sync.security_generation() != generation || sync.gist_restore_pending {
                    return Ok((None, false));
                }
                if action == Tick::Edits && sync.edits_match_synced_profile(&vault, &settings)? {
                    skipped_edit = true;
                    return Ok((None, false));
                }
                let inspection = sync.inspect_profile(&vault, &settings).await?;
                match inspection {
                    CloudInspection::Recovery(preview) => Ok((Some(preview), false)),
                    CloudInspection::Paused => Ok((None, false)),
                    _ => {
                        // Re-read the preference when a debounced edit is actually about to upload.
                        settings = SettingsRuntime::open_in_dir(root)?;
                        if settings.active_restore_deadline(chrono::Utc::now().timestamp_millis()).is_some() {
                            return Ok((None, false));
                        }
                        let enabled = settings.auto_sync_enabled();
                        let should_sync = match action {
                            Tick::Edits => enabled,
                            Tick::Inspect => matches!(inspection, CloudInspection::Changed | CloudInspection::InspectMirrors)
                                && (enabled
                                    || !sync
                                        .replica_status(
                                            &sync
                                                .unlocked_credentials()
                                                .ok_or(
                                                    netcatty_domain::DomainError::DecryptionFailed,
                                                )?
                                                .0,
                                        )?
                                        .0),
                        };
                        if should_sync {
                            sync.sync_profile(&mut vault, &mut settings, &mut progress, Some(action)).await?;
                        }
                        Ok((None, should_sync))
                    }
                }
            }).await;
            if sync.security_generation() != generation || sync.gist_restore_pending {
                return None;
            }
            let after = vault.vault_modified().max(portable_changed);
            if matches!(&result, Err(netcatty_domain::DomainError::SyncStopped)) || (result.is_ok() && job_lease.requested()) {
                sync.schedule.stopped(Instant::now());
            } else if skipped_edit {
                sync.schedule.edits_unchanged(Instant::now(), after, stamp);
            } else if action == Tick::Inspect && result.is_ok() && !progress.applied && !progress.uploaded {
                // A visibility check can run during the three-second edit
                // debounce. An unchanged mirror did not upload those edits.
                sync.schedule.inspected(Instant::now(), after, stamp);
            } else {
                sync.schedule.completed(Instant::now(), result.is_ok(), after, stamp);
            }
            sync.schedule.recovery_pending = !job_lease.requested() && matches!(&result, Ok((Some(_), _)));
            Some((
                result as Result<_, netcatty_domain::DomainError>,
                sync.state().local_version,
                settings,
                progress,
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let requested = lease.requested();
            drop(lease);
            if let Ok(Some((result, version, settings, progress))) = result {
                let recovery = matches!(&result, Ok((Some(_), _)));
                let profile = settings.root_dir().to_owned();
                let delivered = this.update(cx, |shell, cx| match result {
                    Err(netcatty_domain::DomainError::SyncStopped) => {
                        publish_idle_preserving_pending(&settings, version, progress.checked, cx);
                        if progress.applied { cx.set_global(VaultSyncApplied(settings.root_dir().into())); }
                    }
                    Ok(_) if requested => {
                        publish_idle_preserving_pending(&settings, version, progress.checked, cx);
                        if progress.applied { cx.set_global(VaultSyncApplied(settings.root_dir().into())); }
                    }
                    Ok((Some(preview), _)) => {
                        publish_idle_preserving_pending(&settings, version, progress.checked, cx);
                        shell.sync_recovery = Some(preview);
                        cx.notify();
                    }
                    Ok((None, true)) => {
                        publish_checked(&settings, version, None, progress.checked, cx);
                        if progress.applied {
                            cx.set_global(VaultSyncApplied(settings.root_dir().into()));
                        }
                    }
                    Ok((None, false)) => {
                        publish_idle_preserving_pending(&settings, version, progress.checked, cx);
                        if crate::runtime::cloud_connections::list(&settings).keys().any(|id| matches!(id.as_str(), "webdav" | "s3")) {
                            if let Some(handle) = shell.settings_window(cx) {
                                let _ = handle.update(cx, |_, window, _| window.refresh());
                            }
                        }
                    }
                    Err(error) => {
                        publish_checked(&settings, version, Some(error.to_string()), progress.checked, cx);
                        if progress.applied {
                            cx.set_global(VaultSyncApplied(settings.root_dir().into()));
                        }
                    }
                });
                if delivered.is_err() && recovery {
                    let runtime = SyncRuntime::shared(profile.join("checkpoints"));
                    runtime.lock().await.schedule = Default::default();
                }
            } else {
                let _ = this.update(cx, |shell, cx| {
                    if let Some(settings) = &shell.settings_runtime {
                        publish_idle_preserving_pending(settings, version, Default::default(), cx);
                    }
                });
            }
        })
        .detach();
    }

    fn resolve_sync_recovery(&mut self, restore: bool, cx: &mut Context<Self>) {
        let Some(preview) = self.sync_recovery.clone() else {
            return;
        };
        if self.app_locked {
            return;
        }
        if !restore {
            if let Ok(mut sync) = self.sync_runtime.try_lock() {
                sync.schedule.keep_empty();
            }
            self.sync_recovery = None;
            cx.notify();
            return;
        }
        let (Some(settings), Some(local)) =
            (self.settings_runtime.as_ref(), self.vault_runtime.as_ref())
        else {
            return;
        };
        let Ok(mut settings) = SettingsRuntime::open_in_dir(settings.root_dir().into()) else {
            return;
        };
        let Ok(mut vault) = local.reopen() else {
            return;
        };
        let runtime = self.sync_runtime.clone();
        self.sync_recovery = None;
        cx.notify();
        let plugin_host = crate::runtime::cloud_connections::plugin::for_profile(settings.root_dir(), cx);
        let job = TokioRuntime::spawn(cx, async move {
            let mut sync = runtime.lock().await;
            sync.plugin_host = plugin_host;
            let result = sync
                .restore_preview(&preview, &mut vault, &mut settings)
                .await;
            let stamp = vault.vault_modified();
            sync.schedule.recovery_pending = false;
            if result.is_err() {
                sync.schedule = Default::default();
            } else {
                sync.schedule.completed(Instant::now(), true, stamp, stamp);
            }
            (result, sync.state().local_version, settings)
        });
        cx.spawn(async move |this, cx| {
            if let Ok((result, version, settings)) = job.await {
                let _ = this.update(cx, |_, cx| {
                    let success = result.is_ok();
                    publish_profile(
                        &settings,
                        version,
                        false,
                        result.err().map(|e| e.to_string()),
                        &[],
                        cx,
                    );
                    if success {
                        cx.set_global(VaultSyncApplied(settings.root_dir().into()));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn render_sync_recovery(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let RecoveryPreview {
            hosts,
            keys,
            proxies,
            snippets,
            notes,
            ..
        } = self.sync_recovery.as_ref()?;
        let ui = crate::ui_bridge::to_ui_tokens(tokens);
        let label = crate::chrome::i18n::Messages::current(cx);
        let counts = label.format(
            "sync.autoSync.emptyVaultConflict.cloudSummary",
            &[
                ("hosts", &hosts.to_string()),
                ("keys", &keys.to_string()),
                ("proxies", &proxies.to_string()),
                ("proxyProfiles", &proxies.to_string()),
                ("snippets", &snippets.to_string()),
                ("notes", &notes.to_string()),
            ],
        );
        let mut actions = div().flex().flex_col().gap(px(8.)).w_full();
        for (restore, id, title, description) in [
            (
                true,
                "cloud-recovery-restore",
                "sync.autoSync.emptyVaultConflict.restore",
                "sync.autoSync.emptyVaultConflict.restoreDesc",
            ),
            (
                false,
                "cloud-recovery-keep",
                "sync.autoSync.emptyVaultConflict.keepEmpty",
                "sync.autoSync.emptyVaultConflict.keepEmptyDesc",
            ),
        ] {
            let content=div().w_full().flex().items_center().gap(px(8.))
                .child(div().flex_shrink_0().size(px(16.)).debug_selector(move||format!("{id}-icon"))
                    .child(gpui_kit::component::Icon::new(if restore {gpui_kit::assets::IconName::Download} else {gpui_kit::assets::IconName::Trash}).size(px(16.))))
                .child(div().min_w_0().flex().items_center().gap(px(4.)).child(label.text(title))
                    .child(div().min_w_0().truncate().text_size(px(12.)).opacity(0.70).child(format!("— {}",label.text(description)))));
            let button = NcButton::new(id, &ui)
                .full_width().accessibility_label(format!("{} — {}",label.text(title),label.text(description)))
                .variant(if restore {
                    NcButtonVariant::Default
                } else {
                    NcButtonVariant::Outline
                })
                .content(content)
                .on_click(cx.listener(move |s, _, _, cx| s.resolve_sync_recovery(restore, cx)));
            actions = actions.child(button);
        }
        Some(
            NcDialog::new(
                "cloud-vault-recovery",
                label.text("sync.autoSync.emptyVaultConflict.title"),
                &ui,
            )
            .title_prefix(div().size(px(20.)).flex_shrink_0().debug_selector(||"cloud-recovery-warning".into())
                .child(gpui_kit::component::Icon::new(gpui_kit::assets::IconName::TriangleAlert).size(px(20.)).text_color(ui.amber())))
            .description(label.text("sync.autoSync.emptyVaultConflict.description"))
            .width(448.)
            .dismiss_on_backdrop(false)
            .dismiss_on_escape(false)
            .hide_close_button(true)
            .child(
                div()
                    .bg(tokens.muted.alpha(0.3))
                    .rounded(px(8.))
                    .p(px(12.))
                    .text_size(px(14.))
                    .child(div().mb(px(4.)).font_weight(FontWeight::MEDIUM).text_color(tokens.muted_foreground).child(label.text("sync.autoSync.emptyVaultConflict.cloudLabel")))
                    .child(div().child(counts)),
            )
            .footer(actions)
            .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn online_edge_survives_runtime_contention() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let runtime = s.sync_runtime.clone();
        let now = Instant::now();
        let mut guard = runtime.try_lock().unwrap();
        guard.unlock_master_key("synthetic online fixture").unwrap();
        guard.schedule.manual_success(now);
        s.auto_sync_prefs = Some(Preferences {
            restore_until: None,
            modified: s.settings_runtime.as_ref().unwrap().settings_modified(),
            connected: true, auto: true, minutes: 5, portable: None, portable_changed: None,
        });
        s.pending_sync.capture_actions = Some(Vec::new());
        let pending = std::cell::Cell::new(true);
        let take = || pending.replace(false);
        s.tick_with_online(now, cx, take);
        assert!(pending.get());
        drop(guard);
        s.tick_with_online(now, cx, take);
        assert!(!pending.get());
        s.tick_with_online(now, cx, take);
        assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect][..]));
        s.auto_sync_prefs.as_mut().unwrap().auto = false;
        pending.set(true);
        s.tick_with_online(now, cx, take);
        assert!(!pending.get());
        s.auto_sync_prefs.as_mut().unwrap().auto = true;
        s.tick_with_online(now, cx, take);
        assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect][..]));
        pending.set(true);
        s.tick_with_online(now, cx, take);
        assert_eq!(s.pending_sync.capture_actions.as_deref(), Some(&[Tick::Inspect; 2][..]));
    }));
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn sync_checks_on_visibility_not_focus() {
    use gpui_kit::WindowVisibility::{Hidden, Visible};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let runtime = ui.update(|_, cx| shell.update(cx, |s, _| {
        s.auto_sync_prefs = Some(Preferences {
            restore_until: None,
            modified: None, connected: true, portable: None, portable_changed: None,
            auto: true, minutes: 5,
        });
        s.sync_runtime.clone()
    }));
    let now = Instant::now();
    let due = || runtime.try_lock().unwrap().schedule.due(now, None, true, 5);
    let restore = |ui: &mut VisualTestContext| {
        ui.simulate_visibility_change(Hidden);
        ui.run_until_parked();
        ui.simulate_visibility_change(Visible);
        ui.run_until_parked();
    };
    runtime.try_lock().unwrap().schedule.manual_success(now);
    restore(&mut ui);
    assert_eq!(due(), None, "locked vault");
    runtime.try_lock().unwrap().unlock_master_key("visibility fixture").unwrap();
    runtime.try_lock().unwrap().schedule.manual_success(now);
    let configure = |ui: &mut VisualTestContext, locked, connected, auto| {
        ui.update(|_, cx| shell.update(cx, |s, _| {
            s.app_locked = locked;
            let prefs = s.auto_sync_prefs.as_mut().unwrap();
            prefs.connected = connected;
            prefs.auto = auto;
        }));
    };
    for (locked, connected, auto) in [(true, true, true), (false, false, true), (false, true, false)] {
        configure(&mut ui, locked, connected, auto);
        restore(&mut ui);
        assert_eq!(due(), None);
    }
    configure(&mut ui, false, true, true);
    let busy = runtime.try_lock().unwrap();
    restore(&mut ui);
    drop(busy);
    assert_eq!(due(), None);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.deactivate_window();
    ui.run_until_parked();
    assert!(!ui.update(|w, _| w.is_window_active()));
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    assert!(ui.update(|w, _| w.is_window_active()));
    assert_eq!(due(), None, "focus alone");
    let handle = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut settings = VisualTestContext::from_window(handle, &app);
    restore(&mut settings);
    assert_eq!(due(), None, "settings window");
    ui.simulate_visibility_change(Hidden);
    ui.run_until_parked();
    assert_eq!(due(), None, "hidden");
    ui.simulate_visibility_change(Visible);
    ui.run_until_parked();
    assert_eq!(due(), Some(Tick::Inspect));
    runtime.try_lock().unwrap().schedule.completed(now, true, None, None);
    ui.simulate_visibility_change(Visible);
    ui.run_until_parked();
    assert_eq!(due(), None, "duplicate visible");
    let weak = shell.downgrade();
    ui.update(|w, _| w.remove_window());
    drop(shell);
    restore(&mut settings);
    assert!(weak.upgrade().is_none());
    assert_eq!(due(), None, "closed primary");
}

#[cfg(all(test, feature = "ui-tests"))]
mod pending_tests;
