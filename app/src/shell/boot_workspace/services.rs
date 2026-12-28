use super::*;

impl NetcattyShell {
    #[cfg(any(
        all(target_os = "macos", not(all(test, feature = "ui-tests"))),
        all(any(windows, target_os = "linux"), not(feature = "ui-tests"))
    ))]
    pub(crate) fn finish_upgrade(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault_runtime.is_none() || self.settings_runtime.is_none() { return; }
        #[cfg(not(feature = "ui-tests"))]
        cx.spawn_in(window, async move |owner, cx| {
            loop {
                let result = cx.background_executor().spawn(async {
                    crate::upgrade_startup::commit(
                        #[cfg(target_os = "macos")]
                        crate::upgrade_macos::commit_healthy,
                        #[cfg(any(windows, target_os = "linux"))]
                        || netcatty_domain::FileVaultStore::default_isolated()
                            .and_then(|store| store.confirm_desktop_import()).map_err(|e| e.to_string()),
                    )
                }).await;
                if result.is_ok() {
                    let _ = owner.update_in(cx, |shell, window, cx| shell.start_verified_services(window, cx));
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                if owner.upgrade().is_none() { break; }
            }
        }).detach();
        #[cfg(feature = "ui-tests")]
        {
            crate::upgrade_startup::commit_or_exit(crate::upgrade_macos::commit_healthy, crate::upgrade_failed);
            crate::upgrade_startup::probe::event("committed");
            self.start_verified_services(window, cx);
        }
    }

    fn start_verified_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        #[cfg(all(any(windows, target_os = "linux"), not(feature = "ui-tests")))]
        if let Some(root) = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned())
            .filter(|root| netcatty_domain::FileVaultStore::desktop_import_incomplete(root))
        {
            cx.spawn(async move |owner, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(10)).await;
                    match owner.update(cx, |shell, _| shell.app_locked) {
                        Err(_) => break,
                        Ok(true) => continue,
                        Ok(false) => (),
                    }
                    let path = root.clone();
                    let (changed, incomplete) = cx.background_executor().spawn(async move {
                        let stamp = || std::fs::metadata(path.join("vault.json")).and_then(|m| m.modified()).ok();
                        let before = stamp();
                        let result = VaultRuntime::import_desktop_snapshot(|_| false);
                        (result.is_ok() && before != stamp(), netcatty_domain::FileVaultStore::desktop_import_incomplete(&path))
                    }).await;
                    if changed {
                        cx.update(|cx| cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(root.clone())));
                    }
                    if !incomplete { break; }
                }
            }).detach();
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
