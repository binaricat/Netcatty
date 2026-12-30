use super::*;

struct NavigationBindings;
impl Global for NavigationBindings {}

enum SettingsBgRequest {
    TempDirMetrics(u64),
    LocalBackups { can_restore: bool, generation: u64 },
}

struct SettingsBgHub {
    tx: async_channel::Sender<SettingsBgRequest>,
    temp_dir_gen: Arc<std::sync::atomic::AtomicU64>,
    backups_gen: Arc<std::sync::atomic::AtomicU64>,
}

static SETTINGS_BG_HUBS: std::sync::LazyLock<
    parking_lot::Mutex<HashMap<gpui_kit::WindowId, SettingsBgHub>>,
> = std::sync::LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

fn merge_restored_sync_provider(
    existing: &mut CloudProviderState,
    initial_creds: &SyncProviderCredentials,
    restored: CloudProviderState,
) {
    if existing.connected || existing.busy || existing.last_error.is_some() {
        return;
    }
    if restored.connected {
        if existing.creds != *initial_creds {
            return;
        }
        existing.creds = restored.creds;
        existing.connected = true;
        existing.account = restored.account;
        existing.missing_slot = restored.missing_slot;
        existing.last_error = restored.last_error;
    } else if restored.last_error.is_some() || restored.missing_slot.is_some() {
        if restored.account.is_some() {
            existing.account = restored.account;
        }
        if restored.missing_slot.is_some() {
            existing.missing_slot = restored.missing_slot;
        }
        existing.last_error = restored.last_error;
    }
}

pub(super) fn request_temp_dir_metrics_refresh(window_id: gpui_kit::WindowId) {
    if let Some(hub) = SETTINGS_BG_HUBS.lock().get(&window_id) {
        let generation = hub
            .temp_dir_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        let _ = hub.tx.try_send(SettingsBgRequest::TempDirMetrics(generation));
    }
}

