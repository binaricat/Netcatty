use super::*;
use crate::chrome::vault::HostListPreferences;
mod services;

pub(super) struct ShellBootTailArgs {
    pub(super) catty_opened_sessions: ai_context::OpenedSessionOwnership,
    pub(super) appearance: Entity<AppearanceStore>,
    pub(super) vault_runtime: Option<VaultRuntime>,
    pub(super) settings_runtime: Option<SettingsRuntime>,
    pub(super) window_role: ShellWindowRole,
    pub(super) shared_lock: Option<Entity<app_lock_runtime::AppLockRuntime>>,
    pub(super) input_owner: gpui_kit::WindowId,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) local_sessions: HashMap<String, netcatty_domain::models::settings::RestoredLocalShell>,
    pub(super) restored_workspaces: std::collections::BTreeMap<String, crate::runtime::workspace_runtime::RestoredWorkspace>,
    pub(super) workspace_tab_ids: std::collections::HashSet<String>,
    pub(super) transient_hosts: HashMap<String, netcatty_domain::Host>,
    pub(super) selected_protocol_ports: HashMap<String, (netcatty_ui::protocol_visuals::HostProtocol, u16)>,
    pub(super) desktop_targets: HashMap<String, remote_desktop_launch::DesktopSessionTarget>,
    pub(super) tabs: Vec<WorkTabItem>,
    pub(super) initial_active_tab_id: String,
    pub(super) sync_runtime: Arc<tokio::sync::Mutex<SyncRuntime>>,
    pub(super) trusted_host_keys: Arc<known_host_store::TrustedHostKeys>,
    pub(super) host_key_store: Arc<dyn netcatty_transport::ssh::HostKeyStore>,
    pub(super) command_history: command_history::CommandHistory,
    pub(super) script_runner: Arc<netcatty_transport::script_runner::ScriptRunner>,
    pub(super) script_triggers: Arc<ScriptTriggerEngine>,
    pub(super) script_recorder: Arc<recording_save::RecordingSessions>,
    pub(super) workspace_controller: LiveWorkspaceController,
}

