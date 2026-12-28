use super::*;

impl SettingsWindowView {
    pub(super) fn sync_credentials(&self) -> Option<(DerivedMasterKey, zeroize::Zeroizing<String>)> {
        self.sync_runtime.try_lock().ok()?.unlocked_credentials()
    }

    pub(super) fn restore_sync_unlock(&mut self) {
        let Ok(rt) = self.sync_runtime.try_lock() else { return };
        let Some((key, _)) = rt.unlocked_credentials() else { return };
        self.state.sync_master_key_configured = true;
        self.state.sync_master_key_unlocked = true;
        self.state.sync_unlock_prompted = false;
        if let Ok((initialized, enabled)) = rt.replica_status(&key) {
            self.migration.initialized = initialized;
            self.state.sync_convergent_enabled = enabled;
        }
        if let Ok(conflicts) = rt.replica_conflicts(&key) { self.migration.conflicts = conflicts; }
    }
}

impl Focusable for SettingsWindowView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for SettingsWindowView {
    fn drop(&mut self) {
        self.installed_font_families.clear();
        self.installed_font_families.shrink_to_fit();
        self.select_options.clear();
        self.select_options.shrink_to_fit();
        crate::trim_allocator_heap();
    }
}

impl Render for SettingsWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.validate_shell(cx);
        if self.active_tab == SettingsTab::SyncCloud {
            self.refresh_replica_review(cx);
        }
        if matches!(self.active_tab, SettingsTab::Appearance | SettingsTab::Terminal)
            || self.plugin_preferences.is_some()
        {
            self.ensure_installed_fonts(cx);
        }
        if self.active_tab == SettingsTab::Terminal {
            self.ensure_terminal_tab_inputs(window, cx);
        }
        permission_grants::sync_from_disk(self, window, cx);
        ai_privacy::sync_from_disk(self, window, cx);
        let target=self.target_tokens(cx);
        let main_revision=self.appearance.read(cx).main_palette_revision;
        self.displayed_palette=Some(self.theme_transition.paint(target,main_revision,"settings",false,target.plugin_security_contrast().is_none(),window,cx));
        #[cfg(unix)]
        if self.active_tab != SettingsTab::Ai || self.state.ai_sub_tab != AiSubTab::Tools {
            self.mcp_focus.client_controls.reset_selection();
        }
        if self.active_tab != SettingsTab::Ai || self.state.ai_sub_tab != AiSubTab::Tools {self.chat_storage=Default::default();self.quick_editor=None;}
        if let Some(screen) = self.lock_screen.render_if_locked(window, cx) {
            self.hide_search_key(window, cx);
            self.cursor_form = None;
            self.sync_disconnect = None;
            self.close_provider_dialog(cx);
            self.reset_sync_plugins(cx);
            self.plugin_preferences = None;
            self.cancel_shortcut_recording();
            crate::shell::sync_window_title("Netcatty", window, cx);
            return screen;
        }
        crate::shell::sync_window_title(SETTINGS_WINDOW_TITLE, window, cx);
        if self.active_tab == SettingsTab::Ai && self.state.ai_sub_tab == AiSubTab::Safety {
            if self.blocklist.is_none() { self.load_blocklist(window, cx); }
        } else { self.blocklist = None; }
        if self.active_tab == SettingsTab::Ai && self.state.ai_sub_tab == AiSubTab::Search {
            if self.search_form.is_none() { self.load_search_form(window, cx); }
        } else if self.search_form.is_some() {
            self.leave_search_form(cx);
        }
        if self.active_tab == SettingsTab::Ai && self.state.ai_sub_tab == AiSubTab::Tools {user_skills::enter(self,cx);} else {user_skills::leave(self);}
        if self.active_tab == SettingsTab::Ai && self.state.ai_sub_tab == AiSubTab::Agents {
            if self.cursor_form.is_none() { self.load_cursor_form(window,cx); }
            if self.state.ai_agent_probe_generation == 0 {
                self.state.ai_agent_probe_generation = 1;
            }
            if self.ai_agent_probe_seen != self.state.ai_agent_probe_generation {
                self.ai_agent_probe_seen = self.state.ai_agent_probe_generation;
                tab_ai::schedule_agent_probes(self, cx);
            }
        } else { self.cursor_form = None; }
        let unlocked = self.sync_runtime.try_lock().ok().map(|rt| {
            let st = rt.state();
            self.state.sync_master_key_configured = st.master_key_config.is_some();
            let webdav = !self.migration.initialized
                && self.state.sync_providers.iter().any(|p| p.id == "webdav" && p.connected);
            self.state.sync_webdav_key_pending = webdav && rt.pending_webdav_version().is_some();
            if self.active_tab == SettingsTab::SyncCloud {
                self.state.sync_history = rt.visible_history();
                if !self.migration.initialized && st.remote_version > 0
                    && self.state.sync_providers.iter().filter(|p| p.connected).map(|p| p.id.as_str()).eq(["s3"])
                {
                    self.state.sync_remote_version = st.remote_version;
                    self.state.sync_remote_updated_at_ms = st.remote_updated_at_ms;
                }
            }
            if self.active_tab == SettingsTab::SyncCloud && webdav {
                self.state.sync_local_version = st.local_version;
                self.state.sync_local_updated_at_ms = st.local_updated_at_ms;
                self.state.sync_remote_version = st.remote_version;
                self.state.sync_remote_updated_at_ms = st.remote_updated_at_ms;
                if let Some((version, timestamp)) = rt.pending_webdav_version() {
                    self.state.sync_remote_version = version;
                    self.state.sync_remote_updated_at_ms = (timestamp > 0).then_some(timestamp);
                }
            }
            st.security_state == netcatty_domain::models::SecurityState::Unlocked
        });
        if let Some(unlocked)=unlocked.filter(|&unlocked|unlocked!=self.state.sync_master_key_unlocked) {
            if unlocked {self.restore_sync_unlock();}
            else {self.state.sync_master_key_unlocked=false;self.migration=Default::default();}
        }
        // History owns decrypted revision data only for the unlocked session.
        if !self.state.sync_master_key_unlocked {
            self.state.gist_history = None;
        }
        if self.active_tab != SettingsTab::SyncCloud || !self.state.sync_master_key_unlocked
            || self.state.sync_sub_tab != SyncSubTab::Providers
        {
            self.close_provider_dialog(cx);
        }
        self.observe_sync_plugins(window, cx);
        if self.active_tab == SettingsTab::SyncCloud && self.state.sync_master_key_unlocked
            && self.state.sync_sub_tab == SyncSubTab::Status && !self.local_backups_loaded
        {
            self.reload_local_backups();
        }
        let appearance = self.appearance.read(cx);
        self.state.follow_app_terminal_theme = appearance.follow_app_terminal_theme;
        self.state.terminal_theme_id.clone_from(&appearance.terminal_theme_id);
        self.state.terminal_font = netcatty_domain::appearance::find_terminal_font(&appearance.terminal_font_family)
            .map(|f| f.name.to_string()).unwrap_or_else(|| appearance.terminal_font_family.clone());
        self.state.interface_font_family=appearance.ui_font_family.to_string();
        self.state.terminal_font_size = appearance.terminal_font_size as u8;
        self.state.terminal_font_weight = font_weight_label(appearance.terminal_font_weight);
        cjk_font::sync_closed_fields(self,window,cx);
        self.sync_live_inputs_and_persist(&*cx);
        let (tokens, window_opacity, frosted_glass_active, ui_font_family) = {
            let store = self.appearance.read(cx);
            (
                self.tokens(cx),
                store.window_opacity,
                store.frosted_glass_active(),
                store.effective_ui_font_family(),
            )
        };
        let is_translucent = window_opacity < 1.0;
        let ui = to_ui_tokens(&tokens);
        let active_toasts = crate::chrome::overlays::ToastHub::global().snapshot();
        if !self.toast_hub_started {
            self.toast_hub_started = true;
            // Toast hub subscription: re-render on push/dismiss and drop expired toasts, mirroring the shell.
            let hub = crate::chrome::overlays::ToastHub::global();
            let changes = hub.subscribe();
            cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                if let Some((id, delay)) = hub.next_expiration() {
                    let timeout = cx.background_executor().timer(delay);
                    match futures::future::select(timeout, Box::pin(changes.recv())).await {
                        futures::future::Either::Left(_) => {
                            hub.dismiss(&id);
                        }
                        futures::future::Either::Right((Err(_), _)) => break,
                        futures::future::Either::Right((Ok(()), _)) => {}
                    }
                } else if changes.recv().await.is_err() {
                    break;
                }
            }
            })
            .detach();
        }
        let content_pane_bg = mix_srgb(tokens.muted, tokens.background, 0.10);
        // Electron's native scrollbar (in flow) takes a 12px gutter only when the pane overflows.
        let scroll_gutter = self.settings_focus.scroll.max_offset().y > px(0.0);

        self.refresh_search(cx);
        let app_lock_modal = tab_system::render_app_lock_modal(self, window, cx);

        let hover_guard = self.tool_hover_guard(window, cx);
        let inner = self.lock_screen.track_activity(div().id("settings-window-content"))
            .relative()
            .size_full()
            .when(!is_translucent, |this| this.bg(tokens.background))
            .text_color(tokens.foreground)
            .font(ui_font(ui_font_family))
            .when(!cfg!(target_os = "macos"), |this| {
                this.border_1().border_color(tokens.border)
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(is_translucent, |this| this.opacity(window_opacity))
            // Outside click anywhere in the window dismisses open select popovers & search dropdown
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.close_floating_overlays(window, cx) {
                        cx.notify();
                    }
                }),
            )
            .children(hover_guard)
            .child(self.render_titlebar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(self.render_sidebar(window, cx))
                    .child(
                        div()
                            .id("settings-content-pane")
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .min_w_0()
                            .bg(content_pane_bg)
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .child(
                                        div()
                                            .id("settings-scroll-pane").debug_selector(||"settings-scroll-pane".into())
                                            .track_scroll(&self.settings_focus.scroll)
                                            .size_full()
                                            .overflow_y_scroll()
                                            .pt(px(24.0))
                                            .pb(px(24.0))
                                            .pl(px(24.0))
                                            .pr(px(if scroll_gutter { 34.0 } else { 24.0 }))
                                            .flex()
                                            .flex_col()
                                            .gap(px(20.0))
                                            .child(sections::render_active_section(self, window, cx)),
                                    )
                                    // The gutter and thumb depend on overflow, which is only known after
                                    // layout. Repaint once when the painted state differs from the last frame.
                                    .child({
                                        let handle = self.settings_focus.scroll.clone();
                                        let seen = self.scroll_pane_overflow.clone();
                                        let entity = cx.entity();
                                        canvas(
                                            |_, _, _| {},
                                            move |_, _, _window, cx| {
                                                let overflow = handle.max_offset().y > px(0.0);
                                                if seen.get() != Some(overflow) {
                                                    seen.set(Some(overflow));
                                                    cx.defer(move |cx| {
                                                        let _ = entity.update(cx, |_, cx| cx.notify());
                                                    });
                                                }
                                            },
                                        )
                                    })
                                    // Electron's in-flow scrollbar: a 4px thumb 4px off the right edge.
                                    .when(scroll_gutter, |this| {
                                        this.child(
                                            Scrollbar::vertical(&self.settings_focus.scroll)
                                                .id("settings-scroll-pane-scrollbar")
                                                .mode(ScrollbarMode::Always)
                                                .styles(move |styles| {
                                                    styles
                                                        .track(|s| s.bg(Hsla::transparent_black()))
                                                        .thumb(move |s| {
                                                            let thumb_bg = if ui.is_dark {
                                                                tokens.muted_foreground.alpha(0.4)
                                                            } else {
                                                                rgb(0xC6CBD2).into()
                                                            };
                                                            s.bg(thumb_bg)
                                                                .width(px(4.0))
                                                                .inset(px(3.0))
                                                                .radius(px(2.0))
                                                        })
                                                        .thumb_hover(move |s| {
                                                            s.bg(tokens.muted_foreground.alpha(0.55))
                                                        })
                                                        .thumb_active(move |s| {
                                                            s.bg(tokens.muted_foreground.alpha(0.55))
                                                        })
                                                }),
                                        )
                                    }),
                            ),
                    ),
            )
            .when_some(sections::keyword::dialog(self, cx), |root, dialog| root.child(dialog))
            .when_some(local_shell::dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(sections::render_terminal_theme_modal(self, window, cx), |this, modal| this.child(modal))
            .when_some(sections::render_settings_custom_theme(self, window, cx), |this, modal| this.child(modal))
            .when_some(plugin_removal::render(self,cx), |this,modal| this.child(modal))
            .when_some(sync_key_rotation::render(self,window,cx), |this, modal| this.child(modal))
            .when_some(sync_oauth::render_github_device_flow_modal(self, cx), |this, modal| this.child(modal))
            .when_some(sync_dialogs::render_force_push_confirm_dialog(self, cx), |this, modal| this.child(modal))
            .when_some(sync_dialogs::render_restore_confirm_dialog(self, cx), |this, modal| this.child(modal))
            .when_some(tab_sync::render_backup_history_dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(tab_sync::clear_local::dialog(self, cx), |this, modal| this.child(modal))
            .when_some(sync_dialogs::render_clear_backups_dialog(self, cx), |this, modal| this.child(modal))
            .when_some(tab_ai::external_mcp::dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(ai_privacy::render_dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(plugin_preferences::render(self, cx), |this, modal| this.child(modal))
            .when_some(tab_sync::provider_cards::provider_dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(sync_plugins::render(self, window, cx), |this, modal| this.child(modal))
            .when_some(sync_disconnect::render(self, cx), |this, modal| this.child(modal))
            .when_some(plugin_install::render(self, window, cx), |this, modal| this.child(modal))
            .when_some(tab_sync::provider_cards::revisions::dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(sync_dialogs::render_conflict_modal(self, window, cx), |this, modal| this.child(modal))
            .when_some(sync_dialogs::render_unlock_master_key_dialog(self, window, cx), |this, modal| this.child(modal))
            .when_some(app_lock_modal, |this, modal| this.child(modal));

        div()
            .id("settings-window-root")
            .track_focus(&self.focus_handle)
            .key_context(if self.state.recording_shortcut.is_some() {
                "SettingsShortcutRecorder"
            } else if self.focus_handle.is_focused(window) {
                "SettingsWindow SettingsNavigation"
            } else {
                "SettingsWindow"
            })
            .on_action(cx.listener(|this, _: &CloseSettingsWindowAction, window, cx| {
                this.sync_live_inputs_and_persist(&*cx);
                window.remove_window();
            }))
            .when(self.state.recording_shortcut.is_some(), |root| {
                root.capture_key_down(cx.listener(Self::handle_key_down))
                    .on_modifiers_changed(cx.listener(Self::record_shortcut_modifiers))
                    .on_mouse_down(MouseButton::Left, cx.listener(|view, _, _, cx| {
                        if view.cancel_shortcut_recording() { cx.notify(); }
                    }))
            })
            .when(self.state.recording_shortcut.is_none(), |root| {
                root.capture_key_down(cx.listener(Self::search_key))
                    .on_key_down(cx.listener(Self::handle_key_down))
            })
            .on_key_up(cx.listener(Self::handle_key_up))
            .relative()
            .size_full()
            .bg(if is_translucent || frosted_glass_active {
                transparent_black()
            } else {
                tokens.background
            })
            .child(inner)
            .when(!self.external_mcp_approvals.is_empty(), |root| {
                let owner = self.plugin_settings_owner.clone();
                root.child(crate::chrome::overlays::render_external_mcp_approvals_host(
                    &self.external_mcp_approvals,
                    &tokens,
                    move |view: &mut Self, action, _, cx| {
                        let resolved_id = match &action {
                            crate::chrome::overlays::OverlayAction::ExternalMcpApproveOnce(id)
                            | crate::chrome::overlays::OverlayAction::ExternalMcpAlwaysAllow(id)
                            | crate::chrome::overlays::OverlayAction::ExternalMcpDeny(id) => Some(id.as_str()),
                            _ => None,
                        };
                        if let Some(id) = resolved_id {
                            view.external_mcp_approvals.retain(|item| item.id != id);
                        }
                        if let Some(shell) = owner.upgrade() {
                            shell.update(cx, |s, cx| {
                                s.handle_external_mcp_approval_action(action, cx);
                            });
                        }
                        cx.notify();
                    },
                    cx,
                ))
            })
            // Stacked rejection notices otherwise intercept clicks on the next confirmation.
            .when(!active_toasts.is_empty() && self.state.pending_restore.is_none()
                && !self.state.pending_clear_backups, |root| {
                root.child(crate::chrome::overlays::render_toast_stack(
                    &tokens,
                    &active_toasts,
                    |_view: &mut Self, action, _, _| match action {
                        crate::chrome::overlays::OverlayAction::DismissToast(id) => {
                            crate::chrome::overlays::ToastHub::global().dismiss(&id);
                        }
                        crate::chrome::overlays::OverlayAction::ClickToast(id) => {
                            crate::chrome::overlays::ToastHub::global().trigger_click(&id);
                        }
                        _ => {}
                    },
                    cx,
                ))
            })
            .into_any_element()
    }
}

// ============================================================================
// Pure Domain & Persistence Helpers (official parity + unit-tested)
// ============================================================================
