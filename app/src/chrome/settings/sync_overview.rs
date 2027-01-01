use super::{CloudProviderState, SettingsState, SettingsWindowView, SyncProviderCredentials};
use crate::chrome::overlays::SyncPopoverSummary;
use crate::gpui::{App, Context, Global};
use crate::runtime::sync_runtime::stop;
use crate::runtime::{
    cloud_connections::{self, Connection},
    settings_runtime::SettingsRuntime,
    sync_runtime::ManualChoice,
    vault_runtime::VaultRuntime,
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) struct ManualReview {
    pub provider_idx: usize,
    credential_slot: String,
    pub snapshot: crate::runtime::sync_runtime::ReviewSnapshot,
    pub conflict: Option<netcatty_domain::models::ConflictInfo>,
    pub error: Option<String>,
}

#[derive(Default)]
pub(crate) struct LiveSyncStatus(BTreeMap<PathBuf, SyncPopoverSummary>);
impl Global for LiveSyncStatus {}
pub(crate) struct VaultSyncApplied(pub PathBuf);
impl Global for VaultSyncApplied {}
pub(super) struct MirrorsChecked(pub PathBuf, pub BTreeMap<String, Option<String>>);
impl Global for MirrorsChecked {}

pub(crate) fn publish_checked(
    settings: &SettingsRuntime,
    version: u64,
    error: Option<String>,
    checked: BTreeMap<String, Option<String>>,
    cx: &mut App,
) {
    let failed = checked.iter().filter_map(|(id, e)| e.as_ref().map(|_| id.as_str())).collect::<Vec<_>>();
    publish_profile(settings, version, false, error, &failed, cx);
    if !checked.is_empty() {
        cx.set_global(MirrorsChecked(settings.root_dir().into(), checked));
    }
}

/// Broadcast when a settings window changed the on-disk local backup set, so every
/// settings window in the process reloads its list (Electron `netcatty:vaultBackups:changed`).
pub(crate) struct VaultBackupsChanged;
impl Global for VaultBackupsChanged {}

#[cfg(test)]
mod restore_tests;

// A background SettingsState also contains default rows for providers that
// weren't restored. Those rows are not instructions to clear a user's draft.
pub(super) fn merge_restored(
    state: &mut SettingsState,
    providers: Vec<CloudProviderState>,
    read: &BTreeMap<String, Connection>,
    current: &BTreeMap<String, Connection>,
) {
    for restored in providers {
        if !restored.connected && restored.last_error.is_none() {
            continue;
        }
        let Some(saved) = read.get(&restored.id) else { continue };
        if current.get(&restored.id).is_none_or(|c| c.credential_slot != saved.credential_slot) {
            continue;
        }
        if state.sync_provider_dialog.as_ref() == Some(&restored.id) {
            state.pending_provider_restore = Some((saved.credential_slot.clone(), restored));
            continue;
        }
        let Some(row) = state.sync_providers.iter_mut().find(|p| p.id == restored.id) else {
            state.sync_providers.push(restored);
            continue;
        };
        if row.connected || row.busy || row.last_error.is_some() {
            continue;
        }
        if restored.connected {
            row.creds = restored.creds;
            row.account = restored.account;
            row.connected = true;
        }
        row.missing_slot = restored.missing_slot;
        row.last_error = restored.last_error;
    }
}

pub(super) fn reconcile_pending(
    state: &mut SettingsState, id: &str, current: &BTreeMap<String, Connection>,
) {
    let Some((slot, restored)) = state.pending_provider_restore.take() else { return };
    if restored.id != id || current.get(id).is_none_or(|c| c.credential_slot != slot) {
        return;
    }
    // A successful submit already populated the row and must take priority.
    merge_restored(state, vec![restored], current, current);
}

