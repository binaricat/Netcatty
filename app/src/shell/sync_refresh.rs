use super::*;
use crate::chrome::vault::HostListPreferences;
use netcatty_domain::models::AppSettings;

impl NetcattyShell {
    pub(super) fn publish_tab_drag_area(settings: Option<&AppSettings>, cx: &mut App) {
        use crate::chrome::top_tabs::RemoveDragArea;
        let remove = settings
            .and_then(|s| s.extras.get("appearancePrefs"))
            .and_then(|prefs| prefs.get("removeTopTabsDragArea"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if cx.try_global::<RemoveDragArea>().is_none_or(|current| current.0 != remove) {
            cx.set_global(RemoveDragArea(remove));
        }
    }

    pub(super) fn publish_host_navigation(settings: Option<&AppSettings>, cx: &mut App) {
        // Publish one coherent snapshot. Each notification resets Vault keyboard focus.
        let next = HostListPreferences {
            recent: settings.is_none_or(|s| s.show_recent_hosts),
            only_ungrouped: settings.is_some_and(|s| s.show_only_ungrouped_hosts_in_root),
            select_before_connect: settings.is_some_and(|s| s.host_click_behavior == "select"),
            show_sftp_tab: settings.is_none_or(|s| s.show_sftp_tab),
            shell_only_tab_numbers: settings.is_some_and(|s| s.shell_only_tab_number_shortcuts),
            show_host_tree_sidebar: settings.is_none_or(|s| s.show_host_tree_sidebar),
        };
        if cx.try_global::<HostListPreferences>() != Some(&next) {
            cx.set_global(next);
            cx.refresh_windows();
        }
    }

    pub(super) fn apply_file_and_navigation_settings(&mut self, settings: &AppSettings, cx: &mut App) {
        Self::publish_host_navigation(Some(settings), cx);
        Self::publish_tab_drag_area(Some(settings), cx);
        self.sftp_controller.set_transfer_concurrency(usize::from(settings.folder_transfer_concurrency()));
        self.show_sftp_tab = settings.show_sftp_tab;
        if !self.show_sftp_tab && self.active_tab_id == SFTP_TAB_ID {
            self.set_active_tab_id(VAULT_TAB_ID.to_owned());
        }
        self.editor_state.word_wrap = settings.editor_word_wrap;
        // Existing panes keep their per-tab view and hidden-file overrides.
        self.sftp_state.default_show_hidden = settings.sftp_show_hidden_files;
        self.sftp_state.display.default_tree = settings.sftp_default_view_mode == "tree";
    }

    /// Refresh records only. An open editor, current search, and selection belong to this window.
    pub(super) fn reload_after_cloud_merge(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        if vault.root_dir()
            != cx
                .global::<crate::chrome::settings::sync_overview::VaultSyncApplied>()
                .0
        {
            return;
        }
        let latest = match vault.reopen() {
            Ok(v) => v,
            Err(error) => {
                toast_error(error.to_string(), None);
                return;
            }
        };
        let rows = latest.to_ui_subpages();
        if self.vault_subpages.keychain.refresh_from_snapshot(rows.keychain, vault.payload(), latest.payload()) {
            crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
        }
        if let Ok(settings) = SettingsRuntime::open_in_dir(latest.root_dir().into()) {
            if self
                .settings_runtime
                .as_ref()
                .is_none_or(|sr| sr.settings() != settings.settings())
            {
                netcatty_transport::http_proxy::set_global_http_proxy(
                    crate::chrome::settings::saved_http_proxy(settings.settings()),
                );
                crate::chrome::settings::hydrate_appearance_from_runtime(
                    &self.appearance,
                    &settings,
                    cx,
                );
                cx.set_global(netcatty_terminal::autocomplete::Preferences::from(
                    &settings.settings().terminal_settings,
                ));
                cx.set_global(netcatty_terminal::SelectionAiAction(
                    settings.settings().ai.show_terminal_selection_action,
                ));
            }
            self.apply_file_and_navigation_settings(settings.settings(), cx);
            // Connection versions and credential slots live outside AppSettings.
            self.settings_runtime = Some(settings);
        }
        let mut groups = latest.to_ui_host_groups();
        self.ungrouped_hosts = groups
            .iter()
            .find(|g| g.path.is_empty())
            .map(|g| g.hosts.clone())
            .unwrap_or_default();
        groups.retain(|g| !g.path.is_empty());
        self.groups = groups;
        self.trusted_host_keys.load(&latest.payload().known_hosts);
        let current = &mut self.vault_subpages;
        current.known_hosts.ssh_hosts = rows.known_hosts.ssh_hosts;
        current.known_hosts.active_host_ids = rows.known_hosts.active_host_ids;
        current.snippets.items = rows.snippets.items;
        current.snippets.packages = rows.snippets.packages;
        current.proxies.profiles = rows.proxies.profiles;
        current.proxies.available_identities = rows.proxies.available_identities;
        if let Some(settings) = self.settings_runtime.as_ref() {
            let default_proxy = settings
                .settings()
                .default_proxy_profile_id
                .as_deref()
                .filter(|id| !id.is_empty());
            for profile in &mut current.proxies.profiles {
                profile.is_global_default = default_proxy.is_some_and(|id| id == profile.id);
            }
        }
        current.notes.notes = rows.notes.notes;
        current.notes.groups = rows.notes.groups;
        let stale_forward_ids = stale_port_forward_rule_ids(
            &current.port_forwarding.rules,
            &rows.port_forwarding.rules,
        );
        let service = &self.saved_forwards.read(cx).service;
        for rule in &latest.payload().port_forwarding_rules {
            service.set_auto_reconnect(&rule.id, rule.auto_reconnect.unwrap_or(rule.auto_start.unwrap_or(false)));
        }
        current.port_forwarding.rules = rows.port_forwarding.rules;
        current.port_forwarding.rule_auto_reconnect = rows.port_forwarding.rule_auto_reconnect;
        self.sftp_state.load_host_bookmarks(&latest.payload().hosts);
        if let Some(settings) = self.settings_runtime.as_ref() {
            self.sftp_state
                .sync_global_bookmarks_from_domain(&settings.settings().sftp_global_bookmarks);
        }
        if let Some(dialog) = &self.workspace_add_dialog {
            dialog.picker.update(cx, |picker, cx| picker.refresh_hosts(&latest.payload().hosts, cx));
        }
        self.reconcile_ai_sessions_after_cloud_merge(&latest, cx);
        self.vault_runtime = Some(latest);
        self.notify_proxy_choices(cx);
        if !stale_forward_ids.is_empty() {
            self.saved_forwards
                .update(cx, |runtime, cx| runtime.stop_batch(stale_forward_ids, cx))
                .detach();
        }
        self.refresh_forward_hosts();
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
        self.publish_default_terminal_config(cx);
        self.refresh_all_terminal_configs(cx);
        self.refresh_editor_sessions(cx);
        self.sync_theme_panel(cx);
        cx.notify();
    }

    /// Protect an actively-streaming AI turn during incoming cloud merge (`portable-012`,
    /// `application/syncPayload.ts:1314-1368`): never clobber in-flight streaming messages,
    /// and clear stale idle external-agent session bindings when cloud history replaces them.
    pub(crate) fn reconcile_ai_sessions_after_cloud_merge(
        &mut self,
        latest: &VaultRuntime,
        cx: &mut Context<Self>,
    ) {
        if self.side_panel_state.ai.is_streaming() {
            self.side_panel_state.ai.status_notice = Some(
                "Cloud sync updated saved chat history; active turn kept in progress.".into(),
            );
            return;
        }
        let synced_ids: std::collections::HashSet<&str> = latest
            .payload()
            .ai_sessions
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter_map(|row| row.get("id").and_then(serde_json::Value::as_str))
            .collect();
        if synced_ids.is_empty() {
            return;
        }
        // Refresh cached session summaries and reset active session pointer if it was deleted/replaced.
        let active_id = self.side_panel_state.ai.active_session_id.clone();
        if !active_id.is_empty() && !synced_ids.contains(active_id.as_str()) {
            self.side_panel_state.ai.active_session_id.clear();
            self.side_panel_state.ai.messages.clear();
        }
        cx.notify();
    }

    /// Snapshot pending External MCP approvals for the detached Settings window (`settings-007`).
    pub(crate) fn pending_external_mcp_approvals_snapshot(
        &self,
    ) -> Vec<crate::chrome::overlays::PendingExternalMcpApproval> {
        self.pending_external_mcp_approvals.clone()
    }

    /// Resolve a pending External MCP approval triggered from the detached Settings window (`settings-007`).
    pub(crate) fn handle_external_mcp_approval_action(
        &mut self,
        action: crate::chrome::overlays::OverlayAction,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::overlays::{ExternalMcpApprovalDecision, OverlayAction};
        match action {
            OverlayAction::ExternalMcpApproveOnce(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let _ = item.respond.try_send(ExternalMcpApprovalDecision::ApproveOnce);
                    cx.notify();
                }
            }
            OverlayAction::ExternalMcpAlwaysAllow(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let decision = if item.requires_fresh_approval {
                        ExternalMcpApprovalDecision::ApproveOnce
                    } else {
                        ExternalMcpApprovalDecision::AlwaysAllow
                    };
                    let _ = item.respond.try_send(decision);
                    cx.notify();
                }
            }
            OverlayAction::ExternalMcpDeny(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let _ = item.respond.try_send(ExternalMcpApprovalDecision::Deny);
                    cx.notify();
                }
            }
            _ => {}
        }
    }
}

