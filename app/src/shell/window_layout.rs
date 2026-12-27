use super::*;

impl NetcattyShell {
    #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
    pub(crate) fn probe_settings(&self, cx: &mut Context<Self>) -> AnyWindowHandle {
        let handle = open_or_focus_settings_window(
            self.settings_profile(), cx.entity(), None, self.appearance.clone(),
            self.settings_runtime.as_ref(), None, cx,
        ).unwrap();
        use crate::chrome::settings::{show_settings_tab, SettingsTab};
        show_settings_tab(handle, SettingsTab::System, cx);
        handle
    }

    pub(crate) fn auto_update_enabled_in_settings(&self) -> bool {
        self.settings_runtime.as_ref().is_none_or(|sr| {
            SettingsRuntime::open_in_dir(sr.root_dir().into()).is_ok_and(|disk|disk.automatic_updates())
        })
    }

    pub(crate) fn schedule_startup_update_check(&mut self, cx: &mut Context<Self>) {
        // Private lab drives the real Settings manual check, never the public feed.
        #[cfg(all(target_os = "macos", feature = "native-successor-lab"))]
        if crate::runtime::app_update::native_lab::active() { return; }
        let current=env!("CARGO_PKG_VERSION");
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        let current = if crate::upgrade_startup::probe::event("schedule") { "1.0.0" } else { current };
        if current.is_empty() || current=="0.0.0" {return;}
        let epoch=ReleaseCheckEpoch::begin(cx);
        if !self.prepare_startup_check(current,crate::runtime::settings_runtime::release_cache::now_ms(),cx) {
            return;
        }
        cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(8))
                .await;
            let should_check = owner
                .read_with(cx, |shell, cx| epoch.current(cx) && shell.auto_update_enabled_in_settings())
                .unwrap_or(false);
            if !should_check {
                return;
            }
            #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
            crate::upgrade_startup::probe::event("request");
            let job = cx.update(|cx| {
                TokioRuntime::spawn(cx, async move {
                    crate::chrome::settings::tab_ai::http_get_with_headers(
                        netcatty_domain::release_check::ELECTRON_RELEASE_API.into(),
                        [
                            ("Accept".to_owned(), "application/vnd.github.v3+json".to_owned()),
                            ("User-Agent".to_owned(), "netcatty".to_owned()),
                        ]
                        .into_iter()
                        .collect(),
                        false,
                    )
                    .await
                })
            });
            let response = job.await.ok();
            let _ = owner.update(cx, |shell, cx| {
                if !epoch.current(cx) {return;}
                shell.apply_startup_release_check(
                    current,
                    response.filter(|r| r.ok).map(|r| r.data),
                    cx,
                );
            });
        })
        .detach();
    }

    /// Show a cached announcement at once. Only a recent successful
    /// check suppresses a new network request.
    pub(crate) fn prepare_startup_check(&mut self,current:&str,now:u64,cx:&mut Context<Self>)->bool{
        let Some(sr)=self.settings_runtime.as_ref() else{return true;};
        let Ok(disk)=SettingsRuntime::open_in_dir(sr.root_dir().into()) else{return false;};
        if !disk.automatic_updates(){return false;}
        let Some((release,fresh))=disk.cached_release(now) else{return true;};
        if netcatty_domain::release_check::has_newer_release(current,&release)
            && !disk.dismissed_release(&release.version) {
            cx.set_global(AvailableUpdateState{latest_version:Some(release.version),release_url:Some(release.html_url),dismissed:false});
            cx.notify();
        }
        !fresh
    }

    pub(crate) fn apply_startup_release_check(
        &mut self,
        current: &str,
        data: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.auto_update_enabled_in_settings() {
            return false;
        }
        let Some(release) = data
            .as_deref()
            .and_then(|text| netcatty_domain::release_check::parse_github_release(text).ok())
        else {
            return false;
        };
        let checked=crate::runtime::settings_runtime::release_cache::now_ms();
        cx.set_global(LastReleaseCheck(checked));
        if let Some(sr)=self.settings_runtime.as_mut(){
            if let Err(error)=sr.record_release(&release,checked){
                eprintln!("Could not cache update information: {error}");
            }
        }
        if !netcatty_domain::release_check::has_newer_release(current, &release)
            || self.settings_runtime.as_ref().is_some_and(|s|s.dismissed_release(&release.version))
        {
            if cx.try_global::<AvailableUpdateState>().is_some_and(|old|!old.dismissed){
                cx.set_global(AvailableUpdateState::default());
                cx.notify();
            }
            return false;
        }
        cx.set_global(AvailableUpdateState {
            latest_version: Some(release.version),
            release_url: Some(release.html_url),
            dismissed: false,
        });
        cx.notify();
        true
    }

    pub(crate) fn dismiss_update_banner(&mut self, cx: &mut Context<Self>) {
        let version = cx
            .try_global::<AvailableUpdateState>()
            .and_then(|u| u.latest_version.clone());
        if let Some(ref version) = version {
            if let Some(sr) = self.settings_runtime.as_mut() {
                if let Err(error)=sr.dismiss_release(version) {
                    eprintln!("Could not save dismissed release: {error}");
                }
            }
        }
        cx.set_global(AvailableUpdateState {
            latest_version: version,
            release_url: cx
                .try_global::<AvailableUpdateState>()
                .and_then(|u| u.release_url.clone()),
            dismissed: true,
        });
        cx.notify();
    }

    pub(super) fn render_update_banner(
        &self,
        tokens: &crate::theme::NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use gpui_kit::assets::IconName;
        use netcatty_ui::prelude::{NcButton, NcButtonSize, NcButtonVariant};
        let update = cx.try_global::<AvailableUpdateState>()?;
        if update.dismissed {
            return None;
        }
        let version = update.latest_version.clone()?;
        let url = update
            .release_url
            .clone()
            .unwrap_or_else(|| netcatty_domain::release_check::release_url(Some(&version)));
        let messages = crate::chrome::i18n::Messages::current(cx);
        let ui = crate::ui_bridge::to_ui_tokens(tokens);
        let text = messages
            .text("settings.update.available")
            .replace("{version}", &version);
        Some(
            div()
                .id("shell-update-banner")
                .debug_selector(|| "shell-update-banner".into())
                .w_full()
                .px(px(14.0))
                .py(px(6.0))
                .bg(tokens.primary.alpha(0.10))
                .border_b_1()
                .border_color(tokens.primary.alpha(0.25))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.5))
                        .text_color(tokens.foreground)
                        .child(text),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            NcButton::new("shell-update-banner-open", &ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Xs)
                                .label(messages.text("settings.update.releaseNotes"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.open_url(&url);
                                })),
                        )
                        .child(
                            NcButton::new("shell-update-banner-dismiss", &ui)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Xs)
                                .icon(IconName::X)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dismiss_update_banner(cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn cancel_host_probe(&mut self){
        self.host_probe = None;
        if let Some(token)=self.host_probe_cancel.take(){token.cancel();self.host_probe_auth=Default::default();}
    }
    pub(super) fn cancel_editor_probe(&mut self) {
        if self.host_probe.as_ref().is_some_and(|p| p.source.work_surface == self.work_editor_active) {
            self.cancel_host_probe();
        }
    }
    pub(super) fn open_vault_aside(&mut self, kind: VaultAsideKind, cx: &App) {
        self.set_vault_aside(Some(kind));
        self.restore_host_editor_width(cx);
    }

    pub(super) fn restore_host_editor_width(&mut self, cx: &App) {
        // AsidePanel reads its persisted width on mount. Two open editors may
        // have different widths until the next editor mounts.
        let default = if self.aside_sub_panel.is_none()
            && matches!(self.vault_aside, Some(VaultAsideKind::Host | VaultAsideKind::Group))
        {
            crate::model::VAULT_HOST_ASIDE_WIDTH
        } else {
            netcatty_ui::overlay::ASIDE_DEFAULT_WIDTH_PX
        };
        self.host_editor_width = ResizeLayoutGlobal::saved_host_editor_width(cx).unwrap_or(default);
    }

    pub(super) fn set_vault_aside(&mut self, next: Option<VaultAsideKind>) {
        if self.work_editor_active { self.work_editor_opened = None; }
        self.host_editor_scroll = ScrollHandle::new();
        self.aside_sub_panel = None;
        self.host_copy_draft=None;
        self.host_agent_status.reset();
        self.cancel_editor_probe();
        let was_open = self.vault_aside.is_some_and(VaultAsideKind::collapses_host_toolbar);
        self.vault_aside = next;
        if matches!(next, None | Some(VaultAsideKind::Group)) {
            self.aside_editing_host_id = None;
            self.host_form_initial = None;
            self.plugin_host_draft = None;
        }
        if next != Some(VaultAsideKind::Group) {
            self.aside_editing_group_path = None;
        }
        let is_open = self.vault_aside.is_some_and(VaultAsideKind::collapses_host_toolbar);
        if was_open != is_open {
            self.vault_toolbar_anim.trigger(is_open, Instant::now());
        }
    }

    pub(super) fn terminal_tools_panel(&self, tokens: &crate::theme::NetcattyTokens, tab_id: &str,
        active_host_label: &str, cx: &mut Context<Self>) -> AnyElement {
        let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
        let panel_visual = if global.follow_app_terminal_theme {
            global.global
        } else {
            self.workspace_controller.get_workspace(tab_id)
                .map(|workspace| workspace.read(cx).resolve_focused_visual(cx))
                .unwrap_or(global.global)
        };
        let container_scope = self.side_panel_state.system.container_scope();
        let process_source = self.side_panel_state.system.source_attempt;
        let process_tab = self.side_panel_state.system.active_tab
            == crate::chrome::side_panel::state::SystemManagerTab::Processes;
        render_side_panel(
            tokens,
            &self.side_panel_state,
            &panel_visual,
            &|tokens, width, cx| self.render_sidebar_files(tokens, width, cx),
            &|tokens, editor, cx| {
                crate::chrome::vault::notes::render_notes_view(
                    self.input_owner, tokens, &self.vault_subpages.notes,
                    crate::chrome::vault::notes::NoteHostSource(&self.groups, &self.ungrouped_hosts),
                    crate::chrome::vault::notes::NotesSurface::Sidebar(editor),
                    Self::handle_sidebar_notes_action, cx,
                ).into_any_element()
            },
            &self.browser_address_input,
            active_host_label,
            move |view: &mut Self, action, window, cx| {
                if process_tab && !view.process_action_allowed(process_source, &action, cx) {
                    return;
                }
                if !view.container_action_allowed(&action, container_scope.as_ref(), cx) {
                    return;
                }
                view.handle_side_panel_action(action, window, cx)
            },
            cx,
        )
        .into_any_element()
    }

    /// A remote desktop tab that is not the active tab has no visible canvas, so its keyboard grab
    /// and held keys are released (`RemoteDesktopPane.tsx` releases when `isVisible` turns false).
    pub(super) fn release_hidden_remote_desktop_grabs(&self, cx: &mut Context<Self>) {
        let hidden: Vec<String> = self.tabs.iter()
            .filter(|t| matches!(t.kind, WorkTabKind::Rdp | WorkTabKind::Vnc))
            .map(|t| &t.id).chain(self.desktop_targets.keys())
            .filter(|id| self.app_locked || !self.desktop_is_focused(id,cx))
            .cloned().collect::<HashSet<_>>().into_iter().collect();
        crate::chrome::remote_desktop_pane::release_hidden_inputs(self.input_owner, &hidden, &self.rdp_vnc_controller, cx);
    }

    pub(super) fn set_active_tab_id(&mut self, next_id: String) {
        self.apply_active_tab_id(next_id, true);
    }

    // A close restores focus without adding a dead tab to navigation history.
    pub(super) fn restore_active_tab_id(&mut self, next_id: String) {
        self.apply_active_tab_id(next_id, false);
    }

    fn apply_active_tab_id(&mut self, next_id: String, record_previous: bool) {
        if self.catty_opened_sessions.is_silent(&next_id) { return; }
        let next_id = if next_id == SFTP_TAB_ID && !self.show_sftp_tab { VAULT_TAB_ID.to_owned() } else {next_id};
        if next_id == SFTP_TAB_ID {
            self.sftp_state.connect_initial_local_if_empty();
        }
        if self.active_tab_id == VAULT_TAB_ID && next_id != VAULT_TAB_ID {
            if self.plugin_import.take().is_some() {
                self.vault_modal = None;
            }
            self.vault_host_viewport.marquee.stop();
            self.vault_dropdown = None;
            self.vault_tag_fields = None;
            self.vault_subpages.snippets.cancel_shortkey_recording();
        }
        if self.active_tab_id==SFTP_TAB_ID && next_id!=SFTP_TAB_ID && matches!(self.sftp_state.active_modal,Some(SftpModalState::ArchiveCreate{..})){
            self.sftp_state.active_modal=None;
        }
        if self.active_tab_id!=next_id {if let Some(replay)=self.log_replays.get_mut(&self.active_tab_id){replay.playback.release();replay.playback.confirm=false;}}
        let was_root =
            self.active_tab_id == VAULT_TAB_ID || self.active_tab_id == SFTP_TAB_ID;
        let is_root = next_id == VAULT_TAB_ID || next_id == SFTP_TAB_ID;
        if self.active_tab_id!=next_id {self.vault_host_viewport.sidebar_hover.dismiss();}
        if self.tabs.iter().any(|t| t.id == next_id && t.kind != WorkTabKind::Log)
            && !self.tab_order.contains(&next_id)
            && !self.workspace_tab_ids.contains(&next_id)
        {
            self.tab_order.push(next_id.clone());
        }
        if next_id != self.active_tab_id {
            self.restore_vault_note_tree();
            self.release_forwarded_browser();
        }
        if self.host_browsers.forwarded.is_none() {
            self.side_panel_state.switch_active_tab(next_id.clone());
        }
        self.side_panel_state.ai.terminal_scope = next_id.clone();
        if record_previous && self.active_tab_id != next_id {
            self.previous_active_tab = Some(self.active_tab_id.clone());
        }
        self.active_tab_id = next_id;
        self.activate_sidebar_note_tree();
        if was_root != is_root {
            self.root_tabs_anim_gen += 1;
        }
    }

    pub(super) fn refresh_lock_preferences(&mut self, cx: &mut Context<Self>) {
        let mut unlocked = None;
        let was_configured = self
            .settings_runtime
            .as_ref()
            .is_some_and(|rt| rt.is_app_lock_configured());
        if let Some(rt)=self.settings_runtime.as_mut() {
            if rt.refresh_lock_settings().is_ok(){
                self.app_lock_state.idle_timeout_minutes = rt
                    .settings()
                    .extras
                    .get("appLockTimeoutMinutes")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                    .map(normalize_app_lock_timeout_minutes)
                    .unwrap_or(DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN);
                let is_configured = rt.is_app_lock_configured();
                if !is_configured {
                    self.app_lock_state.system_unlock_enabled = false;
                    self.app_lock_state.system_unlock_auto_prompt_enabled = false;
                    if self.app_locked {
                        unlocked = Some(self.app_lock_runtime.update(cx, |rt, cx| {
                            let snapshot = rt.unlock(app_lock_runtime::now_epoch_ms());
                            cx.notify();
                            snapshot
                        }));
                    }
                } else {
                    if !was_configured {
                        self.app_lock_state.last_activity_at = Instant::now();
                        self.app_lock_runtime.update(cx, |rt, _| rt.record_activity(app_lock_runtime::now_epoch_ms()));
                    }
                    self.app_lock_state.system_unlock_enabled = rt
                        .settings()
                        .extras
                        .get("systemUnlockEnabled")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    self.app_lock_state.system_unlock_auto_prompt_enabled = rt
                        .settings()
                        .extras
                        .get("systemUnlockAutoPromptEnabled")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                }
            }
        }
        if let Some(snapshot) = unlocked {
            self.apply_profile_lock(snapshot, cx);
        }
    }

    pub(super) fn effective_default_proxy_profile_id(&self) -> Option<&str> {
        if let Some(settings) = self.settings_runtime.as_ref() {
            settings
                .settings()
                .default_proxy_profile_id
                .as_deref()
                .filter(|id| !id.is_empty())
        } else {
            self.vault_runtime
                .as_ref()
                .and_then(|v| v.payload().settings.as_ref())
                .and_then(|s| s.default_proxy_profile_id.as_deref())
                .filter(|id| !id.is_empty())
        }
    }

    /// Cross-window settings synchronization (`11d1-134`): reloads `settings.json` when
    /// another window (e.g. `SettingsWindowView`) persists changes and fans out live runtime updates.
    pub(super) fn sync_settings_from_disk(&mut self, cx: &mut Context<Self>) {
        let Some((root, current_mtime)) = self
            .settings_runtime
            .as_ref()
            .map(|rt| (rt.root_dir().to_owned(), rt.settings_modified()))
        else {
            return;
        };
        if current_mtime.is_none() || current_mtime == self.last_settings_mtime {
            return;
        }
        self.last_settings_mtime = current_mtime;
        let Ok(reloaded) = SettingsRuntime::open_in_dir(root) else {
            return;
        };
        let settings = reloaded.settings().clone();
        let changed = self
            .settings_runtime
            .as_ref()
            .is_none_or(|sr| sr.settings() != &settings);
        self.apply_file_and_navigation_settings(&settings, cx);
        sftp_actions::load_display(&mut self.sftp_state, &reloaded);
        let layout = reloaded.local_ui::<serde_json::Value>(
            crate::chrome::side_panel::system_manager::tab_layout::KEY,
        ).unwrap_or_default();
        if layout != self.side_panel_state.system.tab_layout {
            let previous = self.side_panel_state.system.active_tab;
            self.side_panel_state.apply(crate::chrome::side_panel::state::SidePanelAction::SystemSetTabLayout(layout));
            if previous != self.side_panel_state.system.active_tab {
                self.sync_system_source(cx);
            }
            cx.notify();
        }
        self.sftp_state
            .sync_global_bookmarks_from_domain(&settings.sftp_global_bookmarks);
        let default_proxy = settings
            .default_proxy_profile_id
            .as_deref()
            .filter(|id| !id.is_empty());
        for profile in &mut self.vault_subpages.proxies.profiles {
            profile.is_global_default = default_proxy.is_some_and(|id| id == profile.id);
        }
        if let Some(vault) = self.vault_runtime.as_mut() {
            let _ = vault.set_default_proxy_profile_id(default_proxy.map(str::to_owned));
        }
        crate::chrome::settings::apply_ssh_idle_ttl(&settings, cx);
        crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
        self.quick_controls.external_mcp_enabled = netcatty_transport::external_mcp_loopback::shared().is_running();
        if let Some(prefs) = settings.extras.get("systemPrefs").and_then(|v| v.as_object()) {
            if let Some(close_to_tray) = prefs.get("closeToTray").and_then(|v| v.as_bool()) {
                tray::set_close_to_tray(close_to_tray, cx);
            }
            if let Some(show_tray) = prefs.get("showTrayIcon").and_then(|v| v.as_bool()) {
                tray::set_visible(show_tray, cx);
            }
            let hk_enabled = prefs
                .get("globalHotkeyEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let hk_str = prefs.get("globalHotkey").and_then(|v| v.as_str());
            let _ = global_hotkey::sync_from_settings(hk_enabled, hk_str, cx);
        }
        if changed {
            let ts = &settings.terminal_settings;
            netcatty_terminal::WorkspaceFocusStyle::publish(&settings.workspace_focus_style, cx);
            netcatty_terminal::view::DisconnectedNoticeMode::publish(
                &ts.disconnected_notice_mode,
                cx,
            );
            netcatty_terminal::view::PasswordAssistMode::publish(
                ts.password_prompt_assist.as_str(),
                cx,
            );
            netcatty_terminal::input::KeyboardPreferences::from(ts).publish(cx);
            netcatty_terminal::input::MousePreferences::from(ts).publish(cx);
            netcatty_terminal::input::PastePreferences::from(ts).publish(cx);
            netcatty_terminal::session_title::Mode::parse(&ts.dynamic_tab_title_mode).publish(cx);
            netcatty_terminal::input::ForcePromptNewLine(ts.force_prompt_new_line).publish(cx);
            netcatty_terminal::input::ScrollPreferences::from(ts).publish(cx);
            netcatty_terminal::view::HiddenTabs::publish(ts, cx);
            cx.set_global(netcatty_terminal::autocomplete::Preferences::from(ts));
            cx.set_global(netcatty_terminal::SelectionAiAction(
                settings.ai.show_terminal_selection_action,
            ));
            if self.settings_window(cx).is_none() {
                crate::chrome::settings::hydrate_appearance_from_runtime(
                    &self.appearance,
                    &reloaded,
                    cx,
                );
            } else {
                let locale =
                    crate::chrome::settings::resolve_supported_locale(&settings.ui_language);
                let text_options = ts.into();
                self.appearance.update(cx, |store, cx| {
                    store.set_terminal_text_options(text_options, cx);
                    store.set_ui_language(locale, cx);
                });
            }
        } else {
            self.appearance.update(cx, |store, cx| {
                store.set_ui_language(
                    crate::chrome::settings::resolve_supported_locale(&settings.ui_language),
                    cx,
                );
            });
        }
        netcatty_transport::http_proxy::set_global_http_proxy(
            crate::chrome::settings::saved_http_proxy(reloaded.settings()),
        );
        self.settings_runtime = Some(reloaded);
        self.refresh_lock_preferences(cx);
        // Electron retains KnownHostsManager after its first visit. An opt-in in
        // another window can trigger the one-shot scan while the page is hidden.
        if changed && self.known_hosts_mounted {
            self.maybe_auto_import_system_known_hosts(cx);
        }
        if changed {
            self.publish_default_terminal_config(cx);
            self.refresh_all_terminal_configs(cx);
            self.refresh_editor_sessions(cx);
        }
        cx.notify();
    }

    pub(super) fn settings_profile(&self) -> Option<&std::path::Path> {
        self.settings_runtime.as_ref().map(SettingsRuntime::root_dir)
            .or_else(|| self.vault_runtime.as_ref().map(VaultRuntime::root_dir))
    }

    pub(super) fn settings_window(&self, cx: &App) -> Option<AnyWindowHandle> {
        crate::chrome::settings::settings_window(self.settings_profile(), cx)
    }

    pub(super) fn open_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.vault_dropdown = None;
        let primary = if self.window_role == ShellWindowRole::SessionPeer {
            tray::primary_shell(cx).filter(|owner| owner.read(cx).settings_profile() == self.settings_profile())
        } else {
            None
        };
        let protection = primary.as_ref().map_or_else(
            || self.lock_screen_snapshot(cx),
            |owner| owner.read(cx).lock_screen_snapshot(cx),
        );
        let owner = primary.unwrap_or_else(|| cx.entity());
        if let Err(error) = open_or_focus_settings_window(
            self.settings_profile(), owner, protection, self.appearance.clone(),
            self.settings_runtime.as_ref(), self.vault_runtime.as_ref(), cx,
        ) {
            toast_error(error.to_string(), None);
        }
        cx.notify();
    }

    // A terminal grid or WebView may consume ordinary bubbling events. Keep a started
    // resize on the window's capture path when the pointer leaves the 8px handle.
    pub(super) fn layout_resize_events(cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        canvas(|_, _, _| (), move |_, _, window, cx| {
            terminal_file_drop::track_external_drag_as_pointer_input(window);
            let window_id = window.window_handle().window_id();
            if let Some(drag) = ResizeLayoutGlobal::snapshot(window_id, cx).active_drag {
                let cursor = match drag.target {
                    ResizeTarget::SidePanelBottom | ResizeTarget::SftpTransferQueue => CursorStyle::ResizeRow,
                    _ => CursorStyle::ResizeColumn,
                };
                window.set_window_cursor_style(cursor);
            }
            let move_owner = owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.capture() && ResizeLayoutGlobal::snapshot(window_id, cx).active_drag.is_some() {
                    let _ = move_owner.update(cx, |shell, cx| shell.move_layout_resize(event.position, cx));
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                if let Some(drag) = ResizeLayoutGlobal::snapshot(window_id, cx).active_drag {
                    let _ = owner.update(cx, |shell, cx| {
                        if matches!(drag.target, ResizeTarget::VaultAside | ResizeTarget::SnippetsAside) {
                            shell.move_layout_resize(event.position, cx);
                        }
                        shell.finish_layout_resize(cx);
                    });
                    cx.stop_propagation();
                }
            });
        }).absolute().inset_0()
    }

    pub(super) fn move_layout_resize(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(target) = ResizeLayoutGlobal::update_drag(self.input_owner, position, cx) {
            let dims = ResizeLayoutGlobal::snapshot(self.input_owner, cx).dims;
            match target {
                ResizeTarget::SidePanelRight | ResizeTarget::SidePanelLeft => {
                    self.side_panel_state.apply(SidePanelAction::SetPanelSizeWithGuard { size: dims.side_panel_width, commit_persist: false });
                }
                ResizeTarget::SidePanelBottom => {
                    self.side_panel_state.apply(SidePanelAction::SetPanelSizeWithGuard { size: dims.side_panel_height, commit_persist: true });
                }
                ResizeTarget::SftpSplit => {
                    self.sftp_state.split_ratio = dims.sftp_split_ratio;
                }
                ResizeTarget::SftpTransferQueue => {
                    self.sftp_state.transfer_queue_height = dims.sftp_transfer_height;
                }
                ResizeTarget::SftpTransferChildName => {
                    self.sftp_state.transfer_child_name_width = dims.sftp_transfer_child_name_width;
                }
                _ => {}
            }
            cx.notify();
        }
    }

    pub(super) fn finish_layout_resize(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = ResizeLayoutGlobal::end_drag(self.input_owner, cx) {
            let dims = ResizeLayoutGlobal::snapshot(self.input_owner, cx).dims;
            match target {
                ResizeTarget::VaultAside => {
                    self.host_editor_width = dims.vault_aside_width;
                    self.save_vault_list_value(host_editor_surface::WIDTH_KEY, self.host_editor_width);
                }
                ResizeTarget::VaultSidebar => self.save_nav_width(dims.vault_sidebar_width),
                ResizeTarget::HostTree=>self.save_vault_list_value(host_tree::HOST_TREE_WIDTH_KEY,dims.host_tree_width),
                ResizeTarget::PluginAi => self.save_vault_list_value(
                    crate::ui_bridge::PLUGIN_AI_WIDTH_KEY, dims.plugin_ai_width,
                ),
                ResizeTarget::SnippetsAside => self.save_vault_list_value(
                    crate::ui_bridge::SNIPPETS_PANEL_WIDTH_KEY, dims.snippets_aside_width,
                ),
                ResizeTarget::PortForwardingPanel => self.save_vault_list_value(
                    crate::ui_bridge::PORT_FORWARDING_PANEL_WIDTH_KEY,
                    dims.port_forwarding_panel_width,
                ),
                ResizeTarget::NotesSidebar => self.save_vault_list_value(
                    crate::ui_bridge::NOTES_SIDEBAR_WIDTH_KEY,
                    dims.notes_sidebar_width,
                ),
                ResizeTarget::SidePanelRight | ResizeTarget::SidePanelLeft => {
                    let size = self.side_panel_state.clamped_shell_size();
                    self.save_vault_list_value(crate::chrome::side_panel::state::SIDE_PANEL_WIDTH_KEY, size);
                }
                ResizeTarget::SidePanelBottom => {
                    let size = self.side_panel_state.clamped_shell_size();
                    if size >= crate::chrome::side_panel::TERMINAL_SIDE_PANEL_MIN_HEIGHT {
                        self.save_vault_list_value(crate::chrome::side_panel::state::SIDE_PANEL_HEIGHT_KEY, size);
                    }
                }
                ResizeTarget::SftpSplit => {
                    self.sftp_state.split_ratio = dims.sftp_split_ratio;
                }
                ResizeTarget::SftpTransferQueue => {
                    self.sftp_state.transfer_queue_height = dims.sftp_transfer_height;
                    self.save_vault_list_value(
                        crate::ui_bridge::SFTP_TRANSFER_PANEL_HEIGHT_KEY,
                        dims.sftp_transfer_height,
                    );
                }
                ResizeTarget::SftpTransferChildName => {
                    self.sftp_state.transfer_child_name_width = dims.sftp_transfer_child_name_width;
                    self.save_vault_list_value(
                        crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY,
                        dims.sftp_transfer_child_name_width,
                    );
                }
                _ => {}
            }
            cx.notify();
        }
    }

    pub(super) fn toggle_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.vault_host_viewport.sidebar_hover.dismiss();
        self.sidebar_open = !self.sidebar_open;
        self.save_vault_list_value(host_tree::COLLAPSED_KEY, (!self.sidebar_open).to_string());
        cx.notify();
    }

    pub(super) fn toggle_window_opacity(&mut self, cx: &mut Context<Self>) {
        let next = self.appearance.read(cx).toggled_opacity();
        self.appearance
            .update(cx, |store, cx| store.set_window_opacity(next, cx));
        if let Some(sr) = self.settings_runtime.as_mut() {
            let _ = sr.update_settings(|s| s.window_opacity = next);
        }
        cx.notify();
    }

    pub(super) fn select_tab(&mut self, tab_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_popups.is_moved_tab(&tab_id) { return; }
        if self.active_tab_id != tab_id {
            self.leave_sidebar_note_editor(window, cx);
        }
        if let Some(id) = tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            if self.editor_state.tabs.iter().any(|tab|tab.id == id && tab.placement == crate::chrome::editor::EditorTabPlacement::Window) {
                self.editor_state.active_detached_tab_id = Some(id.to_owned());
                self.top_bar_popover = None;
                self.show_editor_window(cx);
                return;
            }
        }
        let changed=self.active_tab_id!=tab_id;
        self.set_active_tab_id(tab_id.clone());
        self.sync_desktop_visibility(true,cx);
        if let Some(ws) = self.workspace_controller.get_workspace(&tab_id) {
            ws.update(cx, |ws, cx| ws.wake(cx));
        }
        self.clear_tab_session_activity(&tab_id, cx);
        self.sync_host_editor_surface(cx);
        self.vault_dropdown = None;
        self.top_bar_popover = None;
        self.tab_context_menu = None;
        self.host_context_menu = None;
        if changed && !tab_id.starts_with(EDITOR_TAB_ID_PREFIX) && !tab_id.starts_with("plugin-view:") {
            self.schedule_active_tab_save(cx);
        }
        if let Some(id) = tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
            self.editor_state.apply(EditorAction::SelectTab(id.to_owned()));
            cx.notify();
            return;
        }
        if tab_id == SFTP_TAB_ID {
            self.load_initial_sftp_local(cx);
            cx.notify();
            return;
        }
        if let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() {
            let next_host_id = tab.host_id.clone();
            self.active_host_id = next_host_id.clone();
            if let Some(host_id) = next_host_id {
                self.expand_group_for_host(&host_id);
            }
            self.ensure_live_session_for_tab(&tab, cx);
            // A restored side-panel overlay still covers the terminal after a tab switch.
            if self.side_panel_magnified() {
                self.focus_handle.focus(window, cx);
            } else if let Some(ws) = self.workspace_controller.get_workspace(&tab.id) {
                ws.update(cx, |w, cx| w.focus_active_pane(window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn persist_vault(&mut self) {
        let Some(vr) = self.vault_runtime.as_mut() else {
            return;
        };
        let mut combined = self.groups.clone();
        if !self.ungrouped_hosts.is_empty() {
            combined.push(HostGroup {
                path: String::new(),
                name: "Ungrouped".to_string(),
                default_expanded: true,
                hosts: self.ungrouped_hosts.clone(),
            });
        }
        if let Err(error) = vr.sync_from_ui_host_groups(&combined)
            .and_then(|_| vr.sync_from_ui_subpages(&self.vault_subpages)) {
            ToastHub::global().push(crate::chrome::overlays::ToastKind::Error, error.to_string(), None, None, None, None);
        }
    }



    pub(super) fn resolve_host_password(&self, host_id: &str) -> Option<String> {
        let vr = self.vault_runtime.as_ref()?;
        if vr.find_domain_host(host_id).is_some_and(|host| host.protocol.as_ref().is_some_and(|p| p.built_in().is_none())) {
            return None;
        }
        if let Ok(Some(secret)) = vr.load_secret(&format!("host:password:{host_id}")) {
            if !secret.is_empty() {
                return Some(secret);
            }
        }
        vr.find_domain_host(host_id)
            .and_then(|h| h.password.clone())
            .filter(|p| !p.is_empty())
    }

    pub(super) fn current_terminal_theme(&self, cx: &App) -> netcatty_terminal::TerminalTheme {
        self.appearance
            .read(cx)
            .resolved_global_terminal_appearance()
            .terminal_theme
    }

}