pub(super) fn restore(
    state: &mut SettingsState,
    saved: &BTreeMap<String, Connection>,
    vault: &VaultRuntime,
) {
    for (id, connection) in saved {
        if netcatty_domain::models::is_plugin_cloud_provider_id(id)
            && !state.sync_providers.iter().any(|p| p.id == *id) {
            state.sync_providers.push(CloudProviderState::unavailable(id, &connection.name));
        }
    }
    for provider in &mut state.sync_providers {
        let Some(display) = saved.get(&provider.id) else {
            continue;
        };
        match vault.cloud_credentials::<SyncProviderCredentials>(&display.credential_slot) {
            Ok(Some(creds)) => {
                provider.creds = creds;
                provider.account = display.account.clone();
                provider.connected = true;
            }
            Ok(None) => {
                if provider.is_plugin(){provider.missing_slot=Some(display.credential_slot.clone())}
                provider.last_error = Some("Saved credentials are missing".into());
            }
            Err(error) => provider.last_error = Some(error.to_string()),
        }
    }
}

const PROVIDER_ORDER: [&str; 5] = ["github", "google", "onedrive", "webdav", "s3"];

fn summary(
    saved: &BTreeMap<String, Connection>,
    providers: &[CloudProviderState],
    local_version: u64,
) -> SyncPopoverSummary {
    let active = providers
        .iter()
        .find(|p| p.busy)
        .or_else(|| providers.iter().find(|p| p.last_error.is_some()))
        .or_else(|| providers.iter().find(|p| p.connected));
    let provider_id = active.map(|p| p.id.as_str()).or_else(|| {
        providers
            .is_empty()
            .then(|| PROVIDER_ORDER.into_iter().find(|id| saved.contains_key(*id))
                .or_else(|| saved.keys().next().map(String::as_str)))
            .flatten()
    });
    let stored = provider_id.and_then(|id| saved.get(id));
    SyncPopoverSummary {
        provider_id: provider_id.map(str::to_owned),
        provider_name: active
            .map(|p| p.name.to_owned())
            .or_else(|| stored.map(|p| p.name.clone())),
        account_label: active
            .and_then(|p| p.account.clone())
            .or_else(|| stored.and_then(|p| p.account.clone())),
        local_version,
        remote_version: stored.and_then(|c| c.last_version),
        is_syncing: providers.iter().any(|p| p.busy),
        stop: None,
        pending_edits: false,
        error_message: active.and_then(|p| p.last_error.clone()),
    }
}

pub(crate) fn header(
    settings: Option<&SettingsRuntime>,
    local_version: Option<u64>,
    cx: &App,
) -> SyncPopoverSummary {
    if let Some(settings) = settings {
        if let Some(cached) = cx
            .try_global::<LiveSyncStatus>()
            .and_then(|live| live.0.get(settings.root_dir()))
        {
            let mut current = cached.clone();
            if let Some(version) = local_version {
                current.local_version = version;
            }
            current.stop = stop::status(settings.root_dir());
            current.is_syncing |= current.stop.is_some();
            return current;
        }
        let mut current = summary(&cloud_connections::list(settings), &[], local_version.unwrap_or_default());
        current.stop = stop::status(settings.root_dir());
        current.is_syncing |= current.stop.is_some();
        return current;
    }
    SyncPopoverSummary {
        local_version: local_version.unwrap_or_default(),
        ..Default::default()
    }
}