/// Return the IDs of previously configured port-forwarding rules that were deleted
/// or had connection-defining fields changed by a vault sync / reload (`PF-01`).
pub(crate) fn stale_port_forward_rule_ids(
    previous: &[crate::chrome::vault::port_forwarding::PortForwardRuleItem],
    next: &[crate::chrome::vault::port_forwarding::PortForwardRuleItem],
) -> Vec<String> {
    previous
        .iter()
        .filter(|old| {
            match next.iter().find(|candidate| candidate.id == old.id) {
                None => true,
                Some(updated) => {
                    updated.host_id != old.host_id
                        || updated.rule_type != old.rule_type
                        || updated.bind_addr != old.bind_addr
                        || updated.local_port != old.local_port
                        || updated.remote_target != old.remote_target
                }
            }
        })
        .map(|old| old.id.clone())
        .collect()
}

impl NetcattyShell {
    /// The toolbar owns the request when there is no open settings window.
    pub(super) fn sync_from_main_window(&mut self, cx: &mut Context<Self>) -> bool {
        use crate::chrome::settings::sync_overview::{VaultSyncApplied, publish_checked, publish_profile, publish_idle_preserving_pending};
        use crate::runtime::sync_runtime::stop;
        let Some(settings) = self.settings_runtime.as_ref() else {
            return false;
        };
        let Some(local) = self.vault_runtime.as_ref() else {
            return false;
        };
        if self.app_locked {
            return false;
        }
        let root = settings.root_dir().to_owned();
        let runtime = self.sync_runtime.clone();
        let Ok(lock) = runtime.try_lock() else {
            return true;
        };
        if lock.unlocked_credentials().is_none() {
            return false;
        }
        let version = lock.state().local_version;
        drop(lock);
        let mut settings = match SettingsRuntime::open_in_dir(root.clone()) {
            Ok(settings) => settings,
            Err(error) => {
                toast_error(error.to_string(), None);
                return true;
            }
        };
        if crate::runtime::cloud_connections::list(&settings).is_empty() {
            return false;
        }
        let mut vault = match local.reopen() {
            Ok(vault) => vault,
            Err(error) => {
                toast_error(error.to_string(), None);
                return true;
            }
        };
        if crate::chrome::settings::sync_overview::header(Some(&settings), None, cx).is_syncing {
            return true;
        }
        let Some(lease) = stop::Lease::acquire(settings.root_dir()) else { return true; };
        let job_lease = lease.clone();
        publish_profile(&settings, version, true, None, &[], cx);
        let plugin_host = crate::runtime::cloud_connections::plugin::for_profile(settings.root_dir(), cx);
        let job = TokioRuntime::spawn(cx, async move {
            let mut sync = runtime.lock().await;
            sync.plugin_host = plugin_host;
            let mut progress = crate::runtime::sync_runtime::ProfileProgress::default();
            let result = stop::scope(Some(job_lease.clone()), sync.sync_profile(&mut vault, &mut settings, &mut progress, None)).await;
            if matches!(result, Err(netcatty_domain::DomainError::SyncStopped)) || (result.is_ok() && job_lease.requested()) {
                sync.schedule.stopped(std::time::Instant::now());
            } else if result.is_ok() {
                sync.schedule.manual_success(std::time::Instant::now());
            }
            (result, sync.state().local_version, settings, progress)
        });
        let owner = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = job.await;
            let requested = lease.requested();
            drop(lease);
            owner.update(cx, |shell, cx| {
                match result {
                    Ok((result, version, settings, progress)) => {
                        if matches!(result, Err(netcatty_domain::DomainError::SyncStopped)) || (result.is_ok() && requested) {
                            publish_idle_preserving_pending(&settings, version, progress.checked, cx);
                            if progress.applied { cx.set_global(VaultSyncApplied(root)); }
                        } else {
                            let error = result.err().map(|err| err.to_string());
                            publish_checked(&settings, version, error, progress.checked, cx);
                            cx.set_global(VaultSyncApplied(root));
                        }
                    }
                    Err(error) => {
                        if let Some(settings) = shell.settings_runtime.as_ref() {
                            publish_profile(settings, version, false, Some(error.to_string()), &[], cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::stale_port_forward_rule_ids;
    use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};

    fn sample_rule(id: &str, local_port: u16, remote: &str) -> PortForwardRuleItem {
        PortForwardRuleItem {
            id: id.into(),
            label: id.into(),
            rule_type: ForwardRuleType::Local,
            host_label: "host-a".into(),
            host_id: Some("h1".into()),
            bind_addr: "127.0.0.1".into(),
            local_port,
            created_at: 0,
            remote_target: Some(remote.into()),
            active: true,
            auto_start: false,
        }
    }

    #[test]
    fn stale_port_forward_rule_ids_detects_deleted_and_modified_rules() {
        let prev = vec![
            sample_rule("keep", 8080, "127.0.0.1:80"),
            sample_rule("deleted", 8081, "127.0.0.1:81"),
            sample_rule("port-changed", 8082, "127.0.0.1:82"),
            sample_rule("target-changed", 8083, "127.0.0.1:83"),
        ];
        let mut keep_renamed = sample_rule("keep", 8080, "127.0.0.1:80");
        keep_renamed.label = "renamed-only".into();
        let next = vec![
            keep_renamed,
            sample_rule("port-changed", 9082, "127.0.0.1:82"),
            sample_rule("target-changed", 8083, "10.0.0.5:83"),
            sample_rule("brand-new", 8084, "127.0.0.1:84"),
        ];
        let stale = stale_port_forward_rule_ids(&prev, &next);
        assert_eq!(stale, vec!["deleted", "port-changed", "target-changed"]);

        // Empty synced list stops all previously configured rules
        let all_stale = stale_port_forward_rule_ids(&prev, &[]);
        assert_eq!(all_stale.len(), 4);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "sync_refresh_tests.rs"]
mod display_tests;