impl NetcattyShell {
    pub(super) fn finish_shell_boot(
        args: ShellBootTailArgs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ShellBootTailArgs {
            catty_opened_sessions,
            appearance,
            vault_runtime,
            mut settings_runtime,
            window_role,
            shared_lock,
            input_owner,
            mut subscriptions,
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
        } = args;
        if let (Some(settings), Some(vault)) = (settings_runtime.as_mut(), vault_runtime.as_ref()) {
            if settings.root_dir() == vault.root_dir()
                && settings.adopt_history_selections(vault.snapshot()).is_err()
            {
                eprintln!("Could not restore the chat selection from saved history.");
            }
        }
        if let Some(ref rt) = settings_runtime {
            #[cfg(not(test))]
            crate::chrome::settings::tab_ai::sponsors::start(rt.root_dir(), cx);
            if let Err(err) =
                netcatty_transport::local_pty::configure_temp_dir_preference(rt.root_dir())
            {
                eprintln!("Failed to load custom temp directory preference: {err}");
            } else {
                #[cfg(unix)]
                if !crate::upgrade_pending() {
                    TokioRuntime::handle(cx).spawn_blocking(netcatty_transport::roaming::reap_inactive_et_sessions);
                }
            }
        }
        #[cfg(all(test, feature = "ui-tests"))]
        let offline_home = cx.try_global::<ui_test_support::OfflineHome>().map(|home| home.0.clone());
        #[cfg(not(all(test, feature = "ui-tests")))]
        let offline_home: Option<std::path::PathBuf> = None;
        let offline = offline_home.is_some() || netcatty_domain::profile_directory::profile_detached();
        let sftp_controller = Arc::new(offline_home.map(LiveSftpController::with_local_home)
            .unwrap_or_else(|| LiveSftpController::new(host_key_store.clone()))
            .with_transfer_history(settings_runtime.as_ref().map(|s| s.root_dir())));
        if let Some(runtime) = &settings_runtime {
            sftp_controller.set_transfer_concurrency(usize::from(runtime.settings().folder_transfer_concurrency()));
        }
        {
            let (requests, pending) = async_channel::bounded::<(String, tokio::sync::oneshot::Sender<Result<sftp_dual_pane::ResumeConfig, &'static str>>)>(16);
            cx.spawn(async move |this, cx| {
                while let Ok((key, reply)) = pending.recv().await {
                    let Ok(config) = this.update(cx, |shell, _| shell.sftp_resume_config(&key)) else { break };
                    let _ = reply.send(config);
                }
            }).detach();
            let hk = Arc::clone(&host_key_store);
            sftp_controller.set_dedicated_opener(Arc::new(move |key| {
                let requests = requests.clone();
                let key = key.to_owned();
                let hk = Arc::clone(&hk);
                Box::pin(async move {
                    let (reply, response) = tokio::sync::oneshot::channel();
                    requests.send((key, reply)).await.map_err(|_| netcatty_transport::TransportError::Cancelled)?;
                    let (cfg, opts) = response.await.unwrap_or(Err(crate::runtime::sftp_runtime::RECONNECT_ENDPOINTS))
                        .map_err(|reason| netcatty_transport::TransportError::Io(reason.into()))?;
                    let (ev_tx, ev_rx) = async_channel::bounded(16);
                    tokio::spawn(async move { while ev_rx.recv().await.is_ok() {} });
                    let conn = Arc::new(
                        netcatty_transport::ssh::SshClientConnection::connect(&cfg, hk, ev_tx)
                            .await?,
                    );
                    let fp = conn.endpoint_fingerprint().to_string();
                    let (session, _) =
                        netcatty_transport::sftp::open_sftp_or_scp(conn, opts).await?;
                    Ok((session, fp))
                })
            }));
        }
        let saved_transfers = sftp_controller.restored_items();
        if let Some(settings) = &settings_runtime {
            subscriptions.push(Self::register_transfer_window(settings.root_dir().to_owned(), cx));
        }
        {
            let receiver = sftp_controller.runtime_events();
            cx.spawn(async move |this, cx| {
                while let Ok(event) = receiver.recv().await {
                    if this.update(cx, |shell, cx| {
                        if let crate::runtime::sftp_runtime::SftpRuntimeEvent::DirectoryListed { fs_key, dir_path, entries } = &event {
                            if !shell.sftp_controller.listing_is_current(fs_key, dir_path, entries) { return; }
                        }
                        if let crate::runtime::sftp_runtime::SftpRuntimeEvent::OpenResumePanel(id) = &event {
                            shell.open_transfer_resume_target(id, cx);
                            return;
                        }
                        let refreshed = match &event {
                            crate::runtime::sftp_runtime::SftpRuntimeEvent::RetryRowRefreshed(t) => Some(t.id.clone()),
                            crate::runtime::sftp_runtime::SftpRuntimeEvent::ConflictDetected { item, .. } => Some(item.transfer_id.clone()),
                            _ => None,
                        };
                        LiveSftpController::apply_runtime_event(&mut shell.sftp_state, event);
                        if let Some(id) = refreshed { shell.share_transfer(&id, false, cx); }
                        cx.notify();
                    }).is_err() { break; }
                }
            }).detach();
        }
        // Pump live streaming SFTP transfer progress into `SftpWorkspaceState`
        {
            let progress_rx = sftp_controller.progress_events();
            cx.spawn(async move |this, cx| {
                while let Ok(update) = progress_rx.recv().await {
                    let updated = this.update(cx, |shell, cx| {
                        if shell.is_quitting || update.pause_guard.as_ref().is_some_and(|guard| guard.has_changed().unwrap_or(true)) {
                            return;
                        }
                        let visible=shell.active_tab_id==SFTP_TAB_ID || shell.top_bar_popover==Some(TopBarPopover::TransferCenter);
                        let old_badge=(!visible).then(||global_center::badge(&shell.sftp_state.transfers));
                        shell.refresh_transfer_destination(&update, cx);
                        let dismiss = update.details.dismiss_packed && update.details.packed_download();
                        let subtree = update.details.is_directory && update.progress.state == netcatty_transport::types::TransferState::Paused;
                        LiveSftpController::apply_transfer_progress_to_workspace(
                            &mut shell.sftp_state,
                            &update.progress,
                            &update.source_label,
                            &update.target_label,
                            update.details,
                        );
                        if dismiss {
                            shell.share_transfer_removal(std::slice::from_ref(&update.progress.transfer_id), cx);
                        } else {
                            shell.share_transfer(&update.progress.transfer_id, subtree, cx);
                        }
                        shell.check_transfer_close(cx);
                        if visible || old_badge!=Some(global_center::badge(&shell.sftp_state.transfers)) {cx.notify();}
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let rdp_vnc_controller = Arc::new(LiveRemoteDesktopController::new());
        // The first SFTP view loads its actual local tab through load_initial_sftp_local.
        let pending = crate::upgrade_pending();
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        let tabs = if crate::upgrade_startup::probe::event("restore") {
            vec![WorkTabItem {
                id: "tab-local-1".into(), title: "Fixture".into(), kind: WorkTabKind::Local,
                distro: None, host_id: None, address: Some("local".into()), status: SessionStatus::Connecting,
            }]
        } else { tabs };

        let (groups, ungrouped_hosts, mut vault_subpages) = if let Some(vr) = vault_runtime.as_ref() {
            let mut loaded_groups = vr.to_ui_host_groups();
            let mut ungrouped = Vec::new();
            loaded_groups.retain_mut(|g| {
                if g.path.is_empty() {
                    ungrouped.append(&mut g.hosts);
                    false
                } else {
                    true
                }
            });
            let subpages = vr.to_ui_subpages();
            (loaded_groups, ungrouped, subpages)
        } else {
            (Vec::new(), Vec::new(), VaultSubpagesState::default())
        };
        let saved_forwards = port_forward_runtime::SavedForwardRuntime::for_vault(vault_runtime.as_ref(), cx);
        subscriptions.push(port_forward_runtime::SavedForwardRuntime::subscribe_window(
            &saved_forwards, &mut vault_subpages.port_forwarding, window, cx,
        ));
        if let Some(settings)=settings_runtime.as_ref() {
            use crate::chrome::vault::notes::{NoteEditorMode, NotesLayout};
            vault_subpages.notes.layout = settings.local_ui(NotesLayout::STORAGE_KEY).unwrap_or_default();
            if let Some(value) = settings.local_ui::<String>(NoteEditorMode::STORAGE_KEY) {
                let mode = NoteEditorMode::from_storage(&value);
                vault_subpages.notes.editor_mode = mode;
                vault_subpages.notes.preview_mode = mode.is_preview_rendered();
            }
            let extra=&settings.settings().extras;
            vault_subpages.port_forwarding.prefer_form=extra.get("netcatty_pf_prefer_form_mode_v1").and_then(|v|v.as_bool()).unwrap_or(false);
            vault_subpages.port_forwarding.list_mode=extra.get("netcatty_pf_view_mode_v1").and_then(|v|v.as_str())==Some("list");
            vault_subpages.keychain.list_mode=extra.get("netcatty_keychain_view_mode_v1").and_then(|v|v.as_str())==Some("list");
            vault_subpages.proxies.list_mode=extra.get("netcatty_proxies_view_mode_v1").and_then(|v|v.as_str())==Some("list");
            if extra.get("netcatty_vault_snippets_view_mode_v1").and_then(|v|v.as_str())==Some("list") {
                vault_subpages.snippets.view_mode=crate::chrome::vault::snippets::SnippetsViewMode::List;
            }
            vault_subpages.known_hosts.list_mode=extra.get("netcatty_known_hosts_view_mode_v1").and_then(|v|v.as_str())==Some("list");
            let default_proxy = settings
                .settings()
                .default_proxy_profile_id
                .as_deref()
                .filter(|id| !id.is_empty());
            for profile in &mut vault_subpages.proxies.profiles {
                profile.is_global_default = default_proxy.is_some_and(|id| id == profile.id);
            }
        }
        Self::install_compose_snippets(settings_runtime.as_ref(), &vault_subpages.snippets, cx);
        if !pending && !offline && window_role == ShellWindowRole::Primary && vault_subpages.port_forwarding.rules.iter().any(|r|r.auto_start) {
            let shell=cx.weak_entity();
            cx.defer(move |cx|{let _=shell.update(cx, |s,cx|s.start_saved_forwards(cx));});
        }
        let app_lock_runtime = shared_lock.unwrap_or_else(|| {
            let configured = settings_runtime.as_ref().is_some_and(|rt| rt.is_app_lock_configured());
            cx.new(|_| {
                let mut runtime = app_lock_runtime::AppLockRuntime::new();
                runtime.initialize(configured, configured.then_some(AppLockReason::Startup), app_lock_runtime::now_epoch_ms());
                runtime
            })
        });
        let initial_lock = app_lock_runtime.read(cx).snapshot();
        let app_locked = initial_lock.locked;
        subscriptions.push(cx.observe(&app_lock_runtime, |shell, runtime, cx| {
            let snapshot = runtime.read(cx).snapshot();
            shell.apply_profile_lock(snapshot, cx);
        }));
        let idle_timeout_minutes = settings_runtime
            .as_ref()
            .and_then(|sr| {
                sr.settings()
                    .extras
                    .get("appLockTimeoutMinutes")
                    .and_then(|v| v.as_u64())
                    .map(|m| normalize_app_lock_timeout_minutes(m as u32))
            })
            .unwrap_or(DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN);
        let mut app_lock_state = AppLockOverlayState::new(app_locked, idle_timeout_minutes);
        app_lock_state.reason = initial_lock.reason;
        let system_auth_provider: Arc<dyn app_lock_system_auth::SystemAuthProvider> = if offline {
            Arc::new(app_lock_system_auth::UnsupportedSystemAuthProvider)
        } else {
            app_lock_system_auth::default_system_auth_provider()
        };
        let sys_auth_status = system_auth_provider.get_status();
        app_lock_state.system_unlock_available = sys_auth_status.supported && sys_auth_status.available;
        app_lock_state.system_unlock_label = sys_auth_status.label;
        if let Some(sr) = settings_runtime.as_ref() {
            if sr.is_app_lock_configured() {
                app_lock_state.system_unlock_enabled = sr
                    .settings()
                    .extras
                    .get("systemUnlockEnabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                app_lock_state.system_unlock_auto_prompt_enabled = sr
                    .settings()
                    .extras
                    .get("systemUnlockAutoPromptEnabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
            }
        }
        let last_settings_mtime = settings_runtime.as_ref().and_then(|sr| sr.settings_modified());
        let app_lock_focus = AppLockFocusHandles::new(cx);
        let mcp = netcatty_transport::external_mcp_loopback::shared();
        let quick_controls = QuickControlsState {
            show_external_mcp_toggle: window_role == ShellWindowRole::Primary,
            external_mcp_enabled: mcp.is_running(),
            ..QuickControlsState::default()
        };
        Self::install_terminal_device_preferences(settings_runtime.as_ref(), script_recorder.clone(), cx);
        let sftp_toolbar_layout = {
            use crate::chrome::sftp::sidebar_toolbar::{Layout, KEY};
            let raw = settings_runtime.as_ref().and_then(|s| s.local_ui::<serde_json::Value>(KEY));
            Layout::load(&raw.unwrap_or_default())
        };
        let sidebar_toolbar_layout = settings_runtime.as_ref().and_then(|s|s.local_ui::<serde_json::Value>(host_tree::toolbar::KEY)).map(|raw|host_tree::toolbar::Layout::load(&raw)).unwrap_or_default();
        let sidebar_open = settings_runtime.as_ref()
            .and_then(|settings| settings.local_ui::<serde_json::Value>(host_tree::COLLAPSED_KEY))
            .is_some_and(|collapsed| collapsed == false || collapsed == "false");
        if let Some(value) = settings_runtime.as_ref()
            .and_then(|runtime| runtime.local_ui::<serde_json::Value>(host_editor_surface::WIDTH_KEY))
            .as_ref()
            .and_then(netcatty_terminal::compose_height::parse_stored_integer)
        {
            ResizeLayoutGlobal::set_host_editor_width(value as f32, cx);
        }
        let saved_width = settings_runtime.as_ref().and_then(|s|
            s.local_ui::<serde_json::Value>(netcatty_terminal::workspace::FocusSidebarWidth::STORAGE_KEY));
        cx.set_global(netcatty_terminal::workspace::FocusSidebarWidth::from_saved(saved_width.as_ref()));
        ResizeLayoutGlobal::set_vault_sidebar_width(vault_tree::saved_nav_width(settings_runtime.as_ref()), cx);
        let saved_tree_width=settings_runtime.as_ref().and_then(|s|s.local_ui::<f32>(host_tree::HOST_TREE_WIDTH_KEY)).unwrap_or(crate::model::HOST_TREE_DEFAULT_WIDTH);
        ResizeLayoutGlobal::set_host_tree_width(saved_tree_width,cx);
        if let Some(width) = settings_runtime.as_ref()
            .and_then(|s| s.local_ui::<f32>(crate::ui_bridge::PORT_FORWARDING_PANEL_WIDTH_KEY))
        {
            ResizeLayoutGlobal::set_port_forwarding_panel_width(width, cx);
        }
        if let Some(width) = settings_runtime.as_ref()
            .and_then(|s| s.local_ui::<f32>(crate::ui_bridge::SNIPPETS_PANEL_WIDTH_KEY))
        {
            ResizeLayoutGlobal::set_snippets_aside_width(width, cx);
        }
        ResizeLayoutGlobal::load_plugin_ai_width(settings_runtime.as_ref()
            .and_then(|s| s.local_ui(crate::ui_bridge::PLUGIN_AI_WIDTH_KEY)), cx);
        // Electron `useStoredNumber(STORAGE_KEY_VAULT_NOTES_TREE_WIDTH, 300, {min:160,max:520})`:
        // a stored width wins, clamped; otherwise the default.
        let saved_notes_width = settings_runtime
            .as_ref()
            .and_then(|s| s.local_ui::<f32>(crate::ui_bridge::NOTES_SIDEBAR_WIDTH_KEY));
        ResizeLayoutGlobal::set_notes_sidebar_width(
            saved_notes_width.unwrap_or(crate::ui_bridge::NOTES_SIDEBAR_DEFAULT_W),
            cx,
        );
        let vault_tree_expanded_paths = settings_runtime.as_ref().and_then(|s| s.local_ui(vault_tree::EXPANDED)).unwrap_or_default();
        let vault_view_mode = settings_runtime.as_ref().and_then(|s| s.local_ui(vault_tree::VIEW)).unwrap_or_default();
        let vault_sort_mode = settings_runtime.as_ref().and_then(|s| s.local_ui(vault_tree::SORT)).unwrap_or_default();

        let vault_search_input = cx.new(|cx| {
            let messages = crate::chrome::i18n::Messages::current(cx);
            InputState::new(window, cx)
                .placeholder(messages.text("vault.hosts.search.placeholder"))
        });
        let first_editor = host_editor_surface::ParkedHostEditor::new(window, cx);
        let parked_host_editor = host_editor_surface::ParkedHostEditor::new(window, cx);
        let aside_label_input = first_editor.aside_label_input;
        let aside_hostname_input = first_editor.aside_hostname_input;
        let aside_port_input = first_editor.aside_port_input;
        let aside_username_input = first_editor.aside_username_input;
        let aside_password_input = first_editor.aside_password_input;
        let aside_domain_input = first_editor.aside_domain_input;
        let local_label_input = first_editor.local_label_input;
        let local_shell_input = first_editor.local_shell_input;
        let local_start_dir_input = first_editor.local_start_dir_input;
        let local_startup_cmd_input = first_editor.local_startup_cmd_input;
        let import_destination = crate::chrome::vault::import_dialog::DestinationForm::new(window,cx);
        let new_group_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Production"));
        let lock_placeholder=crate::chrome::i18n::Messages::current(cx).text("appLock.passwordPlaceholder");
        let app_lock_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(lock_placeholder)
                .masked(true)
        });
        subscriptions.push(cx.subscribe_in(
            &app_lock_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.handle_overlay_action(OverlayAction::UnlockApp, window, cx);
                }
                InputEvent::Change => {
                    if this.app_lock_state.error.is_some() {
                        this.app_lock_state.error = None;
                        cx.notify();
                    }
                }
                _ => {}
            },
        ));
        let hub = ToastHub::global();
        let changes = hub.subscribe();
        let release_changes = changes.clone();
        let release_hub = hub.clone();
        subscriptions.push(cx.on_release(move |_, _| {
            release_hub.unsubscribe(&release_changes);
        }));
        let quit_hub = hub.clone();
        let quit_changes = changes.clone();
        let mut listener = Some(cx.spawn(async move |this, cx| {
            while !changes.is_closed() {
                if this.update(cx, |_, cx| cx.notify()).is_err() { break; }
                if let Some((id, delay)) = hub.next_expiration() {
                    let timeout = cx.background_executor().timer(delay);
                    match futures::future::select(timeout, Box::pin(changes.recv())).await {
                        futures::future::Either::Left(_) => { hub.dismiss(&id); }
                        futures::future::Either::Right((Err(_), _)) => break,
                        futures::future::Either::Right((Ok(()), _)) => {}
                    }
                } else if changes.recv().await.is_err() {
                    break;
                }
            }
        }));
        // A window can outlive app shutdown if another owner still holds
        // the shell. Wake and finish its pending receive before the executor exits.
        subscriptions.push(cx.on_app_quit(move |_, _| {
            quit_hub.unsubscribe(&quit_changes);
            let pending = listener.take();
            async move {
                if let Some(task) = pending { task.await; }
            }
        }));
        // Background sync and idle auto-lock.
        #[cfg(target_os = "linux")]
        let mut watch = (!offline && window_role == ShellWindowRole::Primary)
            .then(|| online::OnlineWatch::start(cx));
        if !netcatty_domain::profile_directory::profile_detached() {
        cx.spawn(async move |this, cx| {
            #[cfg(any(windows, target_os = "macos"))]
            let mut watch = std::cell::LazyCell::new(online::OnlineWatch::start);
            let mut tick_count: u64 = 0;
            let mut delay_ms = 250;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(delay_ms))
                    .await;
                tick_count = tick_count.wrapping_add(1);
                let now = Instant::now();
                let refresh_lock = tick_count.is_multiple_of(20); // disk refresh every ~5s
                let updated = this.update(cx, |shell, cx| {
                    #[cfg(all(test, feature = "ui-tests"))]
                    let offline = offline && cx.try_global::<sync_settings_tests::LoopbackTimer>().is_none();
                    if !crate::upgrade_pending() && !offline && shell.window_role == ShellWindowRole::Primary {
                        shell.tick_with_online(now, cx, || {
                            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                            { watch.as_mut().is_some_and(online::OnlineWatch::take_online) }
                            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                            { false }
                        });
                    }
                    shell.sync_settings_from_disk(cx);
                    if refresh_lock {
                        shell.refresh_lock_preferences(cx);
                    }
                    // Reuse the sync wake-up but never sleep past the shared
                    // deadline. Recheck it after activity from any window.
                    match shell.idle_lock_remaining_ms(cx) {
                        Some(0) => {
                            shell.lock_profile(AppLockReason::Idle, cx);
                            250
                        }
                        Some(ms) => ms.min(250),
                        None => 250,
                    }
                });
                let Ok(next_delay) = updated else { break };
                delay_ms = next_delay;
            }
        })
        .detach();
        }
        let mut input_subscriptions = Vec::new();
        let quick_switcher_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::chrome::i18n::Messages::current(cx).text("qs.search.placeholder").to_owned())
        });
        input_subscriptions.push(cx.subscribe_in(
            &quick_switcher_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.quick_switcher_selected = 0;
                    this.quick_switcher_keyboard_nav = true;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.handle_overlay_action(
                        OverlayAction::QuickSwitcherActivateSelected,
                        window,
                        cx,
                    );
                }
                _ => {}
            },
        ));
        let quick_connect_endpoint_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("host or host:port")
        });
        let quick_connect_username_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("root")
        });
        let quick_connect_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Password (optional)")
                .masked(true)
        });
        let quick_connect_domain_input = cx.new(|cx| InputState::new(window,cx).placeholder("Domain"));
        let mut quick_connect_ports = Vec::new();
        for &(protocol, _, _, port) in crate::chrome::overlays::QUICK_CONNECT_PROTOCOLS {
            let port_input = cx.new(|cx| InputState::new(window,cx).default_value(port.to_string()));
            input_subscriptions.push(cx.subscribe_in(&port_input,window,move |this, input, event: &InputEvent,window,cx|{
                if !this.quick_connect.open {return;}
                if matches!(event, InputEvent::Change) && input.read(cx).focus_handle(cx).is_focused(window) {
                    this.select_quick_protocol(protocol, true, window, cx);
                    let raw = input.read(cx).value();
                    if let Some(port) = quick_connect::edited_port(protocol, &raw) {
                        this.quick_connect.port = port;
                        let display = port.to_string();
                        // Leave a leading colon available for an explicit VNC display.
                        if raw.as_ref() != display && !(protocol == HostProtocol::Vnc && raw.as_ref() == ":") {
                            input.update(cx, |i, cx| i.set_value(display, window, cx));
                        }
                    }
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter {..}) {
                    this.handle_overlay_action(OverlayAction::QuickConnectContinue,window,cx);
                }
            }));
            quick_connect_ports.push(port_input);
        }
        for qc_input in [
            &quick_connect_endpoint_input,
            &quick_connect_username_input,
            &quick_connect_password_input,
            &quick_connect_domain_input,
        ] {
            input_subscriptions.push(cx.subscribe_in(
                qc_input,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) && this.quick_connect.open {
                        if input == &this.quick_connect_username_input
                            && this.quick_connect.step == crate::chrome::overlays::QuickConnectStep::Username
                            && this.quick_connect.selected_identity_id.is_some()
                        {
                            this.handle_quick_wizard(OverlayAction::QuickConnectDetachIdentity, window, cx);
                        }
                        cx.notify();
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) && this.quick_connect.open {
                        // The VNC optional username is not a submit field in QuickConnectWizard.
                        if input == &this.quick_connect_username_input && this.quick_connect.protocol == HostProtocol::Vnc {
                            return;
                        }
                        this.handle_overlay_action(OverlayAction::QuickConnectContinue, window, cx);
                    }
                },
            ));
        }
        let initial_active_tab_id = if initial_active_tab_id == SFTP_TAB_ID && !cx.global::<HostListPreferences>().show_sftp_tab {
            VAULT_TAB_ID.to_owned()
        } else { initial_active_tab_id };
        let mut side_panel_state = SidePanelState::default();
        if let Some(settings) = settings_runtime.as_ref() {
            use crate::chrome::side_panel::state::*;
            if let Some(raw) = settings.local_ui::<serde_json::Value>(TAB_LAYOUT_KEY)
                .or_else(|| settings.local_ui(TAB_ORDER_KEY)) {
                side_panel_state.tab_layout = SidePanelTabLayout::load(&raw);
            }
            match settings.panel_position() {
                Ok(Some(id)) => {
                    if let Some(dock) = SidePanelDock::from_id(&id) {
                        side_panel_state.dock = dock;
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    toast_error(error.to_string(), None);
                }
            }
            if let Some(width) = settings.local_ui::<f32>(SIDE_PANEL_WIDTH_KEY) {
                side_panel_state.panel_width = width.clamp(TERMINAL_SIDE_PANEL_MIN_WIDTH, TERMINAL_SIDE_PANEL_MAX_WIDTH);
            }
            if let Some(height) = settings.local_ui::<f32>(SIDE_PANEL_HEIGHT_KEY) {
                side_panel_state.panel_height = height.clamp(TERMINAL_SIDE_PANEL_MIN_HEIGHT, TERMINAL_SIDE_PANEL_MAX_HEIGHT);
            }
        }

        side_panel_state.ai.vault_dir=vault_runtime.as_ref().map(|v|v.root_dir().to_owned());
        side_panel_state.ai.workspace_owner = Some(cx.weak_entity());
        let mut read_bridge = ai_context::ReadToolBridge::install(
            catty_opened_sessions.activity.clone(),
            settings_runtime.as_ref().map(|s| s.root_dir().to_owned()),
            cx,
        );
        ai_context::install_external_mcp_dispatcher(&mut read_bridge, cx);
        side_panel_state.ai.read_tools = Some(read_bridge);
        side_panel_state.ai.settings_dir = settings_runtime.as_ref().map(|s| s.root_dir().to_path_buf());
        side_panel_state.switch_active_tab(initial_active_tab_id.clone());
        side_panel_state.ai.terminal_scope = initial_active_tab_id.clone();
        if let Some(settings) = settings_runtime.as_ref() {
            use crate::chrome::side_panel::state::AiPermissionMode;
            side_panel_state.system.tab_layout = settings.local_ui(
                crate::chrome::side_panel::system_manager::tab_layout::KEY,
            ).unwrap_or_default();
            side_panel_state.ai.permission_mode=AiPermissionMode::from_setting(&settings.settings().ai.global_permission_mode);
        }
        let initial_browser_url = side_panel_state.browser.url.clone();
        let browser_address_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(crate::chrome::i18n::Messages::current(cx).text("terminal.browser.address"));
            if !initial_browser_url.is_empty() {
                input.set_value(initial_browser_url, window, cx);
            }
            input
        });
        subscriptions.push(cx.subscribe_in(
            &browser_address_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let url = input.read(cx).value().to_string();
                    window.blur(cx);
                    this.handle_side_panel_action(
                        SidePanelAction::BrowserNavigateUrl(url),
                        window,
                        cx,
                    );
                }
            },
        ));

        input_subscriptions.push(cx.subscribe_in(&new_group_input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.vault_modal == Some(VaultModal::NewGroup) {
                this.handle_vault_action(VaultAction::CreateNewGroup, window, cx);
            }
        }));

        // Re-render live as user types in search or hostname/new-group fields
        for username in [&aside_username_input, &parked_host_editor.aside_username_input] {
        input_subscriptions.push(cx.subscribe_in(username,window,|this,input,event:&InputEvent,w,cx|{
            if this.vault_aside.is_some() && input.read(cx).focus_handle(cx).is_focused(w) &&
                matches!(event,InputEvent::Focus|InputEvent::Change) {
                let state=HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                if state.selected_identity_id.as_deref().is_none_or(str::is_empty) && !state.ssh_login_identities.is_empty() {
                    use crate::chrome::vault::aside::AsideOpenMenu;
                    let menu = match this.aside_protocol {
                        HostProtocol::Rdp => AsideOpenMenu::RdpIdentity,
                        HostProtocol::Vnc => AsideOpenMenu::VncIdentity,
                        _ => AsideOpenMenu::Identity,
                    };
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
                        s.open_menu = Some(menu);
                        s.identity_active_row = -1;
                    });
                }
            }
        }));
        }
        for input in [
            &parked_host_editor.aside_hostname_input,
            &parked_host_editor.aside_password_input,
            &parked_host_editor.aside_label_input,
            &vault_search_input,
            &aside_hostname_input,
            &aside_password_input,
            &aside_label_input,
            &new_group_input,
            &import_destination.existing,
            &import_destination.new_group,
        ] {
            input_subscriptions.push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }

        let focus_handle = cx.focus_handle();
        if app_locked {
            app_lock_input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            window.focus(&focus_handle, cx);
        }

        if !pending && (!restored_workspaces.is_empty() || tabs.iter().any(|t| t.kind == WorkTabKind::Local)) {
            let owner = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |shell, cx| shell.mount_restored_terminals(cx));
            });
        }

        let next_id_seq = tabs.iter().filter_map(|tab| tab.id.strip_prefix("tab-local-")?.parse::<u64>().ok()).max().unwrap_or(1);
        let mut shell = Self {
            editor_sessions: Default::default(),
            window_role,
            input_owner,
            focus_handle,
            appearance,
            tab_order: tabs.iter().map(|t|t.id.clone()).collect(),
            last_visible_tab_order: Vec::new(),
            tab_close_batch: None,
            checking_busy_tabs: false,
            tabs,
            // Restore last persisted active tab if valid, else Vault home (`shell-015`).
            last_keyboard_workspace:initial_active_tab_id.clone(),
            previous_active_tab: None,
            closed_tab_history: Vec::new(),
            #[cfg(target_os = "macos")]
            vault_idle: Default::default(),
            active_tab_id: initial_active_tab_id,
            groups,
            ungrouped_hosts,
            active_host_id: None,
            sidebar_open,
            sidebar_motion: Default::default(),
            last_visible_tree_tokens: None,
            titlebar_drag_pending: Rc::new(Cell::new(false)),
            editor_window: None,
            closing_editor_window: false,
            source_waiting_for_editor_close: None,
            root_tabs_anim_gen: 0,
            session_log_choosers: HashMap::new(),
            pending_external_mcp_approvals: Vec::new(),
            external_mcp_always_allowed: HashSet::new(),
            next_id_seq,

            vault_nav_section: VaultNavSection::Hosts,
            vault_view_mode,
            vault_sort_mode,
            vault_search_input,
            vault_selected_tags: HashSet::new(),
            vault_selected_group_path: None,
            vault_tree_filter: None,
            vault_tree_expanded_paths,
            vault_name_subscription:None,
            vault_pending_named_group:None,
            vault_host_viewport: Default::default(),
            sidebar_host_viewport: Default::default(),
            sidebar_toolbar_layout,
            sftp_toolbar_layout,
            vault_list_focus: cx.focus_handle().tab_stop(true),
            vault_focused_item: None,
            vault_multi_select: false,
            show_sftp_tab: cx.global::<HostListPreferences>().show_sftp_tab,
            vault_selected_hosts: HashSet::new(),
            vault_dropdown: None,
            known_hosts_mounted: false,
            known_hosts_auto_imported: false,
            vault_dropdown_anchors: Default::default(),
            vault_tag_fields: None,
            vault_aside: None,
            host_editor_width: crate::model::VAULT_HOST_ASIDE_WIDTH,
            vault_toolbar_anim: ToolbarCollapseAnim::expanded(),
            vault_toolbar_anim_frame_scheduled: false,
            vault_modal: None,
            vault_import_request: None,
            vault_import_step: Default::default(),
            plugin_import: None,
            vault_import_progress: None,
            import_destination,

            parked_host_editor,
            work_editor_active: false,
            host_editor_scroll: ScrollHandle::new(),
            work_editor_opened: None,
            aside_editing_host_id: None,
            aside_editing_group_path: None,
            host_form_initial:None,
            host_copy_draft:None,
            protocol_dialog:None,
            aside_protocol: HostProtocol::Ssh,
            aside_distro: String::new(),
            aside_group: String::new(),
            plugin_host_draft: None,
            aside_icon_picker: HostIconPickerState::default(),
            aside_auth_method: "Auto",
            aside_sub_panel: None,
            aside_serial_baud: 115200,
            aside_label_input,
            aside_hostname_input,
            aside_port_input,
            aside_username_input,
            aside_password_input,
            aside_domain_input,

            local_label_input,
            local_shell_input,
            local_start_dir_input,
            local_startup_cmd_input,

            new_group_parent: None,
            new_group_input,
            vault_subpages,
            theme_transition: Default::default(),
            chrome_palette_cache: None,
            log_replays: Default::default(),
            trusted_host_keys,port_auth:Default::default(),host_probe:None,host_probe_auth:Default::default(),host_probe_cancel:None,host_agent_status:Default::default(),forward_autostart_pending:!offline && window_role == ShellWindowRole::Primary,pending_tray_forwards:Vec::new(),stopping_forwards:HashMap::new(),saved_forwards,
            sftp_state: {
                let show_hidden = settings_runtime.as_ref().is_some_and(|rt| rt.settings().sftp_show_hidden_files);
                let mut state = SftpWorkspaceState::unmounted(show_hidden);
                if let Some(rt) = &settings_runtime { sftp_actions::load_display(&mut state, rt); }
                match saved_transfers { Ok(items) => state.transfers=items, Err(e) => state.status_banner=Some(e.to_string()) }
                if let Some(width) = settings_runtime.as_ref()
                    .and_then(|rt| rt.local_ui::<f32>(crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY))
                {
                    state.transfer_child_name_width = width.clamp(
                        crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_MIN_W,
                        crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_MAX_W,
                    );
                }
                if let Some(vault) = &vault_runtime {
                    state.load_host_bookmarks(&vault.payload().hosts);
                }
                if let Some(settings) = &settings_runtime {
                    state.sync_global_bookmarks_from_domain(&settings.settings().sftp_global_bookmarks);
                }
                state
            },
            editor_state: {
                let mut state = CodeEditorState::default();
                state.word_wrap = settings_runtime
                    .as_ref()
                    .map(|s| s.settings().editor_word_wrap)
                    .unwrap_or(state.word_wrap);
                state
            },
            side_panel_state,
            tabs_scroll_handle: ScrollHandle::new(),
            active_tab_scroll: Default::default(),
            desktop_drop: None,
            workspace_add_dialog: None,
            quick_switcher_open: false,
            quick_switcher_previous_focus: None,
            pending_cwd_persist: None,
            restored_workspaces,
            local_sessions,
            quick_shells:Vec::new(),
            quick_switcher_input,
            quick_switcher_selected: 0,
            quick_switcher_keyboard_nav: true,
            quick_switcher_pointer: None,
            quick_switcher_scroll: ScrollHandle::new(),
            quick_connect: QuickConnectState::default(),
            quick_connect_domain_input,
            quick_connect_ports,
            transient_hosts,selected_protocol_ports,
            quick_connect_endpoint_input,
            quick_connect_username_input,
            quick_connect_password_input,
            quick_controls,
            tab_overflow: crate::chrome::overlays::TabOverflowMenu::new(cx),
            top_bar_popover: None,
            transfer_bucket: TransferBucket::All,
            transfer_expanded: Default::default(),
            transfer_show_background: false,
            transfer_trigger_bounds: Default::default(),
            sync_trigger_bounds: Default::default(),
            tab_context_menu: None,
            workspace_tab_ids,
            session_name_dialog: None,
            host_context_menu: None,
            app_locked,
            startup_landing: Default::default(),
            pending_deep_links: if !offline && window_role == ShellWindowRole::Primary
                && std::env::var_os("NETCATTY_UI_TEST_PROFILE").is_none()
            {
                deep_link::startup_intents()
            } else {
                Vec::new()
            },
            app_lock_presented: app_locked,
            last_auto_prompted_lock_epoch: None,
            app_lock_input,
            app_lock_focus,
            app_lock_state,
            app_lock_runtime,
            system_auth_provider,
            terminal_popups: terminal_popup::TerminalPopupRegistry::new(),
            pending_quit_transfers_count: None,
            transfers_confirmed_force_close: false,
            is_quitting: false,
            last_settings_mtime,
            pending_delete_hosts: None,
            pending_ai_selections: HashMap::new(),
            vault_runtime,
            settings_runtime,
            sync_runtime,
            sync_recovery: None,
            auto_sync_prefs: None,
            // Wayland without xdg_toplevel.suspended never reports Hidden. Retire
            // the legacy activation fallback once this window proves it can.
            sync_activation_fallback: window_role == ShellWindowRole::Primary
                && cx.compositor_name() == "Wayland" && window.is_visible(),
            pending_sync: Default::default(),
            workspace_controller,
            command_history,
            sftp_controller,
            rdp_vnc_controller,
            desktop_targets,
            desktop_log_ids:HashMap::new(),
            desktop_capture_files:Vec::new(),
            remote_fullscreen: Default::default(),
            desktop_playback_entered_fullscreen:false,
            system_desktop: Default::default(),
            sidepanel_controller: None,
            plugin_prompts:Default::default(),
            plugin_tab_ids:Vec::new(),
            sftp_local_loaded: false,
            sidebar_files:Default::default(),
            editor_reads: HashMap::new(),
            editor_open_request: None,
            editor_close_owner: None,
            browser_address_input,
            host_browsers: Default::default(),
            script_runner,
            script_dialogs: Default::default(),
            recording_save: None,
            paste_confirmation:None,
            terminal_screen_exports:Default::default(),
            quick_script_editor: None,
            script_library: Default::default(),
            cwd_probe_policies: HashMap::new(),
            script_triggers,
            script_recorder,
            active_script_handles: HashMap::new(),
            connect_runs: HashMap::new(),
            session_activity: HashSet::new(),
            osc_notification_limiter: Default::default(),
            open_external_url: None,
            catty_opened_sessions,
            catty_reconnect_budget: Default::default(),
            #[cfg(target_os = "linux")]
            x11_window_id: crate::main_window::window_x11_xid(window),
            _subscriptions: subscriptions,
            input_subscriptions,
        };
        if !offline && !pending {
            shell.start_window_services(window, cx);
        }
        shell
    }

}