impl SettingsWindowView {
    // Transfers built from the provider card must still match the saved login.
    // Capture its revision before network I/O, never from the completion callback.
    pub(super) fn checked_webdav_transfer(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Result<Option<(String, SyncProviderCredentials)>, ()> {
        let p = &mut self.state.sync_providers[index];
        if p.id != "webdav" {
            return Ok(None);
        }
        let checked = self.settings_runtime.as_ref()
            .and_then(|settings| cloud_connections::list(settings).remove(&p.id))
            .and_then(|connection| {
                let slot = connection.credential_slot;
                let saved = self.vault_runtime.as_ref()?
                    .cloud_credentials::<SyncProviderCredentials>(&slot).ok()??;
                let c = &p.creds;
                (saved.webdav_url == c.webdav_url
                    && saved.webdav_username == c.webdav_username
                    && saved.webdav_auth == c.webdav_auth
                    && saved.webdav_resource_id() == c.webdav_resource_id()
                    && saved.webdav_allow_insecure == c.webdav_allow_insecure
                    && saved.webdav_password == c.webdav_password
                    && saved.webdav_token == c.webdav_token)
                    .then_some((slot, saved))
            });
        if checked.is_none() {
            let message = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.connectionChanged").to_owned();
            p.last_error = Some(message.clone());
            self.state.sync_last_status = message;
            cx.notify();
            return Err(());
        }
        Ok(checked)
    }

    pub(super) fn remember_provider(&mut self, index: usize, version: Option<u64>) {
        self.remember_checked_provider(index, version, None);
    }

    pub(super) fn remember_checked_provider(
        &mut self,
        index: usize,
        version: Option<u64>,
        checked: Option<(String, SyncProviderCredentials)>,
    ) {
        let Some(p) = self.state.sync_providers.get_mut(index) else {
            return;
        };
        let (Some(settings), Some(vault)) =
            (self.settings_runtime.as_mut(), self.vault_runtime.as_ref())
        else {
            return;
        };
        let display = Connection {
            credential_slot: Default::default(),
            name: p.name.clone(),
            account: p.account.clone(),
            last_version: version,
            last_sync_ms: version.map(|_| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64
            }),
        };
        let (slot, creds) = match &checked {
            Some((slot, creds)) => (Some(slot.as_str()), creds),
            None => (None, &p.creds),
        };
        if let Err(error) = cloud_connections::save_connection(settings, vault, &p.id, creds, display, slot) {
            let reason = super::sync_feedback::save_error(&error);
            p.last_error = Some(reason.into());
            self.state.sync_last_status = reason.into();
        }
    }
    pub(super) fn disconnect_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(p) = self.state.sync_providers.get_mut(index) else {
            return;
        };
        if p.busy {
            return;
        }
        let (Some(settings), Some(vault)) =
            (self.settings_runtime.as_mut(), self.vault_runtime.as_ref())
        else {
            return;
        };
        if p.is_plugin() {
            self.disconnect_sync_plugin(index, cx);
            return;
        }
        match cloud_connections::disconnect(settings, vault, &p.id) {
            Ok(()) => {
                if self.state.sync_blocked_provider_idx == Some(index) {
                    self.state.sync_blocked_finding = None;
                    self.state.sync_blocked_provider_idx = None;
                    self.state.sync_manual_review = None;
                }
                *p = SettingsState::default().sync_providers.remove(index);
                crate::ui_bridge::UiInputRegistry::remove_prefix(self.input_owner,
                    &format!("settings.sync.{}.", p.id),
                    cx,
                );
                super::sync_disconnect::completed(&p.name, cx);
                self.state.sync_last_status = format!("{} · {}",crate::chrome::i18n::Messages::current(cx).text("cloudSync.provider.disconnect.toastTitle"), p.name);
            }
            Err(error) => {
                p.last_error = Some(error.to_string());
                self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error.to_string(), crate::chrome::i18n::Messages::current(cx));
            }
        }
        self.publish_sync_overview(cx);
        cx.notify();
    }
    pub(super) fn publish_sync_overview(&self, cx: &mut Context<Self>) {
        let Some(settings) = &self.settings_runtime else {
            return;
        };
        let version = self
            .sync_runtime
            .try_lock()
            .ok()
            .map(|rt| rt.state().local_version)
            .or_else(|| {
                cx.try_global::<LiveSyncStatus>()
                    .and_then(|s| s.0.get(settings.root_dir()))
                    .map(|s| s.local_version)
            })
            .unwrap_or_default();
        let status = summary(
            &cloud_connections::list(settings),
            &self.state.sync_providers,
            version,
        );
        publish_status(settings, status, true, cx);
    }
}

