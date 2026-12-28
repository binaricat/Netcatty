use super::*;

impl NetcattyShell {
    #[cfg(any(
        all(target_os = "macos", not(all(test, feature = "ui-tests"))),
        all(any(windows, target_os = "linux"), not(feature = "ui-tests"))
    ))]
    pub(crate) fn finish_upgrade(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault_runtime.is_none() || self.settings_runtime.is_none() {
            crate::upgrade_failed();
        }
        // For a proven standalone native successor, read and decrypt the
        // existing portable vault and AI/provider preferences without exporting
        // or transmitting them. Ordinary startup alone tolerates unavailable
        // deferred credentials; a health commit must not silently accept that.
        #[cfg(all(target_os = "macos", not(feature = "ui-tests")))]
        if self.vault_runtime.as_ref().is_some_and(|vault| !vault.shares_desktop()) {
            let verified = crate::upgrade_macos::native_successor().unwrap_or(false);
            if !verified || self.vault_runtime.as_ref().unwrap().cloud_payload().is_err() {
                eprintln!("Native successor credential validation failed; preserve the protected generation.");
                crate::upgrade_failed();
            }
        }
        crate::upgrade_startup::commit_or_exit(
            #[cfg(target_os = "macos")]
            crate::upgrade_macos::commit_healthy,
            #[cfg(any(windows, target_os = "linux"))]
            || netcatty_domain::FileVaultStore::default_isolated()
                .and_then(|store| store.confirm_desktop_import()).map_err(|e| e.to_string()),
            crate::upgrade_failed,
        );
        #[cfg(feature = "ui-tests")]
        crate::upgrade_startup::probe::event("committed");
        self.start_window_services(window, cx);
        self.start_saved_forwards(cx);
        if !self.restored_workspaces.is_empty()
            || self.tabs.iter().any(|t| t.kind == WorkTabKind::Local)
        {
            self.mount_restored_terminals(cx);
        }
    }

    pub(super) fn start_window_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        if crate::upgrade_startup::probe::event("services") {
            self.start_update_observer(cx);
            return;
        }
        let primary = self.window_role == ShellWindowRole::Primary;
        self.sidepanel_controller = LiveSidePanelController::for_profile(
            self.trusted_host_keys.clone(),
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
        )
        .ok()
        .map(Arc::new);
        if let Some(provider) = self.sidepanel_controller.clone() {
            if primary {
                Self::listen_for_plugin_requests(
                    provider.plugin_host_service().plugin_requests(),
                    window,
                    cx,
                );
                plugin_application_menu::install(window, cx);
                crate::runtime::plugin_host_views::install(
                    window.window_handle().window_id(),
                    provider.clone(),
                    self.settings_runtime.as_ref(),
                    cx,
                );
            }
            let catalog = TokioRuntime::spawn(cx, async move { provider.list_plugins().await });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(entries)) = catalog.await {
                    let _ = this.update(cx, |shell, cx| {
                        shell
                            .appearance
                            .update(cx, |store, cx| store.set_plugin_theme_catalog(&entries, cx))
                    });
                }
            })
            .detach();
        }
        if !primary {
            return;
        }
        self.restore_sync_session(cx);
        let mcp = netcatty_transport::external_mcp_loopback::shared();
        if let Some(settings) = &mut self.settings_runtime {
            if let Err(error) = settings.restore_external_mcp(|current| {
                current.start_external_mcp(&TokioRuntime::handle(cx))
            }) {
                toast_error(error, Some("External MCP".into()));
            }
        } else {
            mcp.invalidate_privacy();
            mcp.stop();
        }
        self.quick_controls.external_mcp_enabled = mcp.is_running();
        if !cfg!(test) && std::env::var_os("NETCATTY_UI_TEST_PROFILE").is_none() {
            self.start_update_observer(cx);
        }
    }

    fn start_update_observer(&mut self, cx: &mut Context<Self>) {
        self._subscriptions.push(cx.observe_global::<AutoUpdatePreferenceChanged>(|shell, cx| {
            shell.schedule_startup_update_check(cx);
        }));
        self.schedule_startup_update_check(cx);
    }
}

#[cfg(all(test, target_os = "linux", feature = "ui-tests"))]
#[path = "health_gate_tests.rs"]
mod health_gate_tests;
