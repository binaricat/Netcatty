use super::*;
use gpui_kit::component::WindowExt as _;

impl Render for NetcattyShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_cwd_probe_policy_cache(cx);
        #[cfg(target_os = "macos")]
        self.vault_idle.observe(self.active_tab_id == VAULT_TAB_ID, window, cx);
        if self.active_tab_id == VAULT_TAB_ID && self.vault_nav_section == VaultNavSection::KnownHosts {
            self.refresh_desktop_certificates(cx);
        }
        if !cx.has_active_drag() { self.desktop_drop = None; }
        self.sync_plugin_tabs(cx);
        self.release_hidden_remote_desktop_grabs(cx);
        self.sync_desktop_visibility(false,cx);
        self.sync_host_editor_surface(cx);
        if let Some(runtime) = &self.settings_runtime {
            let settings = runtime.settings();
            self.vault_subpages.notes.set_font_sizes(settings.note_font_size, settings.note_code_font_size);
            self.vault_subpages.notes.code_font_family.clone_from(&settings.note_font_family);
        }
        let ordered_ids = self.ordered_work_tab_ids();
        if let Some(menu) = self.tab_context_menu.as_mut().filter(|menu| {
            matches!(menu.kind, TopTabContextKind::Session { .. } | TopTabContextKind::Workspace { .. } | TopTabContextKind::Editor { .. })
        }) {
            if let Some(index) = ordered_ids.iter().position(|id| *id == menu.tab_id) {
                menu.tab_index = index;
                menu.total_tabs = ordered_ids.len();
                // Keep the right-click target fixed, but show shortcuts only
                // while their action still applies to that tab.
                let active = self.active_tab_id == menu.tab_id;
                match &mut menu.kind {
                    TopTabContextKind::Session { is_active }
                    | TopTabContextKind::Workspace { is_active } => *is_active = active,
                    TopTabContextKind::Editor { detached, is_active, busy } => {
                        *is_active = active;
                        if let Some(file) = menu.tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX)
                            .and_then(|id| self.editor_state.tabs.iter().find(|tab| tab.id == id))
                        {
                            *busy = file.loading || file.is_saving();
                            *detached = file.placement == crate::chrome::editor::EditorTabPlacement::Window;
                            menu.editor_detached = Some(*detached);
                        }
                    }
                    _ => {}
                }
            } else {
                menu.focus.restore(window, cx);
                self.tab_context_menu = None;
            }
        }
        if self.last_visible_tab_order != ordered_ids {
            let live: std::collections::HashSet<_> = ordered_ids.iter().collect();
            self.tab_order.retain(|id| live.contains(id) || self.terminal_popups.is_moved_tab(id));
            self.last_visible_tab_order = ordered_ids.clone();
        }
        self.select_browser_session(window,cx);
        self.project_browser_route(cx);
        self.project_browser_bookmarks(window,cx);
        if self.last_keyboard_workspace!=self.active_tab_id {
            // Closing another tab can reveal a magnified tool without going through select_tab.
            if self.side_panel_magnified()
                && self.workbench_unobstructed()
                && !window.has_active_dialog(cx)
            {
                self.focus_handle.focus(window, cx);
            }
            let hidden=std::mem::replace(&mut self.last_keyboard_workspace,self.active_tab_id.clone());
            if let Some(workspace)=self.workspace_controller.get_workspace(&hidden) {
                workspace.update(cx,|ws,cx|ws.dismiss_magnification_hint(cx));
                let panes=workspace.read(cx).panes.values().cloned().collect::<Vec<_>>();
                let moved = self.terminal_popups.is_moved_tab(&hidden);
                for pane in panes {
                    pane.update(cx, |view, cx| {
                        view.release_keyboard(cx);
                        if !moved { view.schedule_hidden_release(Some(workspace.downgrade()), cx); }
                    });
                }
            }
        }

        let current_appearance=self.appearance.read(cx);
        if matches!(current_appearance.theme_user_intent(),netcatty_domain::appearance::ThemeUserIntent::Picking { .. })
            && (!self.side_panel_state.open || (!current_appearance.follow_app_terminal_theme && self.side_panel_state.focused_tool()!=Some(SidePanelTool::ThemeFont))) {
            self.appearance.update(cx,|s,cx|s.set_theme_user_intent(netcatty_domain::appearance::ThemeUserIntent::Idle,cx));
        }
        self.refresh_host_agent_status(cx);
        self.sync_desktop_playback(cx);
        self.sync_system_source(cx);
        self.sync_sidebar_files(cx);
        self.sync_script_library();
        self.sync_history_panel(window,cx);
        self.sync_side_panel_live_snapshot(cx);
        if std::mem::take(&mut self.side_panel_state.last_closed_needs_terminal_refocus)
            && self.side_panel_state.active_tab_id == self.active_tab_id
            && !self.side_panel_state.open && self.workbench_unobstructed()
            && !window.has_active_dialog(cx)
        {
            if let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id) {
                workspace.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
            }
        }
        // A selection can open Catty while its former scope is still parked.
        // Resolve the actual terminal/workspace before attaching it to the draft.
        let active_host=self.tabs.iter().find(|tab|tab.id==self.active_tab_id).and_then(|tab|tab.host_id.as_deref());
        self.side_panel_state.ai.chat_scope=self.chat_history_scope(&self.active_tab_id,active_host,cx);
        let chat_visible=self.side_panel_state.open && self.side_panel_state.has_tool(SidePanelTool::AiCatty);
        crate::chrome::side_panel::ai_chat::sync_visible_panel(&self.side_panel_state.ai,chat_visible,window,cx);
        if let Some(selections) = self.pending_ai_selections.remove(&self.active_tab_id) {
            self.side_panel_state.open_tool(SidePanelTool::AiCatty);
            let key = crate::chrome::side_panel::ai_chat::composer_input_key(&self.side_panel_state.ai, &self.side_panel_state.ai.terminal_scope);
            UiInputRegistry::ensure_textarea(
                &key,
                "",
                "Ask Catty about this session...",
                window,
                cx,
            );
            for text in selections{crate::chrome::side_panel::ai_chat::attach_terminal_selection(self.input_owner, &self.side_panel_state.ai,&text,cx);}
            UiInputRegistry::focus(&key, window, cx);
        }
        let (tokens, window_opacity, frosted_glass_active, ui_font_family) = {
            let store = self.appearance.read(cx);
            (
                store.tokens(),
                store.window_opacity,
                store.frosted_glass_active(),
                store.effective_ui_font_family(),
            )
        };
        // Plugin views use the main palette, not transient animation frames or a terminal override.
        if self.window_role == ShellWindowRole::Primary {
            crate::runtime::plugin_host_views::update_environment(
                crate::ui_bridge::to_ui_tokens(&tokens),
                ui_font_family.clone(),
                cx,
            );
        }
        let work_tokens = self.active_chrome_tokens(cx);
        let protected = tokens.plugin_security_contrast().is_some();
        let animates = work_tokens.is_none() && !protected;
        let work_tokens = work_tokens.unwrap_or(tokens);
        let target = if protected { tokens } else { work_tokens };
        let main_revision = self.appearance.read(cx).main_palette_revision;
        let tokens=self.theme_transition.paint(target,main_revision,&self.active_tab_id,true,animates,window,cx);
        self.update_active_window_title(window, cx);
        let presented_tabs = self.presented_terminal_tabs(cx);
        let is_translucent = window_opacity < 1.0;

        if cx.reduce_motion() && self.vault_toolbar_anim.is_animating() {
            self.vault_toolbar_anim = ToolbarCollapseAnim::Idle {
                openness: if self.vault_aside.is_some_and(VaultAsideKind::collapses_host_toolbar) { 0.0 } else { 1.0 },
            };
        }

        let toolbar_openness = self.vault_toolbar_anim.sample(Instant::now());
        if self.vault_toolbar_anim.is_animating() && !self.vault_toolbar_anim_frame_scheduled {
            self.vault_toolbar_anim_frame_scheduled = true;
            let weak = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.vault_toolbar_anim_frame_scheduled = false;
                    this.vault_toolbar_anim.advance(Instant::now());
                    cx.notify();
                });
            });
        }

        let active_tab_id = self.active_tab_id.clone();
        if self.window_role == ShellWindowRole::Primary {
            plugin_application_menu::update_appearance(&tokens, cx);
            let workspaces = &self.workspace_controller;
            crate::runtime::plugin_host_views::terminal::sync(
                &mut self.side_panel_state,
                &active_tab_id,
                |tab, sid, cx| workspaces.get_workspace(tab).is_some_and(|ws| ws.read(cx).has_session(sid)),
                cx,
            );
            crate::runtime::plugin_host_views::update_visibility(active_tab_id == VAULT_TAB_ID, self.app_locked, cx);
        }
        let viewport_width: f32 = window.viewport_size().width.into();

        let playback_fullscreen = self.log_replays.get(&active_tab_id).is_some_and(|r| r.playback.fullscreen);
        let remote_fullscreen = self.remote_fullscreen.sync(if self.app_locked { "" } else { &active_tab_id }, window, cx);
        let work_surface = !remote_fullscreen && !playback_fullscreen && self.is_work_surface(&active_tab_id);
        let tree_enabled = cx.global::<crate::chrome::vault::HostListPreferences>().show_host_tree_sidebar;
        let tree_surface = work_surface && tree_enabled;
        let tree_active = tree_surface && self.sidebar_open;
        if tree_active {
            self.last_visible_tree_tokens = Some(work_tokens);
        }
        let tree_tokens = self.last_visible_tree_tokens.unwrap_or(work_tokens);
        let resize = ResizeLayoutGlobal::snapshot(self.input_owner, cx);
        let host_editor_width = ResizeLayoutGlobal::host_editor_drag_width(self.input_owner, cx)
            .unwrap_or(self.host_editor_width);
        let tree_dragging = resize.active_drag.is_some_and(|d| d.target == ResizeTarget::HostTree);
        let (tree_fraction, tree_animating) = self.sidebar_motion.sample(cx.background_executor().now(), tree_surface, self.sidebar_open && tree_enabled, tree_dragging || cx.reduce_motion());
        if tree_animating { window.on_next_frame(|w, _| w.refresh()); }
        let tree_width = resize.dims.host_tree_width * tree_fraction;
        cx.set_global(netcatty_terminal::WorkspaceCornerRadii::default());
        let mut terminal_tools_slot = false;
        let body: AnyElement = if active_tab_id.starts_with(crate::runtime::plugin_host_views::overlay::PREFIX) {
            self.render_plugin_placement(true,window,cx).unwrap_or_else(||div().size_full().into_any_element())
        } else if active_tab_id == VAULT_TAB_ID {
            let search_query = self.vault_search_input.read(cx).value().to_string();
            let filter_query = crate::chrome::vault::host_filter_query(&search_query);
            let hosts_visible = self.vault_nav_section == VaultNavSection::Hosts;
            let search_matches = self.vault_runtime.as_ref().filter(|_| hosts_visible && !filter_query.is_empty()).map(|vault| {
                let query = netcatty_domain::vault_search::VaultSearch::new(filter_query);
                vault.payload().hosts.iter().filter(|h| query.matches(h)).map(|h| h.id.clone()).collect::<HashSet<_>>()
            });
            if hosts_visible {
                self.sync_vault_tree_filter(filter_query, search_matches.as_ref());
            }
            let all_tags = self.all_tags();
            let available_groups: Vec<String> =
                self.groups.iter().map(|g| g.path.clone()).collect();
            let width = crate::chrome::vault::visible_inline_host_editor_width(
                host_editor_width, viewport_width, resize.dims.vault_sidebar_width, &tokens,
            );
            let (host_aside, local_shell_aside) = self.host_editor_views(&available_groups, width, cx);

            let mut host_meta: HashMap<String, HostCardMeta> = HashMap::new();
            if let Some(vr) = self.vault_runtime.as_ref().filter(|_| hosts_visible) {
                host_meta.reserve(vr.payload().hosts.len());
                for (original_index,domain_host) in vr.payload().hosts.iter().enumerate() {
                    let avatar_override = host_avatar_override(domain_host);
                    host_meta.insert(
                        domain_host.id.clone(),
                        HostCardMeta {
                            original_index, order: domain_host.order,
                            last_connected_at:domain_host.last_connected_at.unwrap_or(0),
                            pinned: domain_host.pinned.unwrap_or(false),
                            companions:crate::chrome::protocol_visuals::CompanionDesktops::from_host(domain_host),
                            has_notes: domain_host
                                .notes
                                .as_deref()
                                .is_some_and(|n| !crate::chrome::vault::notes::trim_note_field(n).is_empty()),
                            managed: domain_host
                                .managed_source_id
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty()),
                            avatar_override,
                        },
                    );
                }
            }

            let props = VaultRenderProps {
                tree_hosts: self.vault_runtime.as_ref().map_or(&[], |v| v.payload().hosts.as_slice()),
                group_configs: self.vault_runtime.as_ref().map_or(&[], |v| v.payload().group_configs.as_slice()),
                custom_groups: self.vault_runtime.as_ref().map(|vault| vault.payload().custom_groups.as_slice()).unwrap_or_default(),
                tokens: &tokens,
                groups: &self.groups,
                ungrouped_hosts: &self.ungrouped_hosts,
                host_meta: &host_meta,
                search_matches: search_matches.as_ref(),
                viewport: &self.vault_host_viewport,
                list_focus: &self.vault_list_focus,
                focused_item: self.vault_focused_item.as_ref(),
                show_recent_hosts: cx.global::<crate::chrome::vault::HostListPreferences>().recent,
                only_ungrouped_at_root: cx.global::<crate::chrome::vault::HostListPreferences>().only_ungrouped,
                nav_section: self.vault_nav_section,
                sidebar_collapsed: resize.dims.vault_sidebar_width < crate::model::VAULT_SIDEBAR_LABEL_THRESHOLD,
                view_mode: self.vault_view_mode,
                sort_mode: self.vault_sort_mode,
                search_input: &self.vault_search_input,
                search_query: search_query.as_str(),
                all_tags: &all_tags,
                selected_tags: &self.vault_selected_tags,
                tag_fields: self.vault_tag_fields.as_ref(),
                selected_group_path: self.vault_selected_group_path.as_deref(),
                editing_group_path: self.aside_editing_group_path.as_deref(),
                tree_expanded_paths: self.vault_tree_filter.as_ref().map_or(&self.vault_tree_expanded_paths, |f| &f.expanded),
                multi_select_mode: self.vault_multi_select,
                selected_host_ids: &self.vault_selected_hosts,
                live_session_count: self.live_session_count(),
                active_dropdown: self.vault_dropdown,
                dropdown_anchors: self.vault_dropdown_anchors.clone(),
                active_aside: match self.vault_nav_section {
                    VaultNavSection::Hosts => self.vault_aside,
                    VaultNavSection::Keychain if self.vault_subpages.keychain.export_picker.is_some()
                        && self.aside_editing_host_id.is_none() =>
                        self.vault_aside.filter(|kind| *kind == VaultAsideKind::Host),
                    _ => None,
                },
                toolbar_openness,
                translucent_window: is_translucent,
                host_aside: &host_aside,
                local_shell_aside: &local_shell_aside,
                active_modal: self.vault_modal,
                import_step: self.vault_import_step,
                plugin_import: self.plugin_import.as_ref().map(|state| &state.ui),
                import_progress: self.vault_import_progress.as_ref(),
                managed_groups: self.vault_runtime.as_ref().and_then(|vault|vault.snapshot().payload.extras.get("managedSources")).and_then(|sources|sources.as_array()).into_iter().flatten().filter_map(|s|s["groupName"].as_str().map(str::to_owned)).collect(),
                import_destination: &self.import_destination,
                new_group_input: &self.new_group_input,
                new_group_parent: self.new_group_parent.as_deref(),
                viewport_width,
                subpages: &self.vault_subpages,
            };

            render_vault_view(self.input_owner,
                &props,
                |view: &mut Self, action, window, cx| view.handle_vault_action(action, window, cx),
                window,
                cx,
            )
            .into_any_element()
        } else if let Some(replay) = self.log_replays.get(&active_tab_id) {
            crate::chrome::vault::logs::render_connection_logs_view(&tokens, replay, |s:&mut Self,action,w,cx|
                s.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Logs(action)),w,cx), cx).into_any_element()
        } else if active_tab_id.starts_with(EDITOR_TAB_ID_PREFIX) && self.editor_state.is_open() {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .overflow_hidden()
                .child(render_editor_view(
                    &tokens,
                    &self.editor_state,
                    |view: &mut Self, action, _, cx| view.handle_editor_action(action, cx),
                    cx,
                ))
                .into_any_element()
        } else if active_tab_id == SFTP_TAB_ID {
            self.sftp_state.connect_initial_local_if_empty();
            self.load_initial_sftp_local(cx);
            let all_hosts = self.all_hosts_flat();
            let connected_hosts = self.sftp_connected_hosts(cx);
            div().relative().flex_1().min_h_0().w_full().flex()
                .child(render_sftp_view(
                    window,
                    &tokens,
                    &self.sftp_state,
                    self.loading_editor_pane(),
                    &all_hosts,
                    &connected_hosts,
                    self.remote_editor_label(),
                    |view: &mut Self, action, w, cx| {
                        view.prepare_sftp_file_menu(&action, w, cx);
                        view.handle_sftp_action(action, cx);
                    },
                    cx,
                ))
                .into_any_element()
        } else if let Some(active_tab) = self.active_work_tab().cloned() {
            let active_host = active_tab
                .host_id
                .as_deref()
                .and_then(|id| self.host_by_id(id))
                .cloned();

            let surface_width = (viewport_width - tree_width).max(0.0);
            let surface_height = (window.viewport_size().height.as_f32() - crate::chrome::top_tabs::titlebar_height(cx)).max(0.0);
            self.side_panel_state.available_surface_width = surface_width;
            self.side_panel_state.available_surface_height = surface_height;
            self.side_panel_state.terminal_layer_width = surface_width;
            let sp_size = self.side_panel_state.clamped_shell_size();
            let live_for_corners = self.workspace_controller.get_workspace(&active_tab.id);
            let visible = !remote_fullscreen && self.side_panel_state.open;
            let zoomed = live_for_corners.as_ref().is_some_and(|ws| {
                ws.update(cx, |ws, cx| {
                    ws.set_side_panel_visible(visible, cx);
                    ws.magnified_session_id.is_some()
                })
            });
            let side_panel_w = if visible && !zoomed
                && self.side_panel_state.dock != SidePanelDock::Bottom
            {
                sp_size
            } else {
                0.0
            };
            let pane_width = (viewport_width
                - tree_width
                - side_panel_w)
            .max(320.0);
            let active_host_label = active_host
                .as_ref()
                .map(|h| h.label.as_str())
                .unwrap_or(active_tab.title.as_str());
            if self.side_panel_state.open { self.sync_theme_panel(cx); }
            if self.side_panel_state.open && self.side_panel_state.has_tool(SidePanelTool::Scripts) {
                self.side_panel_state.scripts.focused_session_id =
                    self.workspace_controller.focused_session_id(&active_tab.id, cx);
            }
            if self.side_panel_state.open && self.side_panel_state.has_tool(SidePanelTool::AiCatty) {
                self.side_panel_state.ai.locations=self.chat_locations(cx);
                self.side_panel_state.ai.mention_hosts=self.mention_hosts(&active_tab,cx);
                self.side_panel_state.ai.has_mentionable_notes=!self.vault_subpages.notes.notes.is_empty();
            }
            terminal_tools_slot = true;
            let (compose_open, focus_mode) = live_for_corners
                .as_ref()
                .map(|ws| {
                    let ws = ws.read(cx);
                    (
                        ws.compose_bar_open(cx),
                        ws.view_mode == netcatty_terminal::WorkspaceViewMode::Focus,
                    )
                })
                .unwrap_or((false, false));
            cx.set_global(netcatty_terminal::WorkspaceCornerRadii::resolve(
                netcatty_terminal::WorkspaceCornerContext {
                    window_radius: netcatty_terminal::WorkspaceCornerRadii::window_radius(
                        cfg!(target_os = "macos"),
                        window.is_fullscreen(),
                    ),
                    compose_open,
                    focus_mode,
                    host_tree_open: tree_width > 0.,
                    dock: self.side_panel_state.open.then_some(match self.side_panel_state.dock {
                        SidePanelDock::Left => netcatty_terminal::WorkspaceDockEdge::Left,
                        SidePanelDock::Right => netcatty_terminal::WorkspaceDockEdge::Right,
                        SidePanelDock::Bottom => netcatty_terminal::WorkspaceDockEdge::Bottom,
                    }),
                },
            ));
            let side_panel_el = (self.side_panel_state.open && !remote_fullscreen).then(|| {
                if let Some(tab) = self.forwarded_browser_tab() {
                    self.terminal_tools_panel(&tokens, &tab.id, &tab.title, cx)
                } else {
                    self.terminal_tools_panel(&tokens, &active_tab.id, active_host_label, cx)
                }
            });
            let dock = self.side_panel_state.dock;
            let live_ws = self.workspace_controller.get_workspace(&active_tab.id);
            let live_rd = self.rdp_vnc_controller.snapshot(&active_tab.id);
            let displayed_tab = active_tab.id.clone();
            let guard_live_terminal = cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                // The old tab can still own the painted hit targets after the tab strip
                // has selected its successor. A late click must not focus its terminal.
                if event.button == gpui_kit::MouseButton::Left && shell.active_tab_id != displayed_tab {
                    if let Some(active) = shell.workspace_controller.get_workspace(&shell.active_tab_id) {
                        active.update(cx, |workspace, cx| workspace.focus_active_pane(window, cx));
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let center_el = terminal_pane::render_center_pane(self.input_owner,
                &tokens,
                &active_tab,
                active_host.as_ref(),
                pane_width,
                live_ws,
                live_rd.as_ref(),
                guard_live_terminal,
                |view: &mut Self, action, _, cx| view.handle_terminal_topbar_action(action, cx),
                |view: &mut Self, action, _, cx| view.handle_remote_desktop_action(action, cx),
                cx,
            )
            .into_any_element();

            // Keep the side panel as the first child for every dock. GPUI has no
            // flex `order`, so row/column reverse places Right and Bottom docks
            // without remounting the panel when the dock cycles.
            let workspace_row = div()
                .id("terminal-workspace-row")
                .debug_selector(|| "terminal-workspace-row".into())
                .flex_1()
                .min_w_0()
                .min_h_0()
                .when(dock == SidePanelDock::Bottom, |row| row.w_full())
                .when(dock != SidePanelDock::Bottom, |row| row.h_full())
                .relative()
                .child(center_el)
                // An auth or certificate prompt occludes the canvas. Receive tab
                // drops above it without letting ordinary clicks through the prompt.
                .when(crate::chrome::top_tabs::dragging_tab(cx), |row| {
                    row.child(div().id("workspace-tab-drop-layer").absolute().inset_0()
                        .children(self.desktop_drop_preview())
                        .on_drop(cx.listener(|shell, drag: &crate::chrome::top_tabs::TopTabDrag, _, cx| {
                            shell.drop_tab_on_workspace(&drag.tab_id, cx);
                        })))
                })
                .on_drag_move::<crate::chrome::top_tabs::TopTabDrag>(cx.listener(
                    |shell, event: &gpui_kit::DragMoveEvent<crate::chrome::top_tabs::TopTabDrag>, _, cx| {
                        let dragged = event.drag(cx).tab_id.clone();
                        let position = event.event.position;
                        shell.update_stage_drag(&dragged, position, event.bounds, cx);
                    },
                ))
                .on_drop(cx.listener(
                    |shell, drag: &crate::chrome::top_tabs::TopTabDrag, _, cx| {
                        shell.drop_tab_on_workspace(&drag.tab_id, cx);
                    },
                ));

            let mut stage = div()
                .id("terminal-workspace")
                .debug_selector(|| "terminal-workspace".into())
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .overflow_hidden();
            stage = match dock {
                SidePanelDock::Left => stage.flex_row(),
                SidePanelDock::Right => stage.flex_row_reverse(),
                SidePanelDock::Bottom => stage.flex_col_reverse(),
            };
            if let Some(panel) = side_panel_el {
                // Electron places an 8px hit area across the panel's existing 1px border.
                // Paint the hit area last so it also catches presses on the terminal side.
                let handle = match dock {
                    SidePanelDock::Right => resize_drag_handle("shell-side-panel-resize-right", ResizeTarget::SidePanelRight, sp_size, surface_width)
                        .absolute().top_0().bottom_0().right(px(sp_size - 5.)).w(px(8.)),
                    SidePanelDock::Left => resize_drag_handle("shell-side-panel-resize-left", ResizeTarget::SidePanelLeft, sp_size, surface_width)
                        .absolute().top_0().bottom_0().left(px(sp_size - 5.)).w(px(8.)),
                    SidePanelDock::Bottom => resize_drag_handle("shell-side-panel-resize-bottom", ResizeTarget::SidePanelBottom, sp_size, surface_height)
                        .absolute().left_0().right_0().bottom(px(sp_size - 5.)).h(px(8.)),
                };
                if zoomed {
                    // Keep tools mounted while the terminal spans the entire stage.
                    stage.child(panel).child(workspace_row.absolute().inset_0().size_full().occlude()).into_any_element()
                } else {
                    stage.child(panel).child(workspace_row).child(handle).into_any_element()
                }
            } else {
                stage.child(workspace_row).into_any_element()
            }
        } else {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(tokens.background)
                .into_any_element()
        };

        if !playback_fullscreen && std::mem::take(&mut self.desktop_playback_entered_fullscreen) && window.is_fullscreen() { window.toggle_fullscreen(); }
        let forwarded = self.forwarded_browser_tab().filter(|_| !terminal_tools_slot)
            .map(|tab| (tab.id.clone(), tab.title.clone()));
        let body = if let Some((tab, label)) = forwarded {
            self.side_panel_state.available_surface_width = viewport_width;
            self.side_panel_state.available_surface_height =
                (window.viewport_size().height.as_f32() - crate::chrome::top_tabs::titlebar_height(cx)).max(0.0);
            self.side_panel_state.terminal_layer_width = viewport_width;
            let panel = self.terminal_tools_panel(&tokens, &tab, &label, cx);
            if self.side_panel_state.dock == SidePanelDock::Bottom {
                div().flex_1().min_w_0().min_h_0().flex().flex_col().child(body).child(panel).into_any_element()
            } else if self.side_panel_state.dock == SidePanelDock::Left {
                div().flex_1().min_w_0().min_h_0().flex().child(panel).child(body).into_any_element()
            } else {
                div().flex_1().min_w_0().min_h_0().flex().child(body).child(panel).into_any_element()
            }
        } else { body };
        let body = if work_surface {
            let tree_host = tree_active.then(|| self.host_tree_active_host(cx)).flatten();
            div()
                .id("netcatty-body-row")
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                // Left 220px host tree sidebar (28px rows, AvatarSize::Xs)
                .when(tree_width > 0. || self.sidebar_open && tree_enabled, |this| {
                    let contents = host_tree::render_host_tree_sidebar(window,
                        &tree_tokens, &self.vault_host_viewport, &self.sidebar_host_viewport,
                        self.vault_runtime.as_ref().map(|v| v.payload()), &self.sidebar_toolbar_layout,
                        &self.groups,
                        &self.ungrouped_hosts,
                        &self.vault_tree_expanded_paths,
                        tree_host.as_deref(),
                        |view: &mut Self, path, window, cx| view.toggle_group(path, window, cx),
                        |view: &mut Self, host_id, window, cx| {
                            view.select_host(host_id, window, cx)
                        },
                        |view: &mut Self,id,p,_,cx|view.activate_vault_host_protocol(id,p,cx),
                        |view: &mut Self, host_id, window, cx| {
                            view.handle_vault_action(
                                VaultAction::OpenHostContextMenu(host_id),
                                window,
                                cx,
                            );
                        },
                        |view: &mut Self,a,w,cx|view.handle_vault_action(a,w,cx),
                        |view: &mut Self,action,w,cx|{
                            use host_tree::ToolbarAction;
                            match action{
                                ToolbarAction::NewHost=>view.open_new_host_aside(HostProtocol::Ssh,w,cx),
                                ToolbarAction::LocalShell=>view.on_new_local_shell_action(&NewLocalShellAction,w,cx),
                                ToolbarAction::Close=>view.toggle_sidebar(w,cx),
                                ToolbarAction::Customize(change)=>{
                                    if let Some(settings)=&mut view.settings_runtime{
                                        match settings.update_local_ui(host_tree::toolbar::KEY,|raw:&mut serde_json::Value|{let mut layout=host_tree::toolbar::Layout::load(raw);layout.apply(change);*raw=layout.value();}){
                                            Ok(raw)=>view.sidebar_toolbar_layout=host_tree::toolbar::Layout::load(&raw),
                                            Err(e)=>{toast_error(e.to_string(),None);}
                                        }
                                    }else{view.sidebar_toolbar_layout.apply(change);}
                                }

                                ToolbarAction::CancelRename=>{ view.cancel_vault_name(cx); }
                                ToolbarAction::NewGroup=>view.new_tree_group("",w,cx),
                                ToolbarAction::Expand|ToolbarAction::Collapse=>{
                                    let paths=if matches!(action,ToolbarAction::Expand){view.groups.iter().flat_map(|g|netcatty_domain::host_tree::ancestor_group_paths(&g.path)).collect()}else{HashSet::new()};
                                    view.update_saved_tree_expansion(|current|*current=paths);
                                }
                            }cx.notify();
                        },
                        cx,
                    );
                    this.child(div().id("host-tree-shell").debug_selector(|| "host-tree-shell".into())
                        .relative().w(px(tree_width)).h_full().flex_shrink_0().overflow_hidden().child(contents)
                        .when(!self.sidebar_open || !tree_enabled, |shell| shell.child(div().absolute().inset_0().occlude())))
                })
                .child(div().id("work-surface").debug_selector(|| "work-surface".into())
                    .flex().flex_1().min_w_0().h_full().child(body)).into_any_element()
        } else { body };

        let work_editor = self.vault_aside.filter(|_| work_surface).map(|kind| {
            let choices = self.vault_runtime.as_ref().map(|store| {
                let payload = store.payload();
                netcatty_domain::host_tree::work_editor_choices(&payload.hosts, &payload.custom_groups, &payload.group_configs)
            }).unwrap_or_default();
            crate::chrome::vault::sync_host_editor_catalog(self.input_owner, &self.vault_subpages, &choices.tags, cx);
            let (host, local) = self.host_editor_views(&choices.groups, host_editor_width, cx);
            div().id("work-host-editor").debug_selector(|| "work-host-editor".into())
                .absolute().top_0().bottom_0().flex()
                .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |el| el.left_0())
                .when(!netcatty_ui::i18n::Messages::current(cx).is_rtl(), |el| el.right_0())
                .child(crate::chrome::vault::render_host_editor_panel(self.input_owner, kind, &tokens, &host, &local,
                    self.aside_editing_group_path.as_deref().unwrap_or_default(), viewport_width, |view: &mut Self, action, w, cx| view.handle_vault_action(action, w, cx), cx))
        });

        let transfer_badge = global_center::badge(&self.sftp_state.transfers);
        let (window_opacity_pct, theme_mode_pref) = {
            let store = self.appearance.read(cx);
            (store.window_opacity_pct(), store.theme_mode)
        };

        let version=self.sync_runtime.try_lock().ok().map(|rt|rt.state().local_version);
        let sync_summary=crate::chrome::settings::sync_overview::header(self.settings_runtime.as_ref(),version,cx);
        let body_with_overlays = div()
            .id("netcatty-body-stage")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(body)
            .children(work_editor)
            // Global popovers & overlays live inside body BELOW TopTabs so the
            // titlebar stays draggable even when locked or inspecting popovers (#15 #8)
            .when(
                !self.app_locked && self.top_bar_popover == Some(TopBarPopover::QuickControls),
                |this| {
                    this.child(render_quick_controls_popover(
                        &tokens,
                        window_opacity_pct,
                        theme_mode_pref,
                        tokens.resolved_mode == crate::theme::ResolvedThemeMode::Dark,
                        &self.quick_controls,
                        window,
                        |view: &mut Self, action, window, cx| {
                            view.handle_overlay_action(action, window, cx)
                        },
                        cx,
                    ))
                },
            )
            .when(
                !self.app_locked && self.top_bar_popover == Some(TopBarPopover::TransferCenter),
                |this| {
                    this.child(global_center::render(
                        &tokens,
                        &self.sftp_state,
                        |id| self.host_by_id(id).map(|host| {
                            if host.label.is_empty() { host.hostname.as_str() } else { host.label.as_str() }
                        }),
                        self.transfer_bucket,
                        &self.transfer_expanded,
                        self.transfer_show_background,
                        self.transfer_trigger_bounds.get(),
                        window,
                        |view: &mut Self, action, window, cx| {
                            view.handle_overlay_action(action, window, cx)
                        },
                        cx,
                    ))
                },
            )
            .when(
                !self.app_locked && self.top_bar_popover == Some(TopBarPopover::SyncStatus),
                |this| {
                    this.child(render_sync_status_popover(
                        &tokens,
                        &sync_summary,
                        self.sync_runtime.try_lock().ok().as_deref(),
                        self.sync_trigger_bounds.get(),window,
                        |view: &mut Self, action, window, cx| {
                            view.handle_overlay_action(action, window, cx)
                        },
                        cx,
                    ))
                },
            )
            .when(
                !self.app_locked && self.top_bar_popover == Some(TopBarPopover::TabOverflow),
                |this| {
                    this.child(render_tab_overflow_popover(
                        &self.tab_overflow, window,
                        &tokens,
                        &presented_tabs,
                        &self.editor_state.tabs,
                        &ordered_ids,
                        active_tab_id.as_str(),
                        |view: &mut Self, action, window, cx| {
                            view.handle_overlay_action(action, window, cx)
                        },
                        cx,
                    ))
                },
            )
            .when_some((!self.app_locked).then(|| self.tab_context_menu.as_ref()).flatten(), |this, menu| {
                let tab = self.tabs.iter().find(|tab| tab.id == menu.tab_id);
                let session_host = tab.and_then(|tab| tab.host_id.as_deref())
                    .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id));
                this.child(render_top_tab_context_menu(
                    &tokens,
                    menu,
                    match &menu.kind {
                        TopTabContextKind::FocusRow { session_id, .. } => self.workspace_desktop_tab(session_id, cx)
                            .map(|tab| tab.status)
                            .or_else(|| self.workspace_controller.sessions.get_session(session_id)
                                .map(|s| s.read(cx).display_status().into()))
                            .unwrap_or(SessionStatus::Disconnected),
                        _ => tab.map(|tab| tab.status).unwrap_or(SessionStatus::Disconnected),
                    },
                    self.workspace_controller.get_workspace(&menu.tab_id),
                    session_host,
                    window,
                    |view: &mut Self, action, window, cx| {
                        if let Some(menu) = &view.tab_context_menu {
                            menu.focus.restore(window, cx);
                        }
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
            .when(!self.app_locked && tree_active,|this|this.children(self.sidebar_group_overlays(&tokens,cx)))
            .when_some((!self.app_locked).then(|| self.host_context_menu.as_ref()).flatten(), |this, menu| {
                this.child(render_host_context_menu(
                    &tokens,
                    menu,
                    |view: &mut Self, action, window, cx| {
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
            .when(!self.app_locked && self.quick_connect.open, |this| {
                let (keys, identities) = self.quick_options();
                this.child(render_quick_connect_wizard(
                    &tokens,
                    &self.quick_connect,
                    &self.quick_connect_endpoint_input,
                    &self.quick_connect_username_input,
                    &self.quick_connect_password_input,
                    &self.quick_connect_domain_input,
                    &self.quick_connect_ports,
                    &keys,
                    &identities,
                    |view: &mut Self, action, window, cx| {
                        view.handle_overlay_action(action, window, cx)
                    },
                    cx,
                ))
            })
            .when_some((!self.app_locked).then(|| self.pending_delete_hosts.clone()).flatten(), |this, ids| {
                let count = ids.len();
                let summary = if count == 1 {
                    self.find_host_with_group(&ids[0])
                        .map(|(h, _)| h.label.clone())
                        .unwrap_or_else(|| "this host".to_string())
                } else {
                    format!("{count} selected hosts")
                };
                this.child(render_vault_delete_confirm_dialog(
                    &tokens,
                    count,
                    &summary,
                    move |view: &mut Self, _w, cx| {
                        if let Some(ids) = view.pending_delete_hosts.clone() {
                            match view.delete_hosts_by_id(&ids) {
                                Ok(()) => {
                                    view.pending_delete_hosts = None;
                                    view.vault_selected_hosts.clear();
                                    view.vault_multi_select = false;
                                }
                                Err(error) => { toast_error(error, None); }
                            }
                            cx.notify();
                        }
                    },
                    |view: &mut Self, _w, cx| {
                        view.pending_delete_hosts = None;
                        cx.notify();
                    },
                    cx,
                ))
            });

        let live_tab_agents: std::collections::HashMap<_,_> = self.tabs.iter().filter_map(|tab| {
            let id=self.workspace_controller.focused_session_id(&tab.id,cx)?;
            let session=self.workspace_controller.sessions.get_session(&id)?;
            Some((tab.id.clone(),session.read(cx).agent_icon(cx)?))
        }).collect();
        let mut live_tab_shells=std::collections::HashMap::new();
        for tab in self.tabs.iter().filter(|t|t.kind==WorkTabKind::Local) {
            let Some(session)=self.workspace_controller.focused_session_id(&tab.id,cx) else{continue};
            if let Some(TerminalLaunchSpec::Local(config))=self.workspace_controller.sessions.session_launch_spec(&session){
                if let Some(program)=config.program.as_deref() {
                    let icon=crate::chrome::shell_icon::ShellIcon::for_program(program,&config.args);
                    live_tab_shells.insert(tab.id.clone(),icon);
                }
            }
        }
        let editor_top_tabs: Vec<EditorTopTabItem> = self
            .editor_state
            .tabs
            .iter()
            .map(|t| EditorTopTabItem {
                id: t.id.clone(),
                file_name: t.title.clone(),
                tooltip: {
                    let host=self.vault_runtime.as_ref().and_then(|v|v.find_domain_host(&t.host_id));
                    format!("{}@{}:{}",host.map(|h|h.label.as_str()).unwrap_or(&t.host_id),host.map(|h|h.hostname.as_str()).unwrap_or(""),t.path)
                },
                path: t.path.clone(),
                detached: t.placement == crate::chrome::editor::EditorTabPlacement::Window,
                dirty: t.is_dirty(),
            })
            .collect();

        let app_lock_enabled = self
            .settings_runtime
            .as_ref()
            .is_some_and(|sr| sr.is_app_lock_configured());
        self.schedule_pending_deep_links(window, cx);
        if self.app_locked && !self.app_lock_presented {
            self.app_lock_presented = true;
            self.app_lock_input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.focus(window, cx);
            });
            self.maybe_schedule_auto_system_unlock(cx);
        } else if self.app_locked {
            self.maybe_schedule_auto_system_unlock(cx);
        } else {
            self.app_lock_presented = false;
        }
        if self.app_locked {
            self.app_lock_focus.sync_password_focus(self.app_lock_input.focus_handle(cx), &self.app_lock_state, window, cx);
        }
        let render_children = should_render_app_lock_gate_children(AppLockGateInput {
            initialized: self.app_lock_state.initialized,
            locked: self.app_locked,
            lock_reason: self.app_lock_state.reason,
            has_rendered_children: self.app_lock_state.has_rendered_children,
            force_render_children: false,
        });
        if render_children {
            self.app_lock_state.has_rendered_children = true;
        }
        if !self.session_activity.is_empty() {
            self.clear_tab_session_activity(&active_tab_id, cx);
        }
        let live_tab_workspace_meta: std::collections::HashMap<_, (usize, bool, bool)> = self
            .tabs
            .iter()
            .map(|tab| {
                let pane_count = self.restored_workspaces.get(&tab.id)
                    .map_or_else(|| self.workspace_controller.pane_count(&tab.id, cx), |ws| ws.root.pane_count());
                let is_workspace = pane_count > 1 || self.workspace_tab_ids.contains(&tab.id);
                let has_activity = self.tab_has_session_activity(&tab.id, cx)
                    || (is_workspace && self.workspace_controller.has_any_activity(&tab.id, cx));
                (tab.id.clone(), (pane_count, is_workspace, has_activity))
            })
            .collect();
        let active_toasts = ToastHub::global().snapshot();

        self.render_shell_root_chrome(
            super::render_root::ShellRootChromeArgs {
                ordered_ids,
                tokens,
                window_opacity,
                frosted_glass_active,
                ui_font_family,
                presented_tabs,
                is_translucent,
                active_tab_id,
                playback_fullscreen: playback_fullscreen || remote_fullscreen,
                tree_surface,
                tree_fraction,
                transfer_badge,
                sync_summary,
                body_with_overlays,
                live_tab_agents,
                live_tab_shells,
                editor_top_tabs,
                app_lock_enabled,
                render_children,
                live_tab_workspace_meta,
                active_toasts,
            },
            window,
            cx,
        )
    }
}