pub(crate) fn manual_from_toolbar(handle: crate::gpui::AnyWindowHandle, cx: &mut App) -> bool {
    handle
        .update(cx, |root, _, cx| {
            let Ok(root) = root.downcast::<gpui_kit::base::Root>() else {
                return false;
            };
            let Ok(view) = root
                .read(cx)
                .view()
                .clone()
                .downcast::<SettingsWindowView>()
            else {
                return false;
            };
            view.update(cx, |view, cx| {
                if view.sync_credentials().is_none() {
                    return false;
                }
                view.start_manual_sync(cx)
            })
        })
        .unwrap_or(false)
}

impl SettingsWindowView {
    pub(super) fn stop_sync_status(&self) -> Option<bool> {
        self.settings_runtime.as_ref().and_then(|settings| stop::status(settings.root_dir()))
    }
    pub(super) fn request_stop_sync(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(settings) = &self.settings_runtime else { return false; };
        if !request_stop(settings, cx) { return false; }
        cx.notify();
        true
    }

    pub(super) fn start_manual_sync(&mut self, cx: &mut Context<Self>) -> bool {
        if self.stop_sync_status().is_some() { return true; }
        if self.sync_runtime.try_lock().is_ok_and(|rt| rt.gist_restore_pending) {
            self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.historyPause").into();
            cx.notify();
            return false;
        }
        if self.state.sync_manual_review.as_ref().is_some_and(|r| r.conflict.is_some()) {
            return false;
        }
        if self.migration.initialized { self.manual_replica_sync(cx);return true; }
        let connected: std::collections::VecDeque<_> = self.state.sync_providers.iter()
            .enumerate().filter_map(|(idx,p)| p.connected.then_some(idx))
            .collect();
        if connected.is_empty() {
            self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("sync.autoSync.noProvider").into();
            cx.notify();
            return false;
        }
        self.run_manual_queue(connected, ManualChoice::Sync, None, cx);
        true
    }

    pub(super) fn sync_one_provider(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.state.sync_manual_review.is_some() || self.state.sync_blocked_finding.is_some()
            || !self.state.sync_providers.get(idx).is_some_and(|p| p.connected) { return; }
        self.run_manual_queue([idx].into(), ManualChoice::Sync, None, cx);
    }

    pub(super) fn retry_manual(&mut self, choice: ManualChoice, cx: &mut Context<Self>) {
        let Some(review) = &self.state.sync_manual_review else { return };
        self.run_manual_queue([review.provider_idx].into(), choice, None, cx);
    }