pub(super) fn ensure_temp_dir_metrics_loaded(window_id: gpui_kit::WindowId) {
    if let Some(hub) = SETTINGS_BG_HUBS.lock().get(&window_id) {
        if hub
            .temp_dir_gen
            .compare_exchange(
                0,
                1,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
        {
            let _ = hub.tx.try_send(SettingsBgRequest::TempDirMetrics(1));
        }
    }
}

fn request_local_backups_reload(window_id: gpui_kit::WindowId, can_restore: bool) {
    if let Some(hub) = SETTINGS_BG_HUBS.lock().get(&window_id) {
        let generation = hub
            .backups_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1;
        let _ = hub.tx.try_send(SettingsBgRequest::LocalBackups {
            can_restore,
            generation,
        });
    }
}

impl SettingsWindowView {
    pub fn new(
        owner:Entity<crate::shell::NetcattyShell>, initial_lock:crate::shell::LockScreenSnapshot,
        appearance: Entity<AppearanceStore>,
        settings_runtime:Option<SettingsRuntime>,
        vault_runtime:Option<VaultRuntime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input_owner = window.window_handle().window_id();
        let mut subscriptions = vec![tab_ai::attach_provider_store(cx)];
        subscriptions.push(cx.subscribe(&owner, Self::update_proxy_choices));
        subscriptions.push(cx.observe_global::<crate::shell::LastReleaseCheck>(|_,cx|cx.notify()));
        subscriptions.push(cx.observe_global::<crate::shell::AvailableUpdateState>(|view,cx|{
            view.sync_release_notice(cx);
        }));
        subscriptions.push(watch_desktop_appearance(&appearance, window, cx));
        use crate::chrome::side_panel::state::ChatPermissionChanged;
        subscriptions.push(cx.observe_global::<ChatPermissionChanged>(|view,cx|{
            let change=cx.global::<ChatPermissionChanged>();
            if view.settings_runtime.as_ref().is_some_and(|s|s.root_dir()==change.0) {
                view.state.ai_permission_mode=change.1;
                cx.notify();
            }
        }));
        subscriptions.push(cx.observe_global::<sync_overview::MirrorsChecked>(|view, cx| {
            let result = cx.global::<sync_overview::MirrorsChecked>();
            if view.settings_runtime.as_ref().is_none_or(|s| s.root_dir() != result.0) {
                return;
            }
            super::sync_feedback::update_mirrors(
                &mut view.state, result, crate::chrome::i18n::Messages::current(cx),
            );
            cx.notify();
        }));
        subscriptions.push(cx.observe_global::<sync_overview::VaultSyncApplied>(|view,cx|{
            let Some(current)=view.settings_runtime.as_ref() else{return};
            let dir=&cx.global::<sync_overview::VaultSyncApplied>().0;
            if current.root_dir()!=dir {return;}
            let Ok(latest)=SettingsRuntime::open_in_dir(dir.clone()) else{return};
            let before=&current.settings().ai;
            let after=&latest.settings().ai;
            if before.providers!=after.providers || before.active_provider_id!=after.active_provider_id
                || before.active_model_id!=after.active_model_id {
                tab_ai::invalidate_providers(cx.entity_id());
            }
            if before.extras.get("webSearchConfig")!=after.extras.get("webSearchConfig") {
                view.search_form=None;
            }
            if latest.settings()!=current.settings(){
                hydrate_state_from_runtime(&mut view.state,&latest);
                hydrate_appearance_from_runtime(&view.appearance,&latest,cx);
            }
            // Verified mirrors rotate local credential slots even when AppSettings is unchanged.
            view.settings_runtime=Some(latest);
            view.reload_local_backups();
            cx.notify();
        }));
        subscriptions.push(cx.observe_global::<sync_overview::VaultBackupsChanged>(|view,cx|{
            view.reload_local_backups();
            cx.notify();
        }));
        subscriptions.push(cx.observe_window_activation(window,|this,window,cx|{
            if window.is_window_active(){
                this.appearance.update(cx,|s,cx|{s.refresh_high_contrast(cx);s.sync_custom_themes_from_disk(cx);});
                permission_grants::invalidate_sync_cooldown(this.input_owner);
                ai_privacy::invalidate_sync_cooldown(this.input_owner);
            }
        }));

        subscriptions.push(crate::theme::AppearanceStore::observe_window_opacity(&appearance, window, cx));

        subscriptions.push(cx.observe_in(
            &appearance,
            window,
            |this, appearance, _, cx| {
                this.theme_pack_picker.drop_stale_preview(appearance.read(cx));
            },
        ));

        if !cx.has_global::<NavigationBindings>() {
            cx.bind_keys(["tab", "shift-tab"].map(|key|
                KeyBinding::new(key, NoAction, Some("SettingsNavigation"))
            ));
            cx.set_global(NavigationBindings);
        }
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let checkpoints_dir = settings_runtime.as_ref().map(|s|s.root_dir().to_owned())
            .or_else(||vault_runtime.as_ref().map(|v|v.root_dir().to_owned()))
            .unwrap_or_else(||netcatty_domain::profile_directory::profile_directory().unwrap_or_else(|| "netcatty-gpui".into())).join("checkpoints");
        let sync_runtime = SyncRuntime::shared(checkpoints_dir);
        let load_plugins = || {
            let root=settings_runtime.as_ref().map(|s|s.root_dir());
            crate::runtime::plugin_host_views::controller(root,cx)
                .or_else(||LiveSidePanelController::for_settings_profile(root).ok().map(Arc::new))
        };
        #[cfg(all(test, feature="ui-tests"))]
        let sidepanel_controller = (!crate::shell::offline_test_window(cx)).then(load_plugins).flatten();
        #[cfg(not(all(test, feature="ui-tests")))]
        let sidepanel_controller = load_plugins();
        let mut state = SettingsState::default();
        #[cfg(all(target_os = "linux", not(test)))]
        {
            state.ssh_handler_registered = crate::linux_ssh::is_default().unwrap_or(false);
        }
        state.interface_font_family=appearance.read(cx).ui_font_family.to_string();
        let saved_cloud_connections = settings_runtime
            .as_ref()
            .map(crate::runtime::cloud_connections::list)
            .unwrap_or_default();
        #[cfg(test)]
        if !saved_cloud_connections.is_empty() {
            sync_overview::restore(&mut state, settings_runtime.as_ref(), vault_runtime.as_ref());
        }
        #[cfg(not(test))]
        let pending_sync_restore: Option<(PathBuf, VaultRuntime)> =
            if !saved_cloud_connections.is_empty() {
                for (id, connection) in &saved_cloud_connections {
                    if netcatty_domain::models::is_plugin_cloud_provider_id(id)
                        && !state.sync_providers.iter().any(|p| p.id == *id)
                    {
                        state
                            .sync_providers
                            .push(CloudProviderState::unavailable(id, &connection.name));
                    }
                }
                settings_runtime
                    .as_ref()
                    .zip(vault_runtime.as_ref())
                    .and_then(|(sr, vr)| Some((sr.root_dir().to_path_buf(), vr.reopen().ok()?)))
            } else {
                None
            };
        if let Ok(rt) = sync_runtime.try_lock() {
            let st = rt.state();
            state.sync_master_key_configured = st.master_key_config.is_some();
            state.sync_strategy = st.strategy;
            state.sync_local_version = st.local_version;
            state.sync_local_updated_at_ms = st.local_updated_at_ms;
            state.sync_remote_version = st.remote_version;
            state.sync_remote_updated_at_ms = st.remote_updated_at_ms;
            state.sync_blocked_finding = st.last_blocked_finding.clone();
        }
        if let Some(sr) = settings_runtime.as_ref() {
            hydrate_state_from_runtime(&mut state, sr);
            hydrate_appearance_from_runtime(&appearance, sr, cx);
        }

        use gpui_kit::component::input::{InputEvent,InputState};
        let initial_startup_delay = settings_runtime.as_ref().map_or(600, |rt| rt.settings().terminal_settings.startup_command_delay_ms);
        let terminal_limit_fields = terminal_limits::fields(&state,settings_runtime.as_ref(),&mut subscriptions,window,cx);
        let scrollback_field = terminal_scrollback::field(state.terminal_scrollback, &mut subscriptions, window, cx);
        let startup_delay_field = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(initial_startup_delay.to_string(), window, cx);
            input
        });
        subscriptions.push(cx.subscribe_in(&startup_delay_field, window, |view, input, event, window, cx| {
            if !matches!(event, InputEvent::Change | InputEvent::Blur | InputEvent::PressEnter { .. }) { return; }
            let Some(runtime) = view.settings_runtime.as_mut() else { return; };
            let draft = input.read(cx).value();
            let previous = runtime.settings().terminal_settings.startup_command_delay_ms;
            let value = draft.parse::<u32>().ok().filter(|ms| *ms <= 10_000);
            if let Some(ms) = value {
                if ms != previous {
                    if let Err(error) = runtime.update_settings(|s| s.terminal_settings.startup_command_delay_ms = ms) {
                        crate::chrome::overlays::toast_error(error.to_string(), None);
                    }
                }
            } else {
                input.update(cx, |input,cx| input.set_value(previous.to_string(), window,cx));
            }
        }));
        let terminal = settings_runtime.as_ref().map(|rt| &rt.settings().terminal_settings);
        let keepalive_fields = [
            (true, terminal.map_or(30, |s| s.keepalive_interval), 0..=3600),
            (false, terminal.map_or(10, |s| s.keepalive_count_max), 1..=100),
        ].map(|(interval, initial, range)| {
            let field = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(initial.to_string(), window, cx);
                input
            });
            subscriptions.push(cx.subscribe_in(&field, window, move |view, field, event, window, cx| {
                if !matches!(event, InputEvent::Change) { return; }
                let Some(runtime) = view.settings_runtime.as_mut() else { return; };
                let current = &runtime.settings().terminal_settings;
                let previous = if interval {current.keepalive_interval} else {current.keepalive_count_max};
                let raw = field.read(cx).value();
                let next = crate::ui_bridge::bounded_integer_edit(&raw, previous, &range, true);
                let mut accepted = next;
                if next != previous {
                    if let Err(error) = runtime.update_settings(|settings| {
                        if interval { settings.terminal_settings.keepalive_interval = next; }
                        else { settings.terminal_settings.keepalive_count_max = next; }
                    }) {
                        crate::chrome::overlays::toast_error(error.to_string(), None);
                        accepted = previous;
                    }
                }
                if raw.as_str() != accepted.to_string() {
                    field.update(cx, |input, cx| input.set_value(accepted.to_string(), window, cx));
                }
            }));
            field
        });
        let reconnect_interval_field = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(state.terminal_auto_reconnect_interval.to_string(), window, cx);
            input
        });
        subscriptions.push(cx.subscribe_in(&reconnect_interval_field, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                view.commit_reconnect_interval(window, cx);
                if matches!(event, InputEvent::PressEnter { .. }) {
                    window.focus(&view.focus_handle, cx);
                }
            }
        }));
        subscriptions.push(cx.observe(&owner, |view, shell, cx| {
            view.external_mcp_approvals = shell.read(cx).pending_external_mcp_approvals_snapshot();
            cx.notify();
        }));
        {
            let owner_weak = owner.downgrade();
            let this_weak = cx.entity().downgrade();
            window.defer(cx, move |_, cx| {
                let Some(shell) = owner_weak.upgrade() else { return };
                let approvals = shell.read(cx).pending_external_mcp_approvals_snapshot();
                if !approvals.is_empty() {
                    let _ = this_weak.update(cx, |view, cx| {
                        view.external_mcp_approvals = approvals;
                        cx.notify();
                    });
                }
            });
        }
        let mut view = Self {
            input_owner: input_owner,
            shell_ui:Default::default(),
            settings_focus:keyboard::Focus::new(cx),
            scroll_pane_overflow: Rc::new(Cell::new(None)),
            toast_hub_started: false,
            shift_enter_field: None,
            word_separators_field: None,
            terminal_limit_fields,
            scrollback_field,
            paste_threshold_field: None,
            keepalive_fields,
            reconnect_interval_field,
            startup_delay_field,
            plugin_settings_owner: owner.downgrade(),
            external_mcp_approvals: Vec::new(),
            lock_screen:crate::shell::SecondaryWindowLock::new(owner.clone(),initial_lock,window,cx),
            interface_font_picker:cjk_font::Picker::new(cjk_font::Field::Interface,&state,window,cx),
            notes_font_picker:cjk_font::Picker::new(cjk_font::Field::Notes,&state,window,cx),
            primary_font_picker:cjk_font::Picker::new(cjk_font::Field::Primary,&state,window,cx),
            cjk_picker:cjk_font::Picker::new(cjk_font::Field::Fallback,&state,window,cx),
            installed_font_families: Vec::new(),
            focus_handle,
            ai_privacy_error_focus: cx.focus_handle(),
            ai_privacy_confirm_discard: false,
            mcp_focus: tab_ai::external_mcp::DialogFocus::new(cx),
            ai_privacy_opener_focus: cx.focus_handle(),
            appearance,
            active_tab: SettingsTab::Application,
            search_results: Default::default(),
            search_opener: cx.focus_handle(),
            nav_focus: cx.focus_handle(),
            nav_scroll: ScrollHandle::new(),
            search_expanded: false,
            search_active_index: 0,
            highlighted_anchor_id: None,
            mcp_http_copy_failed: false,
            mcp_block_copy_failed: None,
            mcp_copy_feedback: None,
            open_select_id: None,
            select_triggers: Default::default(),
            select_options: Vec::new(),
            select_scroll: Default::default(),
            sync_history_scroll: Default::default(),
            select_active: 0,
            settings_runtime,
            pending_local_reset: None,
            proxy_choices: Self::saved_proxy_choices(vault_runtime.as_ref()),
            vault_runtime,
            sync_runtime,
            sync_plugins: Default::default(),
            sync_disconnect: None,
            sidepanel_controller,
            state,
            plugin_preferences: None,
            bg_tasks: SettingsTasks::default(),
            codex_auth: Default::default(),
            github_download_task: None,
            update_download_task: None,
            update_badge_timer: None,
            credential_check: false,
            credential_availability: None,
            theme_pack_picker: Default::default(),
            theme_transition: Default::default(),
            displayed_palette:None,
            recording_storage:Default::default(),
            session_log_clear: Default::default(),
            plugin_removal: None,
            migration: Default::default(),
            codebuddy_editor: Default::default(),
            claude_editor: Default::default(),
            claude_open: Default::default(),
            cursor_probe: None,
            cursor_form: None,
            blocklist: None,
            search_form:None,
            title_picker:Default::default(),
            chat_storage:Default::default(),
            quick_editor:None,
            user_skills:Default::default(),
            plugin_list_revision: 0,
            local_backups_loaded: false,
            backup_controls: tab_sync::BackupControls::new(cx),
            ai_agent_probe_seen: 0,
            pending_plugin_ids: Default::default(),
            titlebar_drag_pending: Rc::new(Cell::new(false)),
            system_auth_provider: crate::shell::app_lock_system_auth::default_system_auth_provider(),
            _subscriptions: subscriptions,
        };
        let (bg_tx, bg_rx) = async_channel::unbounded::<SettingsBgRequest>();
        let temp_dir_gen = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let backups_gen = Arc::new(std::sync::atomic::AtomicU64::new(0));
        SETTINGS_BG_HUBS.lock().insert(
            input_owner,
            SettingsBgHub {
                tx: bg_tx,
                temp_dir_gen: temp_dir_gen.clone(),
                backups_gen: backups_gen.clone(),
            },
        );
        let bg_dispatcher = cx.spawn(async move |this, cx| {
            while let Ok(request) = bg_rx.recv().await {
                match request {
                    SettingsBgRequest::TempDirMetrics(generation) => {
                        let latest = temp_dir_gen.clone();
                        let Ok((dir, previous_logs)) = this.update(cx, |view, _| {
                            (view.crash_logs_dir(), view.state.crash_logs.clone())
                        }) else {
                            continue;
                        };
                        let probe = cx.background_executor().spawn(async move {
                            let info = get_temp_dir_info();
                            let bytes = netcatty_transport::ssh::diagnostics::size(&info.path.join(netcatty_transport::ssh::diagnostics::FILE_NAME));
                            (info, bytes, SettingsWindowView::list_crash_logs(dir))
                        });
                        let this = this.clone();
                        cx.spawn(async move |cx| {
                            let (info, bytes, logs) = probe.await;
                            if latest.load(std::sync::atomic::Ordering::Acquire) != generation {
                                return;
                            }
                            let _ = this.update(cx, |view, cx| {
                                // Do not undo a manual refresh or clear while the scan was running.
                                if view.state.crash_logs == previous_logs {
                                    view.state.crash_logs = logs;
                                }
                                view.state.ssh_debug_log_size = Some(bytes);
                                view.state.temp_dir_path = info.path;
                                view.state.temp_dir_is_custom = info.is_custom;
                                view.state.temp_dir_size_bytes = info.total_size;
                                view.state.temp_dir_file_count = info.file_count;
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    SettingsBgRequest::LocalBackups {
                        can_restore,
                        generation,
                    } => {
                        let latest = backups_gen.clone();
                        let prepared = this.update(cx, |view, _| {
                            let vault = view.vault_runtime.as_ref()?;
                            let root_dir = vault.root_dir().to_path_buf();
                            let reopened = can_restore.then(|| vault.reopen().ok()).flatten();
                            Some((root_dir, reopened))
                        });
                        let Ok(Some((root_dir, reopened))) = prepared else {
                            continue;
                        };
                        let probe = cx.background_executor().spawn(async move {
                            let list =
                                netcatty_domain::FileVaultStore::with_dir(root_dir).backup_history();
                            let encryption_available = match &list {
                                Ok(items) if can_restore && !items.is_empty() => {
                                    reopened.is_some_and(|v| v.local_backup_encryption_available())
                                }
                                _ => true,
                            };
                            (list, encryption_available)
                        });
                        let this = this.clone();
                        cx.spawn(async move |cx| {
                            let (list, encryption_available) = probe.await;
                            if latest.load(std::sync::atomic::Ordering::Acquire) != generation {
                                return;
                            }
                            if let Ok(list) = list {
                                let _ = this.update(cx, |view, cx| {
                                    if view.highlighted_anchor_id == Some("sync-clear-local")
                                        && view.pending_local_reset.is_none()
                                        && (view.state.backup_encryption_available != encryption_available
                                            || view.state.sync_backups.len() != list.len())
                                    {
                                        // A late backup list moves the last row after navigation.
                                        view.settings_focus.request("sync-clear-local", cx);
                                    }
                                    view.state.backup_encryption_available = encryption_available;
                                    view.state.sync_backups = list;
                                    cx.notify();
                                });
                            }
                        })
                        .detach();
                    }
                }
            }
        });
        view.bg_tasks.push(bg_dispatcher);
        #[cfg(not(test))]
        if let Some((settings_root, bg_vault)) = pending_sync_restore {
            let initial_creds: HashMap<_, _> = view.state.sync_providers
                .iter()
                .map(|p| (p.id.clone(), p.creds.clone()))
                .collect();
            let restore_bg = cx.background_executor().spawn(async move {
                let mut restored = SettingsState::default();
                if let Ok(bg_settings) = SettingsRuntime::open_in_dir(settings_root) {
                    sync_overview::restore(&mut restored, Some(&bg_settings), Some(&bg_vault));
                }
                restored.sync_providers
            });
            let restore_ui = cx.spawn(async move |this, cx| {
                let providers = restore_bg.await;
                let _ = this.update(cx, |view, cx| {
                    for restored in providers {
                        if let Some(existing) = view
                            .state
                            .sync_providers
                            .iter_mut()
                            .find(|p| p.id == restored.id)
                        {
                            if let Some(initial) = initial_creds.get(&restored.id) {
                                merge_restored_sync_provider(existing, initial, restored);
                            }
                        } else if restored.connected || restored.last_error.is_some() {
                            view.state.sync_providers.push(restored);
                        }
                    }
                    view.publish_sync_overview(cx);
                    cx.notify();
                });
            });
            view.bg_tasks.push(restore_ui);
        }
        view.refresh_system_unlock_status();
        view.restore_sync_unlock();
        view._subscriptions.push(cx.on_release(|view, cx| {
            SETTINGS_BG_HUBS.lock().remove(&view.input_owner);
            permission_grants::forget_sync_cooldown(view.input_owner);
            ai_privacy::forget_sync_cooldown(view.input_owner);
            view.save_search_before_close(cx);
        }));
        view.refresh_installed_plugins(cx);
        view.credential_availability=view.vault_runtime.as_ref().and_then(|v|v.secrets().protection_available(false));
        view.sync_release_notice(cx);
        view
    }

    pub(crate) fn refresh_system_unlock_status(&mut self) {
        let status = self.system_auth_provider.get_status();
        self.state.system_unlock_supported = status.supported;
        self.state.system_unlock_available = status.supported && status.available;
        self.state.system_unlock_label = status.label;
    }

    pub(crate) fn tokens(&self, cx: &App) -> NetcattyTokens {
        self.displayed_palette.unwrap_or_else(||self.target_tokens(cx))
    }

    pub(super) fn target_tokens(&self,cx:&App)->NetcattyTokens{
        let store=self.appearance.read(cx);
        self.theme_pack_picker.preview(store).and_then(|r|store.plugin_pack_tokens(Some(r))).unwrap_or_else(||store.tokens())
    }

    pub(super) fn select_trigger(&self, id: &str, cx: &App) -> FocusHandle {
        self.select_triggers
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    pub(super) fn toggle_keyboard_select(
        &mut self,
        id: &str,
        count: usize,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_select_popover(id, cx);
        if self.open_select_id.as_deref() == Some(id) {
            self.select_scroll = ScrollHandle::new();
            self.select_options = (0..count).map(|_| cx.focus_handle()).collect();
            self.focus_select_option(selected, window, cx);
        } else {
            window.focus(&self.select_trigger(id, cx), cx);
        }
    }

    pub(super) fn focus_select_option(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.select_options.get(index) {
            self.select_active = index;
            self.select_scroll.scroll_to_item(index);
            window.focus(handle, cx);
            cx.notify();
        }
    }

    /// Toggle a Settings select popover open/closed (second click always closes).
    pub(crate) fn toggle_select_popover(&mut self, id: &str, cx: &mut Context<Self>) {
        toggle_select_popover_id(&mut self.open_select_id, id);
        cx.notify();
    }

    /// Close all open floating dropdowns / search popover on outside click.
    pub(crate) fn close_floating_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;
        if self.open_select_id.take().is_some() {
            changed = true;
        }
        if self.search_expanded {
            self.collapse_search(window, cx);
            changed = true;
        }
        changed
    }

    /// Load real installed `.ncpkg` plugins from `LiveSidePanelController`.
    pub(crate) fn refresh_installed_plugins(&mut self, cx: &mut Context<Self>) {
        self.refresh_plugin_logs();
        let Some(sp) = self.sidepanel_controller.clone() else {
            return;
        };
        self.plugin_list_revision += 1;
        let revision = self.plugin_list_revision;
        let include_icons = self.active_tab == SettingsTab::Plugins;
        let bg = TokioRuntime::spawn(cx, async move {
            sp.plugin_host_service().list_with_thumbnails(include_icons).await
        });
        let ui_task = cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |view, cx| {
                if revision != view.plugin_list_revision {return;}
                let (list, mut icons) = match res {
                    Ok(Ok(list)) => list,
                    Ok(Err(e)) => {view.state.plugin_import_status=Some(e.to_string()); cx.notify();return;}
                    Err(e) => {view.state.plugin_import_status=Some(e.to_string()); cx.notify();return;}
                };
                {
                    view.appearance.update(cx, |store,cx|store.set_plugin_theme_catalog(&list,cx));
                    crate::runtime::plugin_host_views::sync_vault_pages(cx);
                    let locale=crate::chrome::i18n::Messages::current(cx).locale();
                    view.state.plugins = list
                        .into_iter()
                        .map(|m| LocalPluginItem {
                            has_settings: m.extras.get("declaredSettings").and_then(Value::as_array).is_some_and(|list|!list.is_empty()),
                            brand_icon: m.extras.get("brandIcon").cloned(),
                            icons: icons.remove(&m.id).unwrap_or_default().map(|bytes| bytes.map(|png| Arc::new(gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png)))),
                            id: m.id,
                            name: m.extras.get("displayName").and_then(|v|v.get(locale)).and_then(Value::as_str).map(str::to_owned).unwrap_or(m.name),
                            version: m.version,
                            publisher: m
                                .extras
                                .get("author")
                                .and_then(Value::as_str)
                                .unwrap_or("Local")
                                .to_string(),
                            description: m.description,
                            source: m.extras.get("installSource")
                                .and_then(|v| serde_json::from_value(v.clone()).ok())
                                .unwrap_or_else(netcatty_domain::plugin_market::InstalledPluginSource::local),
                            archive_sha256: m.extras.get("archiveSha256").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            manifest_sha256: m.extras.get("manifestSha256").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            permissions: m.extras.get("declaredPermissions")
                                .map(|spec|netcatty_domain::plugin_permission_panel::declared_permissions(spec).into_keys().collect())
                                .unwrap_or_else(||m.permissions.iter().map(|p|format!("{p:?}")).collect()),
                            enabled: m.enabled,
                        })
                        .collect();
                    cx.notify();
                }
            });
        });
        self.bg_tasks.push(ui_task);
    }

    pub(super) fn change_installed_plugin(&mut self, id: String, enabled: Option<bool>, cx: &mut Context<Self>) {
        let Some(controller) = self.sidepanel_controller.clone() else {return;};
        if !self.pending_plugin_ids.insert(id.clone()) {return;}
        let clear_private=self.plugin_removal.as_ref().is_some_and(|form|form.id==id && form.clear_private);
        let plugin_id=id.clone();
        let job=TokioRuntime::spawn(cx, async move {
            match enabled {
                Some(value) => controller.set_plugin_enabled(&plugin_id,value).await,
                None => controller.remove_plugin_package(&plugin_id,clear_private).await,
            }
        });
        let task=cx.spawn(async move |this,cx| {
            let result=job.await;
            let _=this.update(cx,|view,cx|{
                view.pending_plugin_ids.remove(&id);
                view.state.plugin_import_status=match result {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error.to_string()),
                    Err(error) => Some(error.to_string()),
                };
                if enabled.is_none() {
                    if let Some(error)=view.state.plugin_import_status.clone() {
                        if let Some(form)=view.plugin_removal.as_mut() {form.error=Some(error);}
                    } else {
                        view.plugin_removal=None;
                        if view.state.plugin_market.selected_installed_plugin_id.as_deref() == Some(id.as_str()) {
                            view.state.plugin_market.selected_installed_plugin_id = None;
                        }
                    }
                }
                view.refresh_installed_plugins(cx);
                cx.notify();
            });
        });
        self.bg_tasks.push(task);
    }

    pub(super) fn choose_plugin_package(&mut self, cx: &mut Context<Self>) {
        let labels = crate::chrome::i18n::Messages::current(cx);
        let response=cx.prompt_for_paths(PathPromptOptions {
            files:true, directories:false, multiple:false, prompt:Some(labels.text("settings.plugins.manager.import").into()),
        });
        let task=cx.spawn(async move |this,cx|{
            match response.await {
                Ok(Ok(Some(paths))) => if let Some(path)=paths.into_iter().next() {
                    let _=this.update(cx,|view,cx| view.install_plugin_from_path(path,cx));
                },
                Ok(Err(e)) => {let _=this.update(cx,|view,cx|{view.state.plugin_import_status=Some(e.to_string()); cx.notify();});}
                _ => {}
            }
        });
        self.bg_tasks.push(task);
    }

    pub(crate) fn begin_package_download(
        &mut self,
        url: String,
        sha256: Option<String>,
        size: u64,
        file_name: String,
        install_when_done: bool,
        cx: &mut Context<Self>,
    ) {
        let safe: String = file_name
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') { ch } else { '-' })
            .collect();
        let dest = std::env::temp_dir().join(format!("netcatty-download-{}-{safe}", uuid::Uuid::new_v4()));
        let epoch = if install_when_done {
            self.state.github_download_percent = Some(0);
            self.state.plugin_import_status = Some(format!("Downloading {safe}…"));
            self.state.github_download_epoch = self.state.github_download_epoch.wrapping_add(1);
            self.state.github_download_epoch
        } else {
            self.state.update_download.phase = netcatty_domain::release_check::UpdatePhase::Downloading;
            self.state.update_download.percent = 0;
            self.state.update_status = Some(format!("Downloading {safe}…"));
            0
        };
        cx.notify();
        // Bind completion to the original update offer, not a later UI state.
        let expected_update = (!install_when_done && self.state.update_manual_install.is_some())
            .then(|| (self.state.update_asset.clone(), self.state.update_manual_install.clone()));
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        let progress_worker = progress.clone();
        let dest_worker = dest.clone();
        #[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
        let source = cx.try_global::<crate::runtime::app_update::Loopback>().cloned();
        #[cfg(all(not(test), feature = "signed-update-probe", target_os = "macos"))]
        let source = crate::upgrade_startup::probe::signed::source();
        let worker = TokioRuntime::spawn(cx, async move {
            #[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
            if !install_when_done && crate::runtime::app_update::native_lab::active() {
                return crate::runtime::app_update::native_lab::download(
                    url, dest_worker, size, sha256, progress_worker,
                ).await;
            }
            #[cfg(all(any(test, feature = "signed-update-probe"), feature = "ui-tests", target_os = "macos"))]
            if let Some(source) = source.filter(|_| !install_when_done) {
                return source.download(url, dest_worker, size, sha256).await;
            }
            download_with_reqwest(url, dest_worker, size, sha256, install_when_done, progress_worker).await
        });
        let bridge = cx.spawn(async move |view, cx| {
            let mut worker = std::pin::pin!(worker);
            let joined = loop {
                let timer = cx.background_executor().timer(std::time::Duration::from_millis(200));
                tokio::select! {
                    joined = &mut worker => break joined,
                    _ = timer => {}
                }
                let percent = progress.load(std::sync::atomic::Ordering::Relaxed);
                let _ = view.update(cx, |view, cx| {
                    if install_when_done {
                        if view.state.github_download_epoch != epoch {
                            return;
                        }
                        view.state.github_download_percent = Some(percent);
                    } else {
                        let transferred = size.saturating_mul(percent as u64) / 100;
                        view.state.update_download.progress(percent as f64, 0, transferred, size);
                    }
                    cx.notify();
                });
            };
            let _ = view.update(cx, |view, cx| {
                if install_when_done && view.state.github_download_epoch != epoch {
                    return;
                }
                let error = match joined {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error),
                    Err(error) => Some(error.to_string()),
                };
                if let Some(error) = error {
                    if install_when_done {
                        view.state.github_download_percent = None;
                        view.state.plugin_import_status = Some(format!("Download failed: {error}"));
                    } else {
                        view.state.update_download.fail(error.clone());
                        view.state.update_status = Some(format!("Update download failed: {error}"));
                    }
                    cx.notify();
                    return;
                }
                if install_when_done {
                    view.state.github_download_percent = None;
                    view.state.github_install_open = false;
                    view.state.github_install_accepted = false;
                    view.install_plugin_from_path(dest, cx);
                } else {
                    if let Some((asset, manual)) = expected_update.as_ref() {
                        if view.state.update_asset.as_ref() != asset.as_ref()
                            || &view.state.update_manual_install != manual
                            || !view.state.update_asset.as_ref().is_some_and(|asset| {
                                crate::runtime::app_update::selection_current(asset, view.state.update_manual_install.as_ref())
                            })
                        {
                            view.invalidate_update_selection(cx);
                            return;
                        }
                    }
                    view.state.update_download.downloaded();
                    view.state.update_package = Some(dest.clone());
                    view.state.update_status = Some(crate::chrome::i18n::Messages::current(cx)
                        .text("settings.update.readyToInstall").to_owned());
                }
                cx.notify();
            });
        });
        if install_when_done {
            self.github_download_task = Some(bridge);
        } else {
            self.update_download_task = Some(bridge);
        }
    }

    pub(crate) fn cancel_github_download(&mut self, cx: &mut Context<Self>) {
        self.state.github_download_epoch = self.state.github_download_epoch.wrapping_add(1);
        self.state.github_download_percent = None;
        self.state.github_install_open = false;
        self.state.github_install_accepted = false;
        self.state.plugin_market.github_preparing = false;
        self.discard_github_review_file_only();
        self.github_download_task = None;
        cx.notify();
    }

    pub(super) fn install_plugin_from_path(&mut self, path:PathBuf, cx:&mut Context<Self>) {
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ncpkg")) {
            self.state.plugin_import_status=Some("Choose a .ncpkg package.".into());
            cx.notify();
            return;
        }
        let Some(sp) = self.sidepanel_controller.clone() else {
            self.state.plugin_import_status =
                Some("Plugin host runtime is unavailable.".to_string());
            cx.notify();
            return;
        };
        self.state.plugin_import_status = Some(format!("Installing {}…",path.display()));
        cx.notify();
        let bg = TokioRuntime::spawn(cx, async move { sp.install_official_package(&path).await });
        let ui_task = cx.spawn(async move |this, cx| {
            let res = bg.await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(Ok(manifest)) => {
                        view.state.plugin_market.selected_installed_plugin_id = Some(manifest.id.clone());
                        view.state.plugin_import_status =
                            Some(format!("Installed {} v{}", manifest.name, manifest.version));
                        view.state.plugins_view = PluginsSubView::Installed;
                        view.refresh_installed_plugins(cx);
                    }
                    Ok(Err(err)) => {
                        view.state.plugin_import_status = Some(format!("Install failed: {err}"));
                    }
                    Err(join_err) => {
                        view.state.plugin_import_status =
                            Some(format!("Install task failed: {join_err}"));
                    }
                }
                cx.notify();
            });
        });
        self.bg_tasks.push(ui_task);
    }

    pub(crate) fn publish_terminal_text_options(&mut self, cx: &mut Context<Self>) {
        let options = netcatty_terminal::themes::typography::TerminalTextOptions {
            fallback_font: self.state.terminal_cjk_font.clone(),
            bold_weight: parse_font_weight_number(self.state.terminal_font_weight_bold, 700),
            smoothing: self.state.terminal_font_smoothing,
            ligatures: self.state.terminal_font_ligatures,
            bold_as_bright: self.state.terminal_bold_as_bright,
            line_padding: self.state.terminal_line_padding as f32,
            minimum_contrast:self.state.terminal_minimum_contrast,
            cursor_shape:netcatty_terminal::engine::CursorShape::parse(self.state.terminal_cursor_style),
            cursor_blink:self.state.terminal_cursor_blink,
            cursor_width:self.state.terminal_cursor_width,
            highlight_cursor_line:self.state.terminal_highlight_cursor_line,
        };
        self.appearance
            .update(cx, |s, cx| s.set_terminal_text_options(options, cx));
    }

    pub(super) fn commit_reconnect_interval(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.terminal_auto_reconnect { return; }
        let draft = self.reconnect_interval_field.read(cx).value();
        let seconds = netcatty_domain::models::normalize_ssh_reconnect_interval(draft.parse().ok()) as u16;
        let canonical = seconds.to_string();
        if draft.as_ref() != canonical {
            self.reconnect_interval_field.update(cx, |field, cx| field.set_value(canonical, window, cx));
        }
        if self.state.terminal_auto_reconnect_interval != seconds {
            self.state.terminal_auto_reconnect_interval = seconds;
            self.save_terminal_input_preferences(cx);
        }
    }

    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn reconnect_interval_draft(&self, cx: &App) -> String {
        self.reconnect_interval_field.read(cx).value().to_string()
    }

    /// Persist ALL appearance + settings fields atomically into `SettingsRuntime` (`settings.json`).
    pub(super) fn save_terminal_input_preferences(&mut self, cx: &mut Context<Self>) {
        self.persist_settings(cx);
        if let Some(runtime) = &self.settings_runtime {
            netcatty_terminal::input::KeyboardPreferences::from(
                &runtime.settings().terminal_settings,
            )
            .publish(cx);
            netcatty_terminal::input::PastePreferences::from(&runtime.settings().terminal_settings).publish(cx);
        netcatty_terminal::view::PasswordAssistMode::publish((&runtime.settings().terminal_settings).password_prompt_assist.as_str(),cx);
            netcatty_terminal::session_title::Mode::parse(&runtime.settings().terminal_settings.dynamic_tab_title_mode).publish(cx);
            netcatty_terminal::input::ForcePromptNewLine(runtime.settings().terminal_settings.force_prompt_new_line).publish(cx);
            netcatty_terminal::input::ScrollPreferences::from(&runtime.settings().terminal_settings).publish(cx);
            netcatty_terminal::view::HiddenTabs::publish(&runtime.settings().terminal_settings, cx);
            netcatty_terminal::input::MousePreferences::from(&runtime.settings().terminal_settings)
                .publish(cx);
        }
        cx.notify();
    }

    pub(super) fn reload_local_backups(&mut self) {
        if self.vault_runtime.is_none() {
            return;
        }
        // Listing metadata needs no key. Only check the key for a visible restore action.
        let can_restore = self.active_tab == SettingsTab::SyncCloud
            && self.state.sync_master_key_unlocked
            && self.state.sync_sub_tab == SyncSubTab::Status;
        self.local_backups_loaded = can_restore;
        request_local_backups_reload(self.input_owner, can_restore);
    }

    #[cfg(test)]
    /// Locks the master key. Electron's dashboard has no lock control, so no surface renders
    /// this action; it stays for callers that need it.
    pub(crate) fn lock_master_key(&mut self, cx: &mut Context<Self>) {
        let Ok(mut runtime) = self.sync_runtime.try_lock() else {
            self.state.sync_last_status = "Sync in progress".into();
            cx.notify();
            return;
        };
        let forgotten = runtime.lock_master_key();
        drop(runtime);
        self.migration = Default::default();
        self.state.sync_master_key_unlocked = false;
        self.state.sync_last_status = if forgotten {
            "Master key locked".to_string()
        } else {
            crate::chrome::i18n::Messages::current(cx).text("cloudSync.unlock.forgetFailed").into()
        };
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{CloudProviderState, merge_restored_sync_provider};

    fn hydrated_provider() -> CloudProviderState {
        let mut provider = CloudProviderState::unavailable("webdav", "WebDAV");
        provider.creds.webdav_url = "http://example.invalid/dav".into();
        provider.creds.webdav_username = "alice".into();
        provider.creds.s3_endpoint = "https://store.invalid".into();
        provider.creds.s3_bucket = "draft-bucket".into();
        provider
    }

    #[test]
    fn failed_restore_preserves_hydrated_drafts_and_user_edits() {
        for edited in [false, true] {
            let mut existing = hydrated_provider();
            let initial = existing.creds.clone();
            if edited {
                existing.creds.webdav_username = "local-edit".into();
                existing.creds.s3_bucket = "edited-bucket".into();
            }
            let expected = existing.creds.clone();
            let mut restored = CloudProviderState::unavailable("webdav", "WebDAV");
            let error = netcatty_domain::DomainError::SavedWebDavRequiresHttps.to_string();
            restored.last_error = Some(error.clone());
            restored.missing_slot = Some("saved-slot".into());
            restored.account = Some("alice@example.invalid".into());

            merge_restored_sync_provider(&mut existing, &initial, restored);

            assert!(existing.creds == expected);
            assert!(!existing.connected);
            assert_eq!(existing.last_error, Some(error));
            assert_eq!(existing.missing_slot.as_deref(), Some("saved-slot"));
            assert_eq!(existing.account.as_deref(), Some("alice@example.invalid"));
        }
    }

    #[test]
    fn missing_restore_leaves_the_provider_untouched() {
        let mut existing = hydrated_provider();
        existing.account = Some("draft-account".into());
        existing.missing_slot = Some("draft-slot".into());
        let initial = existing.creds.clone();
        let restored = CloudProviderState::unavailable("webdav", "WebDAV");

        merge_restored_sync_provider(&mut existing, &initial, restored);

        assert!(existing.creds == initial);
        assert!(!existing.connected && !existing.busy && existing.last_error.is_none());
        assert_eq!(existing.account.as_deref(), Some("draft-account"));
        assert_eq!(existing.missing_slot.as_deref(), Some("draft-slot"));
    }

    #[test]
    fn successful_current_restore_replaces_credentials() {
        let mut existing = hydrated_provider();
        let initial = existing.creds.clone();
        let mut restored = hydrated_provider();
        restored.connected = true;
        restored.creds.webdav_url = "https://example.invalid/dav".into();
        restored.creds.webdav_password = "saved-password".into();
        restored.account = Some("saved-account".into());
        let expected = restored.creds.clone();

        merge_restored_sync_provider(&mut existing, &initial, restored);

        assert!(existing.creds == expected);
        assert!(existing.connected);
        assert_eq!(existing.account.as_deref(), Some("saved-account"));
        assert!(existing.last_error.is_none());
    }

    #[test]
    fn successful_restore_does_not_overwrite_a_local_user_edit() {
        let mut existing = hydrated_provider();
        let initial = existing.creds.clone();
        existing.creds.webdav_url = "https://edited.invalid/dav".into();
        let expected = existing.creds.clone();
        let mut restored = hydrated_provider();
        restored.connected = true;
        restored.creds.webdav_password = "saved-password".into();
        restored.account = Some("saved-account".into());

        merge_restored_sync_provider(&mut existing, &initial, restored);

        assert!(existing.creds == expected);
        assert!(!existing.connected);
        assert!(existing.account.is_none() && existing.last_error.is_none());
    }
}
