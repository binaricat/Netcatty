use super::*;

impl NetcattyShell {
    pub(super) fn keep_loading_tab(&self, window: &Window, cx: &App) -> bool {
        // A slow profile opens an empty Hosts view first. Its default tab is
        // not a selection, but navigation and edits made while waiting win.
        self.active_tab_id != VAULT_TAB_ID
            || self.previous_active_tab.is_some()
            || self.vault_nav_section != VaultNavSection::Hosts
            || self.vault_aside.is_some()
            || self.vault_modal.is_some()
            || self.vault_dropdown.is_some()
            || self.quick_connect.open
            || self.quick_switcher_open
            || self.vault_search_input.focus_handle(cx).is_focused(window)
            || !self.vault_search_input.read(cx).value().is_empty()
    }

    pub(crate) fn attach_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = window.focused(cx);
        let keep_selection = self.keep_loading_tab(window, cx);
        let mut ready = Self::new(self.appearance.clone(), window, cx);
        // Keep the original input entities, including selections, IME composition and
        // subscriptions. Rebuilding from strings would also reset password edits.
        macro_rules! retain {
            ($($field:ident),* $(,)?) => {$(std::mem::swap(&mut self.$field, &mut ready.$field);)*};
        }
        retain!(
            startup_landing, input_subscriptions, focus_handle, vault_list_focus, vault_nav_section,
            vault_search_input, vault_dropdown, vault_modal, new_group_input, new_group_parent,
            vault_aside, host_editor_width, host_editor_scroll, parked_host_editor,
            aside_editing_host_id, aside_editing_group_path, host_form_initial, host_copy_draft,
            aside_protocol, aside_distro, aside_group, plugin_host_draft, aside_icon_picker,
            aside_auth_method, aside_sub_panel, aside_serial_baud, aside_label_input,
            aside_hostname_input, aside_port_input, aside_username_input, aside_password_input,
            aside_domain_input, local_label_input, local_shell_input, local_start_dir_input,
            local_startup_cmd_input, protocol_dialog, import_destination, vault_import_step,
            quick_switcher_input, quick_switcher_open, quick_switcher_previous_focus,
            quick_switcher_selected, quick_switcher_keyboard_nav, quick_switcher_scroll,
            quick_connect, quick_connect_ports, quick_connect_endpoint_input,
            quick_connect_domain_input, quick_connect_username_input, quick_connect_password_input,
        );
        if keep_selection {
            ready.cancel_startup_landing();
            ready.set_active_tab_id(self.active_tab_id.clone());
        }
        *self = ready;
        if !self.app_locked && (keep_selection || self.active_tab_id == VAULT_TAB_ID) {
            if let Some(focus) = focus { window.focus(&focus, cx); }
        }
        cx.notify();
    }

    // Recheck the password against the installed verifier. No unlock token
    // survives the handoff, and a failed check leaves the normal lock active.
    pub(crate) fn resume_lock_password(&mut self, pass: zeroize::Zeroizing<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.app_locked { return; }
        let input = cx.new(|cx| InputState::new(window, cx).masked(true));
        input.update(cx, |field, cx| field.set_value(pass.as_str().to_owned(), window, cx));
        self.submit_lock_password(None, input, window, cx);
    }

    // Recheck installed lock preferences. A disabled or changed system-unlock
    // setting leaves the normal startup lock active.
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn resume_system_unlock(&mut self, cx: &mut Context<Self>) {
        self.refresh_lock_preferences(cx);
        let configured = self
            .settings_runtime
            .as_ref()
            .is_some_and(|settings| settings.is_app_lock_configured());
        if !startup_system_unlock_ready(self.app_locked, configured, self.app_lock_state.system_unlock_enabled) {
            return;
        }
        let snapshot = self.app_lock_runtime.update(cx, |runtime, cx| {
            let snapshot = runtime.unlock(app_lock_runtime::now_epoch_ms());
            cx.notify();
            snapshot
        });
        self.apply_profile_lock(snapshot, cx);
    }

    pub fn new(
        appearance: Entity<AppearanceStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(feature = "ui-tests")]
        if let Some(root) = std::env::var_os("NETCATTY_UI_TEST_PROFILE").map(std::path::PathBuf::from) {
            // The standalone window smoke uses the same shell with disposable storage.
            let vault = VaultRuntime::open_in_dir(root.clone(), true).expect("isolated UI test vault");
            let settings = SettingsRuntime::open_in_dir(root.clone()).expect("isolated UI test settings");
            let mut shell = Self::with_storage(appearance, Some(vault), Some(settings), window, cx);
            #[cfg(target_os = "macos")]
            if std::env::var_os("NETCATTY_UI_TEST_FINDER_DRAG").is_some() {
                let source = root.join("drag-source");
                if source.is_dir() {
                    let dir = source.to_string_lossy().into_owned();
                    shell.set_active_tab_id(SFTP_TAB_ID.into());
                    if let Some(tab) = shell.sftp_state.left.active_tab_mut() { tab.navigate_to(&dir); }
                    shell.refresh_local_sftp_dir(dir, cx);
                }
            }
            #[cfg(target_os = "macos")]
            if std::env::var_os("NETCATTY_UI_TEST_SERIAL_PICKER").is_some() {
                let shell = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = shell.update(cx, |shell, cx| shell.probe_serial_picker(root, cx));
                });
            }
            return shell;
        }
        if netcatty_domain::profile_directory::profile_detached() {
            return Self::with_storage(appearance, None, None, window, cx);
        }
        #[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(feature = "ui-tests")))]
        if cx.has_global::<crate::migration_recovery::Prepared>() {
            if let Some((vault, settings)) = cx.global_mut::<crate::migration_recovery::Prepared>().0.take() {
                return Self::with_storage(appearance, Some(vault), Some(settings), window, cx);
            }
        }
        let settings = SettingsRuntime::open_default();
        let vault = settings.as_ref().ok().map(|_| VaultRuntime::open_default()).transpose();
        let vault_runtime = vault.ok().flatten().map(|mut vault| {
            if !netcatty_domain::FileVaultStore::desktop_import_incomplete(vault.root_dir()) {
                let _ = vault.ensure_app_version_backup(env!("CARGO_PKG_VERSION"));
            }
            vault
        });
        Self::with_storage(appearance, vault_runtime, settings.ok(), window, cx)
    }

    pub(super) fn with_storage(
        appearance: Entity<AppearanceStore>,
        vault_runtime: Option<VaultRuntime>,
        settings_runtime: Option<SettingsRuntime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_window_role(appearance, vault_runtime, settings_runtime, ShellWindowRole::Primary, None, window, cx)
    }

    pub(super) fn with_window_role(
        appearance: Entity<AppearanceStore>,
        vault_runtime: Option<VaultRuntime>,
        settings_runtime: Option<SettingsRuntime>,
        window_role: ShellWindowRole,
        shared_lock: Option<Entity<app_lock_runtime::AppLockRuntime>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input_owner = window.window_handle().window_id();
        // Detached startup installed defaults without a persistence callback.
        // Replace them once, without resetting live preferences in later windows.
        let attaching = settings_runtime.is_some() && cx
            .try_global::<netcatty_terminal::backend::TerminalSearchPreference>()
            .is_some_and(|preference| preference.save.is_none());
        if attaching || !cx.has_global::<crate::app_icon::ActiveIcon>() {
            let saved = settings_runtime.as_ref().and_then(|s| s.settings().extras.get("appearancePrefs"))
                .and_then(|prefs| prefs.get("appIconVariant")).and_then(|v| v.as_str()).unwrap_or("original");
            crate::app_icon::select(crate::app_icon::resolve(saved), cx);
        }
        if let Some(runtime) = &settings_runtime {
            netcatty_transport::http_proxy::set_global_http_proxy(
                crate::chrome::settings::saved_http_proxy(runtime.settings()),
            );
            crate::chrome::settings::apply_ssh_idle_ttl(runtime.settings(), cx);
        }
        let read_visibility = |key: &'static str| {
            let open = settings_runtime.as_ref().and_then(|rt| rt.local_ui(key)).unwrap_or(false);
            let save = settings_runtime.as_ref().map(|rt| {
                let dir = rt.root_dir().to_owned();
                Rc::new(move |open: bool| {
                    let result = SettingsRuntime::open_in_dir(dir.clone())
                        .and_then(|mut rt| rt.update_local_ui(key, |value| *value = open));
                    if let Err(error) = result { toast_error(error.to_string(), None); }
                }) as Rc<dyn Fn(bool)>
            });
            (open, save)
        };
        if attaching || !cx.has_global::<netcatty_terminal::backend::TerminalSearchPreference>() {
            let (open, save) = read_visibility("netcatty_terminal_search_open_v1");
            cx.set_global(netcatty_terminal::backend::TerminalSearchPreference { open, save });
        }
        if attaching || !cx.has_global::<netcatty_terminal::backend::TerminalComposePreference>() {
            let (open, save) = read_visibility("netcatty_terminal_compose_bar_open_v1");
            cx.set_global(netcatty_terminal::backend::TerminalComposePreference { open, save });
        }
        let mut subscriptions = vec![Self::watch_terminal_shortcuts(window, cx)];
        // A tab switch can unmount the focused pane without focusing a new control.
        // GPUI then dispatches to the window root, outside NetcattyShell's capture path.
        subscriptions.push(cx.on_focus_lost(window, |shell, window, cx| {
            let tab = shell.active_tab_id.as_str();
            let page = matches!(tab, VAULT_TAB_ID | SFTP_TAB_ID)
                || tab.starts_with(EDITOR_TAB_ID_PREFIX)
                || shell.log_replays.get(tab).is_some();
            if page && !shell.app_locked
                && window.focus_lost_restore_target(cx).as_ref() == Some(&shell.focus_handle)
            {
                shell.focus_handle.focus(window, cx);
            }
        }));
        subscriptions.push(cx.on_app_quit(|shell, cx| {
            shell.finish_command_history(cx);
            shell.flush_sidebar_note_draft(cx);
            if shell.window_role == ShellWindowRole::Primary {
                global_hotkey::cleanup(cx);
                netcatty_transport::external_mcp_loopback::shared().stop();
            }
            shell.persist_session_tabs(cx);
            shell.is_quitting = true;
            #[cfg(windows)]
            let web_cleanup = shell.host_browsers.shutdown_webviews(cx);
            #[cfg(target_os = "macos")]
            let et = shell.workspace_controller.sessions.et_quit_guard();
            shell.workspace_controller.close_all(cx);
            shell.finish_desktop_logs_on_close();
            #[cfg(target_os = "macos")]
            let cleanup = et.map(|guard| TokioRuntime::handle(cx).spawn(guard));
            let bridge_stop = (shell.window_role == ShellWindowRole::Primary).then(|| {
                TokioRuntime::handle(cx).spawn(
                    netcatty_transport::ssh::channel_bridge::stop_global_ssh_channel_bridge_if_initialized(),
                )
            });
            async move {
                #[cfg(target_os = "macos")]
                if let Some(task) = cleanup { let _ = task.await; }
                if let Some(task) = bridge_stop { let _ = task.await; }
                #[cfg(windows)]
                web_cleanup.await;
            }
        }));
        let owner = cx.entity_id();
        subscriptions.push(cx.on_release(move |shell, cx| {
            shell.finish_command_history(cx);
            shell.finish_desktop_logs_on_close();
            for id in shell.desktop_targets.keys() {
                shell.release_desktop_session(id, cx);
            }
            crate::chrome::side_panel::ai_chat::release_shell(owner, cx);
        }));
        subscriptions.push(watch_desktop_appearance(&appearance, window, cx));
        if window_role == ShellWindowRole::Primary {
            subscriptions.push(cx.observe_window_visibility(window, |this, visibility, _, _| {
                this.sync_activation_fallback = false;
                if visibility.is_visible() {
                    this.request_visible_sync_check();
                }
            }));
        }
        subscriptions.push(cx.observe_window_visibility(window, |this, _, window, cx| {
            crate::chrome::remote_desktop_pane::window_input_changed(window, &this.rdp_vnc_controller, cx);
            cx.notify();
        }));
        subscriptions.push(cx.observe_window_activation(window,|this,window,cx|{
            crate::chrome::remote_desktop_pane::window_input_changed(window, &this.rdp_vnc_controller, cx);
            cx.notify();
            if window.is_window_active(){
                #[cfg(target_os = "macos")]
                tray::focus_main_window(window.window_handle(), cx);
                crate::main_window::recover_if_offscreen(window, cx);
                #[cfg(all(target_os = "linux", not(test)))]
                if let Some(xid) = this.x11_window_id {
                    std::thread::spawn(move || {
                        let _ = crate::main_window::set_x11_urgency_hint(xid, false);
                    });
                }
                this.sync_settings_from_disk(cx);
                if this.sync_activation_fallback {
                    this.request_visible_sync_check();
                }
                this.record_lock_activity(cx);
                this.appearance.update(cx,|s,cx|{s.refresh_high_contrast(cx);s.sync_custom_themes_from_disk(cx);});
            } else {
                this.finish_layout_resize(cx);
                if let Some((ids, multi)) = this.vault_host_viewport.marquee.cancel() {
                    this.handle_vault_action(VaultAction::MarqueeSelection(ids, multi), window, cx);
                }
                if let Some(workspace) = this.workspace_controller.get_workspace(&this.active_tab_id) {
                    workspace.update(cx, |view, cx| view.cancel_drag_to_split(window, cx));
                }
                crate::chrome::top_tabs::cancel_tab_drag(window, cx);
                crate::chrome::vault::sidebar::VaultNavSidebarPrefs::cancel_drag(window, cx);
                cx.notify();
            }
        }));
        subscriptions.push(AppearanceStore::observe_window_opacity(&appearance, window, cx));
        subscriptions.push(cx.observe_in(
            &appearance,
            window,
            |shell, _, window, cx| {
                let messages = crate::chrome::i18n::Messages::current(cx);
                shell.browser_address_input.update(cx, |input, cx| {
                    input.set_placeholder(messages.text("terminal.browser.address"), window, cx);
                });
                shell.vault_search_input.update(cx, |input, cx| {
                    input.set_placeholder(messages.text("vault.hosts.search.placeholder"), window, cx);
                });
            },
        ));
        subscriptions.push(
            cx.observe_global::<netcatty_terminal::themes::GlobalTerminalAppearance>(|_, cx| {
                cx.notify();
            }),
        );
        // Tab tile bounds for a pane dragged up from the terminal (QIS-66 detach).
        if cx.try_global::<crate::chrome::top_tabs::TopTabBounds>().is_none() {
            cx.set_global(crate::chrome::top_tabs::TopTabBounds::default());
        }

        use crate::runtime::rdp_vnc_runtime::recording_store::RecordingLogsChanged;
        subscriptions.push(cx.observe_global::<AvailableUpdateState>(|_,cx|cx.notify()));
        subscriptions.push(cx.observe_global::<RecordingLogsChanged>(|shell,cx|{
            let Some(v)=shell.vault_runtime.as_mut().filter(|v|v.root_dir()==cx.global::<RecordingLogsChanged>().0) else{return;};
            match v.refresh_desktop_media(){Ok(items)=>{for item in items{shell.publish_desktop_log(item);}},Err(e)=>{toast_error(e.to_string(),None);}}
            cx.notify();
        }));
        use crate::chrome::side_panel::state::ChatPermissionChanged;
        subscriptions.push(cx.observe_global::<ChatPermissionChanged>(|shell,cx|{
            let change=cx.global::<ChatPermissionChanged>();
            if shell.settings_runtime.as_ref().is_some_and(|s|s.root_dir()==change.0) {
                shell.side_panel_state.ai.permission_mode=change.1;
                cx.notify();
            }
        }));
        use crate::runtime::settings_runtime::SshRetriesDisabled;
        subscriptions.push(cx.observe_global::<SshRetriesDisabled>(|shell, cx| {
            if shell.settings_runtime.as_ref().is_some_and(|rt| rt.root_dir() == cx.global::<SshRetriesDisabled>().0) {
                shell.workspace_controller.sessions.stop_automatic_reconnect(cx);
            }
        }));
        use crate::runtime::settings_runtime::LockSettingsChanged;
        subscriptions.push(cx.observe_global::<LockSettingsChanged>(|shell,cx|{
            if shell.settings_runtime.as_ref().is_some_and(|rt|rt.root_dir()==cx.global::<LockSettingsChanged>().0) {
                shell.refresh_lock_preferences(cx);
                cx.notify();
            }
        }));

        use crate::chrome::sftp::shortcuts::FileShortcuts;
        if attaching || cx.try_global::<FileShortcuts>().is_none()
            || cx.try_global::<netcatty_terminal::input::font_zoom::Bindings>().is_none()
            || cx.try_global::<crate::chrome::top_tabs::shortcuts::NumberShortcuts>().is_none()
        {
            crate::chrome::settings::font_zoom::publish(settings_runtime.as_ref().map(|s|s.settings()),cx);
        }
        if let Some(layout) = settings_runtime.as_ref()
            .and_then(|rt| rt.local_ui::<serde_json::Value>("netcatty_vault_nav_config_v1"))
        {
            crate::chrome::vault::sidebar::VaultNavSidebarPrefs::apply_desktop_layout(&layout, cx);
        }
        use crate::chrome::top_tabs::RemoveDragArea;
        if attaching || cx.try_global::<RemoveDragArea>().is_none() {
            Self::publish_tab_drag_area(settings_runtime.as_ref().map(SettingsRuntime::settings), cx);
        }
        subscriptions.push(cx.observe_global::<RemoveDragArea>(|_, cx| cx.notify()));
        use crate::chrome::vault::HostListPreferences;
        if attaching || cx.try_global::<HostListPreferences>().is_none() {
            Self::publish_host_navigation(settings_runtime.as_ref().map(SettingsRuntime::settings), cx);
        }
        subscriptions.push(cx.observe_global::<HostListPreferences>(|this, cx| {
            this.vault_focused_item = None;
            this.show_sftp_tab = cx.global::<HostListPreferences>().show_sftp_tab;
            if !this.show_sftp_tab && this.active_tab_id == SFTP_TAB_ID {
                this.set_active_tab_id(VAULT_TAB_ID.to_owned());
            }
            cx.notify();
        }));
        let mut local_sessions=HashMap::new();
        let mut restored_workspaces=std::collections::BTreeMap::new();
        let mut workspace_tab_ids = std::collections::HashSet::new();
        let mut transient_hosts=HashMap::new();
        let mut selected_protocol_ports=HashMap::new();
        let mut desktop_targets = HashMap::new();
        let (tabs, initial_active_tab_id): (Vec<WorkTabItem>, String) =
            if let Some(sr) = settings_runtime.as_ref() {
                let settings_snapshot = sr.settings().clone();
                appearance.update(cx, |store, cx| {
                    store.plugin_packs.attach_profile(sr.root_dir());
                    store.set_custom_themes_persist_dir(sr.root_dir().into());
                    store.sync_from_app_settings(&settings_snapshot, cx);
                    store.set_ui_language(crate::chrome::settings::resolve_supported_locale(&settings_snapshot.ui_language), cx);
                });
                match (window_role == ShellWindowRole::Primary).then(|| sr.load_session_restore()) {
                    Some(Ok(mut snap)) if !snap.tabs.is_empty() => {
                        // A stale pane can dial its recorded networkTarget even
                        // when the corresponding Vault host is no longer live.
                        if let Some(vault) = &vault_runtime {
                            snap.tabs.retain_mut(|tab| {
                                let blocked = vault.requires_manual_recovery(tab.host_id.as_deref());
                                let Some(layout) = snap.workspaces.get_mut(&tab.tab_id) else { return !blocked };
                                let excluded = layout.panes.iter().filter(|(_, p)| vault.requires_manual_recovery(p.host_id.as_deref()))
                                    .map(|(id, _)| id.clone()).collect();
                                if !layout.prune_restore_panes(excluded) { return false; }
                                if blocked {
                                    let Some(pane) = layout.panes.get(&layout.focused_session_id) else { return false };
                                    *tab = netcatty_domain::models::settings::SessionRestoreTab {
                                        tab_id: tab.tab_id.clone(), title: tab.title.clone(), ..pane.clone()
                                    };
                                }
                                true
                            });
                            snap.workspaces.retain(|id, _| snap.tabs.iter().any(|t| t.tab_id == *id));
                        }
                        restored_workspaces=snap.workspaces;
                        workspace_tab_ids.extend(restored_workspaces.iter()
                            .filter(|(_, ws)| ws.explicit_workspace || ws.custom_name.is_some())
                            .map(|(id, _)| id.clone()));
                        for saved in &snap.tabs{
                            if matches!(saved.protocol.as_str(), "rdp" | "vnc") {
                                if let Some(target) = remote_desktop_launch::DesktopSessionTarget::restore_clone(saved) {
                                    let companion = target.is_companion();
                                    desktop_targets.insert(saved.tab_id.clone(), target);
                                    // Keep the Vault SSH profile and port for companion tunnels.
                                    if companion { continue; }
                                }
                            }
                            if !matches!(saved.protocol.as_str(),"rdp"|"vnc") {
                                restored_workspaces.entry(saved.tab_id.clone()).or_insert_with(||crate::runtime::workspace_runtime::RestoredWorkspace::from_single_tab(saved));
                            }
                            if saved.protocol=="local" && saved.local.local_shell.is_some(){local_sessions.insert(saved.tab_id.clone(),saved.local.clone());}
                            let Some((proto,port))=HostProtocol::from_name(&saved.protocol).zip(saved.selected_port) else{continue;};
                            let Some(host)=vault_runtime.as_ref().and_then(|v|v.find_domain_host(saved.host_id.as_deref()?)) else{continue;};
                            selected_protocol_ports.insert(saved.tab_id.clone(),(proto,port));
                            transient_hosts.insert(saved.tab_id.clone(),host_protocol::session_override(host.clone(),proto,port));
                        }
                        let restored: Vec<WorkTabItem> = snap
                            .tabs
                            .into_iter()
                            .map(|t| WorkTabItem {
                                id: t.tab_id,
                                title: t.title,
                                kind: match t.protocol.to_ascii_lowercase().as_str() {
                                    "local" => WorkTabKind::Local,
                                    "rdp" => WorkTabKind::Rdp,
                                    "vnc" => WorkTabKind::Vnc,
                                    _ => WorkTabKind::Ssh,
                                },
                                distro: t.distro,
                                status: SessionStatus::Disconnected,
                                host_id: t.host_id,
                                address: t.address,
                            })
                            .collect();
                        let active = snap
                            .active_tab_id
                            .filter(|id| {
                                id == VAULT_TAB_ID
                                    || id == SFTP_TAB_ID
                                    || restored.iter().any(|t| &t.id == id)
                            })
                            .unwrap_or_else(|| VAULT_TAB_ID.to_string());
                        (restored, active)
                    }
                    _ => (Vec::new(), VAULT_TAB_ID.to_string()),
                }
            } else {
                (Vec::new(), VAULT_TAB_ID.to_string())
            };
        cx.set_global(terminal_appearance::DefaultHostTerminalConfig(
            terminal_appearance::build_terminal_config(
                settings_runtime.as_ref().map(|r| r.settings()),
                cx.try_global::<netcatty_terminal::GlobalTerminalAppearance>(),
                None,
            ),
        ));
        let checkpoints_dir=settings_runtime.as_ref().map(|s|s.root_dir().to_owned())
            .or_else(||vault_runtime.as_ref().map(|v|v.root_dir().to_owned()))
            .unwrap_or_else(|| netcatty_domain::profile_directory::profile_directory().unwrap_or_else(|| "netcatty-gpui".into())).join("checkpoints");
        let sync_runtime=SyncRuntime::shared(checkpoints_dir);
        subscriptions.push(cx.on_release(|shell,cx| {
            if shell.sync_recovery.take().is_some() {
                let runtime=shell.sync_runtime.clone();
                TokioRuntime::handle(cx).spawn(async move {runtime.lock().await.schedule=Default::default();});
            }
        }));
        subscriptions.push(cx.observe_global::<crate::chrome::settings::sync_overview::VaultSyncApplied>(|shell,cx|shell.reload_after_cloud_merge(cx)));
        subscriptions.push(cx.observe_global::<crate::chrome::settings::sync_overview::LiveSyncStatus>(|_,cx|cx.notify()));
        let trusted_host_keys = known_host_store::TrustedHostKeys::from_vault(vault_runtime.as_ref(),cx);
        let host_key_store:Arc<dyn netcatty_transport::ssh::HostKeyStore>=trusted_host_keys.clone();
        let (term_ui_tx, term_ui_rx) =
            async_channel::bounded::<(String, TerminalUiCommand)>(64);
        let (ask_ai_tx, ask_ai_rx) = async_channel::bounded::<(String, String)>(16);
        let term_tx_tb = term_ui_tx.clone();
        let term_tx_reconn = term_ui_tx.clone();
        let term_tx_enter = term_ui_tx.clone();
        let term_tx_disc = term_ui_tx.clone();
        let clean_exit_tx = term_ui_tx.clone();
        let download_tx = term_ui_tx.clone();
        let upload_tx = term_ui_tx.clone();
        let term_tx_close = term_ui_tx;
        let script_shell=cx.weak_entity();
        let (command_history, on_history_command)=command_history::CommandHistory::install(vault_runtime.as_ref(), cx);
        if let Some(v)=vault_runtime.as_ref(){command_history.completions.borrow_mut().clone_from(&v.snapshot().completion_history);}
        if let Some(s)=settings_runtime.as_ref(){cx.set_global(netcatty_terminal::autocomplete::Preferences::from(&s.settings().terminal_settings));}
        if let Some(s)=settings_runtime.as_ref(){cx.set_global(netcatty_terminal::SelectionAiAction(s.settings().ai.show_terminal_selection_action));}
        let login_shell=cx.weak_entity();
        let retry_login_shell = cx.weak_entity();
        let assist_owner = cx.weak_entity();
        let file_shell = cx.weak_entity();
        let broadcast_owner=cx.weak_entity();
        let paste_owner=cx.weak_entity();
        let timestamps_owner=cx.weak_entity();
        let clipboard_owner=cx.weak_entity();
        let screen_owner=cx.weak_entity();
        let session_log_owner = cx.weak_entity();
        let zoom_shell = cx.weak_entity();
        let close_owner = cx.weak_entity();
        let view_callbacks = TerminalViewCallbacks {
            host_highlights: Some(std::rc::Rc::new({
                let owner = cx.weak_entity();
                move |id, cx| {
                    let owner = owner.upgrade()?;
                    let shell = owner.read(cx);
                    if shell.app_locked { return None; }
                    let host = shell.vault_runtime.as_ref()?.find_domain_host(id)?;
                    let enabled = host.extras.get("keywordHighlightEnabled")
                        .and_then(|v| v.as_bool()).unwrap_or(false);
                    let rules = match host.extras.get("keywordHighlightRules") {
                        Some(v) if !v.is_null() => serde_json::from_value(v.clone()).ok()?,
                        _ => Vec::new(),
                    };
                    Some((enabled, rules))
                }
            })),
            edit_host_highlights: Some(std::rc::Rc::new({
                let owner = cx.weak_entity();
                move |id, edit, cx| {
                    owner.update(cx, |shell, cx| {
                        if shell.app_locked { return Err("Vault locked".to_owned()); }
                        let vault = shell.vault_runtime.as_mut().ok_or("Vault unavailable")?;
                        vault.edit_host_highlights(id, edit).map_err(|e| e.to_string())?;
                        let id = id.to_owned();
                        // Resolving workspace panes reads the view dispatching this action.
                        let owner = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = owner.update(cx, |shell, cx| {
                                if let Some(host) = shell.vault_runtime.as_ref()
                                    .and_then(|v| v.find_domain_host(&id)) {
                                    shell.refresh_host_terminal_appearance(host, cx);
                                }
                                cx.notify();
                            });
                        });
                        Ok(())
                    }).map_err(|e| e.to_string())?
                }
            })),
            hostname_copied: Some(std::rc::Rc::new(|hostname,cx|{
                crate::chrome::overlays::toast_success(netcatty_ui::i18n::Messages::current(cx)
                    .format("terminal.statusbar.copyHostname.toast",&[("hostname",hostname)]),None);
            })),
            network_tip: Some(std::rc::Rc::new({
                let owner=cx.weak_entity();
                move |session,action,cx| {
                    let _=owner.update(cx,|shell,cx|shell.network_device_tip(session,action,cx));
                }
            })),
            render_toolbar_extras: Some(std::rc::Rc::new({
                let shell = cx.weak_entity();
                move |sid, width, cx| Self::terminal_toolbar_contributions(&shell, sid, width, cx)
            })),
            canvas_menu_extras: Some(std::rc::Rc::new({
                let shell = cx.weak_entity();
                move |sid, state, color, cx| Self::terminal_context_contributions(&shell, sid, state, color, cx)
            })),
            workspace_pane_close: Some(std::rc::Rc::new(move |sid, cx| {
                let owner = close_owner.upgrade()?;
                let shell = owner.read(cx);
                if shell.app_locked {
                    return None;
                }
                let workspace = shell.workspace_controller.workspace_for_session(sid, cx)?;
                if !shell.is_workspace_add_target(workspace, cx) {
                    return None;
                }
                let show_shortcut = shell.workspace_controller.pane_count(workspace, cx) > 1;
                let workspace = workspace.to_owned();
                let sid = sid.to_owned();
                let weak = close_owner.clone();
                Some(netcatty_terminal::chrome::WorkspacePaneClose {
                    show_shortcut,
                    close: std::rc::Rc::new(move |cx| {
                        let _ = weak.update(cx, |shell, cx| {
                            if !shell.app_locked
                                && shell.is_workspace_add_target(&workspace, cx)
                                && shell.workspace_controller.workspace_for_session(&sid, cx) == Some(workspace.as_str())
                            {
                                shell.close_terminal_pane(&workspace, &sid, cx);
                            }
                        });
                    }),
                })
            })),
            on_save_screen:Some(std::rc::Rc::new(move|id,label,text,window,cx| {
                let _=screen_owner.update(cx,|shell,cx|shell.export_terminal_screen(id,label,text,window,cx));
            })),
            on_session_log: Some(std::rc::Rc::new(move |id, action, window, cx| {
                let _ = session_log_owner.update(cx, |shell, cx| shell.session_log_action(id, action, window, cx));
            })),
            on_font_zoom: Some(std::rc::Rc::new(move |id,action,cx|{
                let _=zoom_shell.update(cx,|s,cx|s.zoom_terminal_font(id,action,cx));
            })),
            on_line_timestamps: Some(std::rc::Rc::new(move |id, enabled, cx| {
                let _ = timestamps_owner.update(cx, |s, cx| s.set_host_line_timestamps(&id, enabled, cx));
            })),
            on_clipboard_image:Some(std::rc::Rc::new(move |id,image,cx| {
                let _=clipboard_owner.update(cx,|shell,cx|shell.upload_terminal_clipboard_image(id,image,cx));
            })),
            on_paste_confirmation:Some(std::rc::Rc::new(move|source,next,cx|{
                let _=paste_owner.update(cx,|shell,cx|{
                    if let Some(next)=next {
                        if let Some((previous,id))=shell.paste_confirmation.replace((source.clone(),next)) {
                            if previous!=source {
                                let _=previous.update(cx,|v,cx|v.cancel_window_paste(id,cx));
                            }
                        }
                    } else if shell.paste_confirmation.as_ref().is_some_and(|(current,_)|*current==source) {
                        shell.paste_confirmation=None;
                    }
                    cx.notify();
                });
            })),
            on_broadcast_scope:Some(std::rc::Rc::new(move|sid,scope,cx|{
                let _=broadcast_owner.update(cx,|shell,cx|{
                    if let Some(id) = shell.workspace_controller.workspace_for_session(sid, cx) {
                        shell.workspace_controller.set_broadcast_scope(id, scope, cx);
                    }
                    cx.notify();
                });
            })),
            on_file_drop: Some(std::rc::Rc::new(move |id, paths, error, window, cx| {
                let _ = file_shell.update(cx, |shell, cx| shell.receive_terminal_files(id, paths, error, window, cx));
            })),
            prompt_credentials: Some(std::rc::Rc::new(move |id,list,cx| assist_owner.upgrade().map(|shell|shell.read(cx).prompt_passwords(id,list,cx)).unwrap_or_default())),
            saved_retry_password: Some(std::rc::Rc::new(move |session, hostname, port, username, cx| {
                retry_login_shell.upgrade()?.read(cx).saved_retry_password(session, hostname, port, username, cx)
            })),
            resolve_login:Some(std::rc::Rc::new(move|selection,cx|{
                login_shell.update(cx,|s,cx|s.resolve_ssh_login(selection,cx)).map_err(|e|e.to_string())?
            })),
            completion_history:command_history.completions.clone(),
            run_automation:Some(std::rc::Rc::new(move |sid,id,cx|script_shell.update(cx,|shell,cx|shell.run_compose_script(sid,id,cx)).map_err(|err|err.to_string())?)),
            on_toolbar_action: Some(Arc::new(move |sid, item| {
                let _ = term_tx_tb.try_send((sid, TerminalUiCommand::Toolbar(item)));
            })),
            on_enter_reconnect: Some(Arc::new(move |sid| {
                let _=term_tx_enter.try_send((sid,TerminalUiCommand::EnterReconnect));
            })),
            on_reconnect: Some(Arc::new(move |sid| {
                let _ = term_tx_reconn.try_send((sid, TerminalUiCommand::Toolbar(TerminalToolbarItem::Reconnect)));
            })),
            on_disconnect: Some(Arc::new(move |sid| {
                let _ = term_tx_disc.try_send((sid, TerminalUiCommand::Toolbar(TerminalToolbarItem::Disconnect)));
            })),
            on_close_pane: Some(Arc::new(move |sid| {
                let _ = term_tx_close.try_send((sid, TerminalUiCommand::Toolbar(TerminalToolbarItem::ClosePane)));
            })),
            on_ask_ai: Some(Arc::new(move |sid, selected_text| {
                let _ = ask_ai_tx.try_send((sid, selected_text));
            })),
            on_open_url_for_session: Some(std::rc::Rc::new({
                let url_owner = cx.weak_entity();
                move |sid, url, open_internal, cx| {
                    let sid = sid.to_owned();
                    let weak = url_owner.clone();
                    cx.defer(move |cx| {
                        let Some(shell) = weak.upgrade() else { return };
                        let input_owner = shell.read(cx).input_owner;
                        let window_handle = cx
                            .windows()
                            .into_iter()
                            .find(|handle| handle.window_id() == input_owner);
                        if let Some(handle) = window_handle {
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ = shell.update(cx, |s, cx| {
                                    s.open_terminal_url(&sid, url, open_internal, Some(window), cx);
                                });
                            });
                        } else {
                            let _ = shell.update(cx, |s, cx| {
                                s.open_terminal_url(&sid, url, open_internal, None, cx);
                            });
                        }
                    });
                }
            })),
            on_osc7_setup: Some(std::rc::Rc::new({
                let osc7_owner = cx.weak_entity();
                move |sid, _window, cx| {
                    let sid = sid.to_owned();
                    let weak = osc7_owner.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |shell, cx| shell.configure_osc7(&sid, cx));
                    });
                }
            })),
            on_osc7337_decision: Some(std::rc::Rc::new({
                let osc7337_owner = cx.weak_entity();
                move |sid, req, decision, _window, cx| {
                    let sid = sid.to_owned();
                    let weak = osc7337_owner.clone();
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |shell, cx| {
                            shell.respond_to_osc7337(&sid, req, decision, cx);
                        });
                    });
                }
            })),
            ..TerminalViewCallbacks::default()
        };
        let script_runner = script_dialog::ScriptDialogs::connect(cx);
        let script_triggers = Arc::new(ScriptTriggerEngine::new());
        let script_recorder = Arc::new(recording_save::RecordingSessions::default());
        let rec_in = Arc::clone(&script_recorder);
        let (log_tx, log_rx) = async_channel::unbounded::<crate::runtime::terminal_runtime::ConnectionLogRecord>();
        cx.spawn(async move |this, cx| {
            while let Ok(record) = log_rx.recv().await {
                if this.update(cx, |shell, cx| {
                    let host_id = shell.workspace_controller.sessions.get_session(&record.session_id)
                        .and_then(|session| session.read(cx).host_id.clone())
                        .or_else(|| {
                            let tab_id = record.session_id.strip_prefix("sess-")?;
                            shell.tabs.iter().find(|tab| tab.id == tab_id)?.host_id.clone()
                        });
                    if let Some(vault) = shell.vault_runtime.as_mut() {
                        match vault.record_terminal_attempt(record, host_id.as_deref()) {
                            Ok(_) => {
                                // A completed session may evict another row or its replay.
                                shell.refresh_connection_history();
                                cx.notify();
                            }
                            Err(error) => { toast_error(error.to_string(), Some("Could not save connection history".into())); cx.notify(); }
                        }
                    }
                }).is_err() { break; }
            }
        }).detach();

        let (distro_tx,distro_rx)=async_channel::unbounded::<(String,u64,String)>();
        cx.spawn(async move|weak,cx|{
            while let Ok((sid,epoch,raw))=distro_rx.recv().await{
                if weak.update(cx,|s,cx|{
                    if s.workspace_controller.sessions.session_generation(&sid) != Some(epoch) {return;}
                    let Some(entity)=s.workspace_controller.sessions.get_session(&sid) else{return;};
                    let session=entity.read(cx);
                    let Some(host_id)=session.host_id.clone() else{return;};
                    let distro=netcatty_domain::host_tree::normalize_distro_id(Some(&raw));
                    if distro.is_empty(){return;}
                    let mut updated = None;
                    if session.is_ephemeral {
                        for host in s.transient_hosts.values_mut().filter(|h|h.id==host_id) {
                            host.distro=Some(distro.into());
                            updated = Some(host.clone());
                        }
                    }else if let Some(vault)=&mut s.vault_runtime{
                        if vault.find_domain_host(&host_id).is_some_and(|host| host.distro.as_deref() == Some(distro)) {return;}
                        if let Err(error)=vault.note_detected_distro(&host_id,distro){toast_error(error.to_string(),None);return;}
                        if let Some(saved)=vault.find_domain_host(&host_id) {
                            let appearance=crate::runtime::vault_runtime::domain_host_to_ui(saved);
                            for row in s.groups.iter_mut().flat_map(|g|g.hosts.iter_mut()).chain(s.ungrouped_hosts.iter_mut()).filter(|h|h.id==host_id){
                                row.distro=appearance.distro.clone();
                            }
                            updated = Some(saved.clone());
                        }
                    }
                    if let Some(host) = updated {
                        s.refresh_host_terminal_appearance(&host, cx);
                        let source = s.workspace_controller.workspace_for_session(&sid, cx).unwrap_or_default();
                        let effective = s.terminal_interaction_host(source, &host_id, entity.read(cx).ssh_transport.as_ref());
                        entity.update(cx, |session, cx| {
                            Self::apply_terminal_device_profile(session, effective.as_ref().or(Some(&host)));
                            cx.notify();
                        });
                    }
                    cx.notify();
                }).is_err(){break;}
            }
        }).detach();
        let (output_scan_tx, output_scan_rx) = async_channel::unbounded::<String>();
        cx.spawn(async move |this, cx| {
            while let Ok(sid) = output_scan_rx.recv().await {
                loop {
                    cx.background_executor().timer(netcatty_transport::output_triggers::OUTPUT_TRIGGER_SCAN_DELAY).await;
                    let Ok(more) = this.update(cx, |shell, cx| shell.flush_output_triggers(&sid, cx)) else {
                        return;
                    };
                    if !more {
                        break;
                    }
                }
            }
        })
        .detach();
        let (bell_tx, bell_rx) = async_channel::unbounded::<String>();
        cx.spawn(async move |this, cx| {
            while let Ok(sid) = bell_rx.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        shell.mark_session_activity(&sid, cx);
                        #[cfg(all(target_os = "linux", not(test)))]
                        if cx.active_window().is_none() {
                            if let Some(xid) = shell.x11_window_id {
                                std::thread::spawn(move || {
                                    let _ = crate::main_window::set_x11_urgency_hint(xid, true);
                                });
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let (passphrase_tx, passphrase_rx) =
            async_channel::unbounded::<netcatty_transport::types::PassphraseOutcome>();
        cx.spawn(async move |this, cx| {
            while let Ok(outcome) = passphrase_rx.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        let Some(vault) = shell.vault_runtime.as_mut() else { return };
                        match vault.apply_ssh_passphrase_outcome(outcome) {
                            Ok(changed) => {
                                let page = &mut shell.vault_subpages.keychain;
                                for (id, remembered) in changed {
                                    if let Some(row) = page.keys.iter_mut().find(|k| k.id == id) {
                                        row.has_passphrase = remembered;
                                        page.key_save_passphrase.insert(id, remembered);
                                    }
                                }
                            }
                            Err(error) => { toast_error(error.to_string(), None); }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let (kbi_save_tx, kbi_save_rx) = async_channel::unbounded::<(String, String)>();
        cx.spawn(async move |this, cx| {
            while let Ok((session_id, password)) = kbi_save_rx.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        if let Err(err) =
                            shell.save_keyboard_interactive_password(&session_id, password, cx)
                        {
                            toast_error(err, None);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let activity_owner = cx.weak_entity();
        let osc_owner = cx.weak_entity();
        let on_ssh_attempt=Self::ssh_retry_events(cx);
        let catty_opened_sessions = ai_context::OpenedSessionOwnership::default();
        let activity = catty_opened_sessions.activity.clone();
        let input_triggers = Arc::clone(&script_triggers);
        let input_scan_tx = output_scan_tx.clone();
        let editor_owner = cx.weak_entity();
        let runtime_callbacks = TerminalRuntimeCallbacks {
            on_osc7337: Some(Arc::new(move |sid, source, attempt, target, cx| {
                let sid = sid.to_owned();
                let weak = editor_owner.clone();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |shell, cx| {
                        shell.receive_osc7337(&sid, source, attempt, target, cx);
                    });
                });
            })),
            on_clean_exit:Some(Arc::new(move|id,attempt|{let _=clean_exit_tx.try_send((id,TerminalUiCommand::CleanExit(attempt)));})),
            on_file_download: Some(Arc::new(move |id, attempt, job| {
                let cancel = job.as_ref().ok().map(|job| job.cancel.clone());
                if download_tx.try_send((id, TerminalUiCommand::ZmodemDownload(attempt, job))).is_err() {
                    if let Some(cancel) = cancel { cancel.cancel(); }
                }
            })),
            on_file_upload: Some(Arc::new(move |id, attempt, job| {
                let cancel = job.as_ref().ok().map(|job| job.cancel.clone());
                if upload_tx.try_send((id, TerminalUiCommand::ZmodemUpload(attempt, job))).is_err() {
                    if let Some(cancel) = cancel { cancel.cancel(); }
                }
            })),
            on_ssh_attempt:Some(on_ssh_attempt),
            on_distro_detected:Some(Arc::new(move|id,epoch,distro|{let _=distro_tx.try_send((id,epoch,distro));})),
            on_history_command:Some(on_history_command),
            on_bell: Some(Arc::new(move |sid| {
                let _ = bell_tx.try_send(sid.to_owned());
            })),
            on_activity: Some(Arc::new(move |sid, generation, cx| {
                let _ = activity_owner.update(cx, |shell, cx| {
                    let sessions = &shell.workspace_controller.sessions;
                    if sessions.session_generation(sid) == Some(generation)
                        && sessions.get_session(sid).is_some_and(|session|
                            session.read(cx).status != netcatty_terminal::SessionStatus::Disconnected)
                    {
                        shell.mark_session_activity(sid, cx);
                    }
                });
            })),
            on_osc_notification: Some(Arc::new(move |sid, note, mode, pane_focused, cx| {
                let sid = sid.to_owned();
                let active_window = cx.active_window().map(|w| w.window_id());
                let weak = osc_owner.clone();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |shell, cx| {
                        shell.handle_osc_notification(&sid, note, mode, pane_focused, active_window, cx);
                    });
                });
            })),
            on_connection_log: Some(Arc::new(move |event| { let _ = log_tx.try_send(event); })),
            on_output_bytes: Some(Arc::new({
                let triggers = Arc::clone(&script_triggers);
                let recordings = Arc::clone(&rec_in);
                let scan_tx = output_scan_tx.clone();
                move |sid, bytes| {
                    recordings.output(&sid, bytes);
                    if triggers.enqueue_output(&sid, bytes) {
                        let _ = scan_tx.try_send(sid);
                    }
                }
            })),
            on_input_bytes: Some(Arc::new(move |sid, bytes, sensitive, recorded| {
                activity.touch(sid);
                if input_triggers.note_local_input(sid, bytes) {
                    let _ = input_scan_tx.try_send(sid.to_owned());
                }
                recording_save::observe_recorded_input(&rec_in, sid, bytes, sensitive, recorded)
            })),
            on_passphrase_outcome: Some(Arc::new(move |outcome| {
                let _ = passphrase_tx.try_send(outcome);
            })),
            on_save_keyboard_interactive_password: Some(Arc::new(move |sid, password| {
                let _ = kbi_save_tx.try_send((sid, password));
            })),
            ..TerminalRuntimeCallbacks::default()
        };
        let workspace_controller = LiveWorkspaceController::new(
            TerminalSessionManager::new(
                Arc::clone(&host_key_store) as Arc<dyn netcatty_transport::ssh::HostKeyStore>
            ).with_settings_profile(settings_runtime.as_ref().map(|settings|settings.root_dir().to_owned())),
            view_callbacks,
            runtime_callbacks,
        );
        cx.spawn(async move |this, cx| {
            while let Ok((sid, item)) = term_ui_rx.recv().await {
                let updated = this.update(cx, |shell, cx| {
                    let item=match item {
                        TerminalUiCommand::Toolbar(item)=>item,
                        TerminalUiCommand::ZmodemDownload(attempt, job) => {
                            match job {
                                Ok(job) => shell.select_zmodem_directory(&sid, attempt, job, cx),
                                Err(error) if shell.workspace_controller.sessions.is_current_attempt(&sid, &attempt) => {
                                    toast_error(error, Some("ZMODEM".into()));
                                }
                                Err(_) => {}
                            }
                            return;
                        }
                        TerminalUiCommand::ZmodemUpload(attempt, job) => {
                            match job {
                                Ok(job) => shell.select_zmodem_upload_files(&sid, attempt, job, cx),
                                Err(error) if shell.workspace_controller.sessions.is_current_attempt(&sid, &attempt) => {
                                    toast_error(error, Some("ZMODEM".into()));
                                }
                                Err(_) => {}
                            }
                            return;
                        }
                        TerminalUiCommand::CleanExit(attempt) => {
                            if !shell.workspace_controller.sessions.is_current_attempt(&sid,&attempt) {
                                return;
                            }
                            let enabled = shell.settings_runtime.as_ref()
                                .and_then(|r| SettingsRuntime::open_in_dir(r.root_dir().to_owned()).ok())
                                .is_some_and(|r|r.settings().terminal_settings.auto_close_on_exit);
                            if !enabled { return; }
                            TerminalToolbarItem::ClosePane
                        }
                        TerminalUiCommand::EnterReconnect=>{
                            // Actions can be queued in the same frame. Recheck after the previous
                            // action has set the session to Reconnecting.
                            if !shell.workspace_controller.sessions.get_session(&sid).is_some_and(|s|s.read(cx).can_reconnect_on_enter()){return;}
                            TerminalToolbarItem::Reconnect
                        }
                    };
                    match item {
                        TerminalToolbarItem::YmodemSend | TerminalToolbarItem::YmodemReceive => {
                            shell.select_serial_file(&sid, item == TerminalToolbarItem::YmodemReceive, cx);
                        }
                        TerminalToolbarItem::Sftp | TerminalToolbarItem::Browser => {
                            shell.open_terminal_file_tool(&sid, item, cx);
                        }
                        TerminalToolbarItem::Scripts => shell.open_toolbar_tool(SidePanelTool::Scripts, cx),
                        TerminalToolbarItem::History => shell.open_toolbar_tool(SidePanelTool::History, cx),
                        TerminalToolbarItem::Theme => shell.open_toolbar_tool(SidePanelTool::ThemeFont, cx),
                        TerminalToolbarItem::SystemManager => shell.open_toolbar_tool(SidePanelTool::SystemManager, cx),
                        TerminalToolbarItem::SidePanel => {
                            shell
                                .side_panel_state
                                .toggle_side_panel_for_tab(SidePanelTool::AiCatty);
                        }
                        TerminalToolbarItem::Reconnect => {
                            let _ = shell.reconnect_terminal_session(&sid, cx);
                        }
                        TerminalToolbarItem::Disconnect => {
                            shell.workspace_controller.sessions.disconnect_session(&sid, cx);
                        }
                        TerminalToolbarItem::ClosePane => {
                            let Some(ws_id) = shell.tabs.iter().find_map(|tab| {
                                let workspace = shell.workspace_controller.get_workspace(&tab.id)?;
                                workspace.read(cx).root.collect_session_ids().contains(&sid)
                                    .then(|| tab.id.clone())
                            }) else { return; };
                            shell.close_terminal_pane(&ws_id, &sid, cx);
                        }
                        TerminalToolbarItem::SplitHorizontal | TerminalToolbarItem::SplitVertical => {
                            shell.split_terminal_session(&sid, item == TerminalToolbarItem::SplitHorizontal, cx);
                        }
                        _ => {}
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((sid, selected_text)) = ask_ai_rx.recv().await {
                let trimmed = selected_text.trim().to_string();
                let updated = this.update(cx, |shell, cx| {
                    let Some(origin) = shell.tabs.iter().find(|tab| shell.workspace_controller.get_workspace(&tab.id).is_some_and(|w|w.read(cx).root.collect_session_ids().contains(&sid))).map(|tab|tab.id.clone()) else { return };
                    if origin == shell.active_tab_id {shell.side_panel_state.open_tool(SidePanelTool::AiCatty);}
                    if !trimmed.is_empty() {
                        shell.pending_ai_selections.entry(origin).or_default().push(trimmed);
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self::finish_shell_boot(
            super::boot_workspace::ShellBootTailArgs {
                catty_opened_sessions,
                appearance,
                vault_runtime,
                settings_runtime,
                window_role,
                shared_lock,
                input_owner,
                subscriptions,
                local_sessions,
                restored_workspaces,
                workspace_tab_ids,
                transient_hosts,
                selected_protocol_ports,
                desktop_targets,
                tabs,
                initial_active_tab_id,
                sync_runtime,
                trusted_host_keys,
                host_key_store,
                command_history,
                script_runner,
                script_triggers,
                script_recorder,
                workspace_controller,
            },
            window,
            cx,
        )
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn startup_system_unlock_ready(app_locked: bool, configured: bool, system_unlock_enabled: bool) -> bool {
    app_locked && configured && system_unlock_enabled
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod startup_unlock_tests {
    use super::startup_system_unlock_ready;
    use crate::StartupUnlock;
    use zeroize::Zeroizing;

    #[test]
    fn resume_system_unlock_is_fail_closed() {
        assert!(startup_system_unlock_ready(true, true, true));
        assert!(!startup_system_unlock_ready(false, true, true));
        assert!(!startup_system_unlock_ready(true, false, true));
        assert!(!startup_system_unlock_ready(true, true, false));
    }

    #[test]
    fn startup_unlock_handoff_keeps_password_and_system_auth_distinct() {
        let password = StartupUnlock::Password(Zeroizing::new("secret".into()));
        assert!(matches!(password, StartupUnlock::Password(_)));
        assert!(matches!(StartupUnlock::SystemAuth, StartupUnlock::SystemAuth));
        assert!(!matches!(StartupUnlock::SystemAuth, StartupUnlock::Password(_)));
    }
}