    fn run_manual_queue(
        &mut self,
        mut queue: std::collections::VecDeque<usize>,
        choice: ManualChoice,
        lease: Option<stop::Lease>,
        cx: &mut Context<Self>,
    ) {
        if lease.as_ref().is_some_and(|run| run.next_unit().is_err()) { return; }
        let Some(idx) = queue.pop_front() else { return };
        if self.state.sync_providers.iter().any(|p| p.busy) {
            return;
        }
        let Ok(mut gate) = self.sync_runtime.try_lock() else { return };
        let generation = gate.security_generation();
        let reviewing_restore = gate.gist_restore_pending;
        if reviewing_restore {
            gate.resolved_restore_slot = None;
            queue.clear();
        }
        drop(gate);
        let Some((key, password)) = self.sync_credentials() else {
            self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.unlock.empty").into();
            cx.notify();
            return;
        };
        let (Some(vault), Some(settings)) =
            (self.vault_runtime.as_ref(), self.settings_runtime.as_ref())
        else {
            return;
        };
        let p = &mut self.state.sync_providers[idx];
        let connection = cloud_connections::list(settings).remove(&p.id);
        let retry = !matches!(choice, ManualChoice::Sync);
        if retry && !self.state.sync_manual_review.as_ref().is_some_and(|r| {
            r.provider_idx == idx && connection.as_ref().is_some_and(|c| c.credential_slot == r.credential_slot)
        }) {
            self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.connectionChanged").into();
            self.state.sync_manual_review = None;
            self.state.sync_blocked_finding = None;
            self.state.sync_blocked_provider_idx = None;
            cx.notify();
            return;
        }
        let Some(connection) = connection else {
            return;
        };
        // A failed test of edited settings must never replace the last verified credentials.
        let prepare = (|| {
            let creds = vault
                .cloud_credentials::<SyncProviderCredentials>(&connection.credential_slot)?
                .ok_or_else(|| {
                    netcatty_domain::DomainError::Storage("Saved credentials are missing".into())
                })?;
            let config = p.config(&creds)
                .map_err(netcatty_domain::DomainError::Validation)?;
            Ok::<_, netcatty_domain::DomainError>((creds, config, vault.cloud_payload_with_chats(self.state.sync_chat_history)?))
        })();
        let (mut creds, config, payload) = match prepare {
            Ok(v) => v,
            Err(error) => {
                p.last_error = Some(error.to_string());
                self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error.to_string(), crate::chrome::i18n::Messages::current(cx));
                self.publish_sync_overview(cx);
                cx.notify();
                return;
            }
        };
        if self.migration.initialized && !retry {
            // Replica completion persists this row, so it must match the verified
            // configuration above instead of an untested edit in the form.
            p.creds = creds;
            self.single_replica_sync(idx, config, self.state.sync_strategy, cx);
            return;
        }
        // Explicit conflict/recovery confirmation remains noninterruptible.
        let lease = if retry || reviewing_restore {
            if stop::status(settings.root_dir()).is_some() { return; }
            None
        } else if let Some(lease) = lease {
            Some(lease)
        } else {
            let Some(lease) = stop::Lease::acquire(settings.root_dir()) else { return; };
            Some(lease)
        };
        let job_lease = lease.clone();
        p.busy = true;
        p.last_error = None;
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("sync.syncing").into();
        let runtime = self.sync_runtime.clone();
        let include_chats = self.state.sync_chat_history;
        let target = creds.clone();
        let review_target = reviewing_restore.then(|| (
            settings.root_dir().to_owned(), p.id.clone(), connection.credential_slot.clone(),
        ));
        self.publish_sync_overview(cx);
        cx.notify();
        let job = crate::tokio_bridge::TokioRuntime::spawn(cx, async move {
            let provider = super::SyncRuntime::build_provider(&config)?;
            let mut rt = runtime.lock_owned().await;
            rt.assert_security_generation(generation)?;
            if let Some((root, id, slot)) = review_target {
                let fresh = SettingsRuntime::open_in_dir(root)?;
                if cloud_connections::list(&fresh).get(&id).is_none_or(|row| row.credential_slot != slot) {
                    return Err(netcatty_domain::DomainError::SyncBlocked("Connection changed. Review again.".into()));
                }
            }
            rt.include_chat_history = include_chats;
            let result = stop::scope(job_lease, rt.manual_provider_with_choice(
                provider, &payload, &password, &key, (connection.last_version, &target), choice,
            )).await;
            Ok::<_, netcatty_domain::DomainError>((payload, result, rt, key))
        });
        // Keep the operation alive through a Settings window close so a successful upload
        // cannot lose its new resource id or skip applying a verified merge.
        let owner = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = job
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            owner.update(cx, |view, cx| {
                let mut paused = false;
                let requested = lease.as_ref().is_some_and(stop::Lease::requested);
                let mut stopped = false;
                let result = result.and_then(|(before, synced, mut rt, key)| {
                    rt.assert_security_generation(generation).map_err(|e| e.to_string())?;
                    if matches!(&synced, Err(netcatty_domain::DomainError::SyncStopped)) {
                        stopped = true;
                        rt.schedule.stopped(std::time::Instant::now());
                        return Err(netcatty_domain::DomainError::SyncStopped.to_string());
                    }
                    if reviewing_restore {
                        let settings = view.settings_runtime.as_ref().ok_or("Settings unavailable")?;
                        let fresh = SettingsRuntime::open_in_dir(settings.root_dir().into()).map_err(|e| e.to_string())?;
                        if cloud_connections::list(&fresh).get(&view.state.sync_providers[idx].id)
                            .is_none_or(|row| row.credential_slot != connection.credential_slot) {
                            return Err(crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.connectionChanged").into());
                        }
                    }
                    let conflict = rt.state().pending_conflict.clone();
                    let blocked = rt.state().last_blocked_finding.clone();
                    let decrypt_error = conflict.as_ref().filter(|info| info.change_summary.is_none()).map(|_| {
                        crate::chrome::i18n::Messages::current(cx)
                            .text("cloudSync.conflict.decryptFailed")
                            .to_owned()
                    });
                    if conflict.is_some() || blocked.is_some() {
                        paused = true;
                        view.state.sync_blocked_provider_idx = blocked.as_ref().map(|_| idx);
                        view.state.sync_blocked_finding = blocked;
                        view.state.sync_manual_review = Some(ManualReview {
                            provider_idx: idx,
                            credential_slot: connection.credential_slot.clone(),
                            snapshot: rt.review_snapshot.clone().ok_or("Sync again to review the snapshot.")?,
                            conflict,
                            error: decrypt_error.clone(),
                        });
                    }
                    let synced = synced.map_err(|e| decrypt_error.unwrap_or_else(|| e.to_string()))?;
                    paused |= rt.recovering_vault();
                    let applied = synced.apply(&mut rt, &key, &creds, |payload| {
                        let vault = view.vault_runtime.as_mut().ok_or_else(|| {
                            netcatty_domain::DomainError::Storage("The local vault is unavailable.".into())
                        })?;
                        vault.apply_manual_merge(&before, payload, include_chats)?;
                        cx.set_global(VaultSyncApplied(vault.root_dir().into()));
                        Ok(())
                    }).map_err(|error| error.to_string())?;
                    Ok(applied)
                });
                let p = &mut view.state.sync_providers[idx];
                p.busy = false;
                match result {
                    Ok((version, resource)) => {
                        if view.state.sync_manual_review.as_ref().is_some_and(|r| r.provider_idx == idx) {
                            view.state.sync_manual_review = None;
                            view.state.sync_blocked_finding = None;
                            view.state.sync_blocked_provider_idx = None;
                        }
                        view.state.sync_remote_version = version;
                        if let Ok(rt) = view.sync_runtime.try_lock() {
                            view.state.sync_local_version = rt.state().local_version;
                            view.state.sync_local_updated_at_ms = rt.state().local_updated_at_ms;
                            view.state.sync_remote_updated_at_ms = rt.state().remote_updated_at_ms;
                        }
                        if let Some(resource) = resource {
                            if p.id == "github" {
                                creds.github_gist_id = resource;
                            } else if p.id == "google" {
                                creds.google_file_id = resource;
                            }
                        }
                        p.creds = creds;
                        let labels = crate::chrome::i18n::Messages::current(cx);
                        let name = super::sync_feedback::name(&p.id, &p.name, labels);
                        view.state.sync_last_status = format!("{} · v{version}",
                            labels.format("cloudSync.sync.success", &[("provider", &name)]));
                        if reviewing_restore || p.id == "webdav" {
                            let id = p.id.clone();
                            let checked = (connection.credential_slot, p.creds.clone());
                            view.remember_checked_provider(idx, Some(version), Some(checked));
                            if reviewing_restore && retry && view.state.sync_providers[idx].last_error.is_none() {
                                if let Some(mut rt) = view.sync_runtime.try_lock().ok().filter(|rt|
                                    rt.security_generation() == generation && rt.gist_restore_pending) {
                                    rt.resolved_restore_slot = view.settings_runtime.as_ref()
                                        .and_then(|s| cloud_connections::list(s).remove(&id))
                                        .map(|row| row.credential_slot);
                                }
                            }
                        } else {
                            view.remember_provider(idx, Some(version));
                        }
                        if requested {
                            view.state.sync_last_status = labels.text("sync.stopped").into();
                            if let Ok(mut rt) = view.sync_runtime.try_lock() { rt.schedule.stopped(std::time::Instant::now()); }
                        } else if queue.is_empty()
                            && !view.state.sync_providers.iter().any(|p| p.connected && p.last_error.is_some())
                        {
                            if let Some(settings) = &view.settings_runtime {
                                set_pending(settings, false, cx);
                            }
                            if let Ok(mut rt) = view.sync_runtime.try_lock() {
                                rt.schedule.manual_success(std::time::Instant::now());
                            }
                        }
                    }
                    Err(_) if stopped => {
                        view.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("sync.stopped").into();
                    }
                    Err(error) => {
                        if let Some(review) = view.state.sync_manual_review.as_mut().filter(|_| retry) {
                            review.error = Some(error.clone());
                        }
                        p.last_error = Some(error.clone());
                        view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error, crate::chrome::i18n::Messages::current(cx));
                    }
                }
                let more = !paused && !stopped && !requested && !queue.is_empty();
                if more {
                    view.publish_sync_overview(cx);
                    cx.notify();
                    view.run_manual_queue(queue, ManualChoice::Sync, lease, cx);
                } else {
                    drop(lease);
                    view.publish_sync_overview(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

pub(crate) fn publish_profile(
    settings: &SettingsRuntime,
    version: u64,
    busy: bool,
    error: Option<String>,
    failed: &[&str],
    cx: &mut App,
) {
    let mut saved = cloud_connections::list(settings);
    if !failed.is_empty() {
        saved.retain(|id, _| failed.contains(&id.as_str()));
    }
    let mut current = summary(&saved, &[], version);
    if failed.len() > 1 {
        current.provider_id = None;
        current.provider_name = Some(saved.values().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "));
        current.account_label = None;
        current.remote_version = None;
    }
    current.is_syncing=busy;
    current.error_message=error;
    let preserve_pending = busy || current.error_message.is_some() || !failed.is_empty();
    publish_status(settings, current, preserve_pending, cx);
}

// The debounced hash check runs in the main window. Repainting account
// details or starting a transfer is not an acknowledgement of local edits.
fn publish_status(
    settings: &SettingsRuntime,
    mut current: SyncPopoverSummary,
    preserve_pending: bool,
    cx: &mut App,
) {
    let statuses = &mut cx.default_global::<LiveSyncStatus>().0;
    current.pending_edits = preserve_pending
        && current.provider_name.is_some()
        && statuses.get(settings.root_dir()).is_some_and(|s| s.pending_edits);
    statuses.insert(settings.root_dir().into(), current);
}

pub(crate) fn request_stop(settings: &SettingsRuntime, cx: &mut App) -> bool {
    if !stop::request(settings.root_dir()) { return false; }
    let status = header(Some(settings), None, cx);
    publish_status(settings, status, true, cx);
    cx.refresh_windows();
    true
}

pub(crate) fn publish_idle_preserving_pending(settings: &SettingsRuntime, version: u64,
    checked: BTreeMap<String, Option<String>>, cx: &mut App) {
    publish_status(settings, summary(&cloud_connections::list(settings), &[], version), true, cx);
    if !checked.is_empty() { cx.set_global(MirrorsChecked(settings.root_dir().into(), checked)); }
}

pub(crate) fn set_pending(settings:&SettingsRuntime,pending:bool,cx:&mut App){
    let mut entry=header(Some(settings),None,cx);
    if entry.pending_edits==pending{return;}
    entry.pending_edits=pending;
    cx.default_global::<LiveSyncStatus>().0.insert(settings.root_dir().into(),entry);
}
