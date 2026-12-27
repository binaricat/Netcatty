use super::*;

impl SidePanelState {
    pub fn apply(&mut self, action: SidePanelAction) {
        match action {
            SidePanelAction::OpenTool(tool) => {
                self.toolbar_popover = None;
                self.open_tool(tool);
            }
            SidePanelAction::OpenDomainTool(tool) => {
                self.toolbar_popover = None;
                self.open_domain_tool(tool);
            }
            SidePanelAction::ToggleExternalTool(tool) => {
                self.toolbar_popover = None;
                self.toggle_tool_from_external_trigger(tool);
            }
            SidePanelAction::ToggleSidePanel { fallback_tool } => {
                self.toolbar_popover = None;
                self.toggle_side_panel_for_tab(fallback_tool);
            }
            SidePanelAction::SwitchActiveTab(tab_id) => {
                self.switch_active_tab(tab_id);
            }
            SidePanelAction::ToggleTool(tool) => {
                self.toolbar_popover = None;
                if self.open && self.focused_tool() == Some(tool) {
                    if self.active_pane_count() <= 1 {
                        self.apply(SidePanelAction::ClosePanel);
                    } else if let Some(focused_id) = self
                        .active_layout()
                        .and_then(|l| get_focused_side_panel_pane(l).map(|(id, _)| id.to_string()))
                    {
                        self.apply(SidePanelAction::ClosePane(focused_id));
                    }
                } else {
                    self.open_tool(tool);
                }
            }
            SidePanelAction::SelectToolInPane { pane_id, tool } => {
                self.toolbar_popover = None;
                if let Some(existing) = self.tab_layouts.get(&self.active_tab_id).cloned() {
                    let focused = focus_side_panel_pane(&existing, &pane_id);
                    let updated = select_side_panel_tool(&focused, DomainSidePanelTool::from(tool));
                    self.commit_tab_layout(updated);
                } else {
                    self.open_tool(tool);
                }
            }
            SidePanelAction::CyclePaneTool(pane_id) => {
                if let Some(existing) = self.tab_layouts.get(&self.active_tab_id).cloned() {
                    let panes = collect_side_panel_panes(&existing.root);
                    let Some((_, current_domain)) = panes.iter().find(|(id, _)| *id == pane_id)
                    else {
                        return;
                    };
                    let Some(current_tool) = SidePanelTool::from_domain(current_domain) else {
                        return;
                    };
                    let current_pos = SidePanelTool::ALL
                        .iter()
                        .position(|t| *t == current_tool)
                        .unwrap_or(0);
                    for offset in 1..=SidePanelTool::ALL.len() {
                        let candidate =
                            SidePanelTool::ALL[(current_pos + offset) % SidePanelTool::ALL.len()];
                        if candidate == current_tool || !self.has_tool(candidate) {
                            let focused = focus_side_panel_pane(&existing, &pane_id);
                            let updated =
                                select_side_panel_tool(&focused, DomainSidePanelTool::from(candidate));
                            self.commit_tab_layout(updated);
                            break;
                        }
                    }
                }
            }
            SidePanelAction::SetDock(dock) => {
                self.dock = dock;
                self.toolbar_popover = None;
                if let Some(layout) = self.tab_layouts.get_mut(&self.active_tab_id) {
                    layout.dock = dock.into();
                }
                self.sync_active_tab_projection();
            }
            SidePanelAction::SetPanelSize(size) => {
                self.apply(SidePanelAction::SetPanelSizeWithGuard {
                    size,
                    commit_persist: true,
                });
            }
            SidePanelAction::SetPanelSizeWithGuard {
                size,
                commit_persist,
            } => {
                if !size.is_finite() {
                    return;
                }
                match self.dock {
                    SidePanelDock::Bottom => {
                        let clamped = clamp_terminal_side_panel_height(
                            size,
                            self.available_surface_height,
                            self.content_minimum_height(),
                        );
                        // Guard narrow bottom viewport from overwriting saved height (`sidepanel-082`).
                        if !commit_persist || clamped >= TERMINAL_SIDE_PANEL_MIN_HEIGHT {
                            self.panel_height = clamped;
                        }
                        self.panel_size = clamped;
                    }
                    SidePanelDock::Left | SidePanelDock::Right => {
                        let clamped = clamp_terminal_side_panel_width(
                            size,
                            self.available_surface_width,
                            self.content_minimum_width(),
                        );
                        self.panel_width = clamped;
                        self.panel_size = clamped;
                    }
                }
            }
            SidePanelAction::SetSurfaceMetrics {
                terminal_layer_width,
                available_surface_width,
                available_surface_height,
            } => {
                if terminal_layer_width.is_finite() && terminal_layer_width > 0.0 {
                    self.terminal_layer_width = terminal_layer_width;
                }
                if available_surface_width.is_finite() && available_surface_width > 0.0 {
                    self.available_surface_width = available_surface_width;
                }
                if available_surface_height.is_finite() && available_surface_height > 0.0 {
                    self.available_surface_height = available_surface_height;
                }
            }
            SidePanelAction::SplitPane(direction) => {
                self.toolbar_popover = None;
                let Some(next_tool) = self.available_split_tools().into_iter().next() else {
                    return;
                };
                self.apply(SidePanelAction::SplitPaneWithDomainTool {
                    direction,
                    tool: next_tool,
                    menu_pane_id: None,
                });
            }
            SidePanelAction::SplitPaneWithTool { direction, tool } => {
                self.apply(SidePanelAction::SplitPaneWithDomainTool {
                    direction,
                    tool: DomainSidePanelTool::from(tool),
                    menu_pane_id: None,
                });
            }
            SidePanelAction::SplitPaneWithDomainTool {
                direction,
                tool,
                menu_pane_id,
            } => {
                self.toolbar_popover = None;
                // Resolve at click time. A resize or session switch can happen
                // after the popover was drawn but before the user picks a tool.
                let axis_len = self.focused_pane_axis(direction);
                if let Some(source) = menu_pane_id {
                    let focused = self.active_layout().and_then(get_focused_side_panel_pane);
                    if !self.open
                        || !focused.is_some_and(|(id, _)| id == source)
                        || !axis_len.is_some_and(can_split_side_panel_pane_at_size)
                        || self.active_pane_count() >= MAX_SIDE_PANEL_PANES
                        || !self.available_split_tools().contains(&tool)
                    {
                        return;
                    }
                }
                if self.tab_layouts.get(&self.active_tab_id).is_none() {
                    let initial_tool = self
                        .panes
                        .first()
                        .map(|p| DomainSidePanelTool::from(p.tool))
                        .unwrap_or(DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Ai));
                    let initial_id = self
                        .panes
                        .first()
                        .map(|p| p.id.clone())
                        .unwrap_or_else(|| self.alloc_pane_id());
                    let mut init = create_side_panel_layout(initial_tool, initial_id);
                    init.dock = self.dock.into();
                    self.tab_layouts.insert(self.active_tab_id.clone(), init);
                }
                let Some(current) = self.tab_layouts.get(&self.active_tab_id).cloned() else {
                    return;
                };
                let target_pane_id = get_focused_side_panel_pane(&current)
                    .map(|(id, _)| id.to_string())
                    .unwrap_or_else(|| current.focused_pane_id.clone());
                let axis_len = axis_len.unwrap_or_else(|| self.unmeasured_split_axis(direction));
                let new_pane_id = self.alloc_pane_id();
                let new_split_id = self.alloc_split_id();
                let next = split_side_panel_pane(
                    &current,
                    &target_pane_id,
                    tool,
                    direction.to_domain(),
                    new_pane_id,
                    new_split_id,
                    axis_len,
                );
                self.commit_tab_layout(next);
            }
            SidePanelAction::ResizeSplit { split_id, sizes } => {
                if let Some(current) = self.tab_layouts.get(&self.active_tab_id).cloned() {
                    let next = resize_side_panel_split(&current, &split_id, &sizes);
                    self.tab_layouts.insert(self.active_tab_id.clone(), next);
                    self.sync_active_tab_projection();
                }
            }
            SidePanelAction::StepResizeSplit {
                split_id,
                divider_index,
                delta,
            } => {
                let Some(current) = self.tab_layouts.get(&self.active_tab_id).cloned() else {
                    return;
                };
                let Some(split_node) = find_split_node(&current.root, &split_id) else {
                    return;
                };
                let DomainSidePanelNode::Split {
                    direction,
                    children,
                    sizes,
                    ..
                } = split_node
                else {
                    return;
                };
                if divider_index + 1 >= children.len() {
                    return;
                }
                let mut next_sizes = normalized_split_sizes(children.len(), sizes);
                let pair_size = next_sizes[divider_index] + next_sizes[divider_index + 1];
                let axis_length = {
                    let map = self.split_bounds.lock();
                    let raw = map
                        .get(&split_id)
                        .map(|b| match direction {
                            DomainSplitDirection::Vertical => b.size.width.as_f32(),
                            DomainSplitDirection::Horizontal => b.size.height.as_f32(),
                        })
                        .unwrap_or(self.panel_size);
                    (raw - (children.len().saturating_sub(1) as f32) * SIDE_PANEL_SPLIT_DIVIDER_PIXELS)
                        .max(1.0)
                };
                if let Some((first_min, first_max)) =
                    get_side_panel_split_resize_bounds(split_node, divider_index, pair_size, axis_length)
                {
                    let first = (next_sizes[divider_index] + delta).clamp(first_min, first_max);
                    next_sizes[divider_index] = first;
                    next_sizes[divider_index + 1] = pair_size - first;
                    let updated = resize_side_panel_split(&current, &split_id, &next_sizes);
                    self.tab_layouts.insert(self.active_tab_id.clone(), updated);
                    self.sync_active_tab_projection();
                }
            }
            SidePanelAction::MagnifyPane(pane_id) => {
                self.toolbar_popover = None;
                if let Some(layout) = self.active_layout() {
                    if let Some((id, tool)) = collect_side_panel_panes(&layout.root)
                        .into_iter()
                        .find(|(id, _)| *id == pane_id)
                    {
                        self.tab_magnified_pane.insert(
                            self.active_tab_id.clone(),
                            MagnifiedSidePanelPane {
                                pane_id: id.to_string(),
                                tool: tool.clone(),
                            },
                        );
                        self.show_magnification_hint = true;
                    }
                }
            }
            SidePanelAction::RestoreMagnifiedPane => {
                self.show_magnification_hint = false;
                self.tab_magnified_pane.remove(&self.active_tab_id);
            }
            SidePanelAction::SaveLayoutAsDefault | SidePanelAction::ClearDefaultLayout => {
                self.popover_selected_index = None;
                self.toolbar_popover = None;
            }
            SidePanelAction::WithdrawPluginPane {
                tab_id,
                pane_id,
                tool,
            } => {
                if let Some(layout) = self.tab_layouts.get(&tab_id).cloned() {
                    let matches_pane = collect_side_panel_panes(&layout.root)
                        .iter()
                        .any(|(id, t)| *id == pane_id && **t == tool);
                    if matches_pane {
                        if let Some(next) = close_side_panel_pane_official(&layout, &pane_id) {
                            if let Some((_, focused_tool)) = get_focused_side_panel_pane(&next) {
                                self.tab_open_tools
                                    .insert(tab_id.clone(), focused_tool.clone());
                            }
                            self.tab_layouts.insert(tab_id.clone(), next);
                        } else {
                            self.tab_layouts.remove(&tab_id);
                            self.tab_open_tools.remove(&tab_id);
                        }
                        if self
                            .tab_magnified_pane
                            .get(&tab_id)
                            .is_some_and(|m| m.pane_id == pane_id)
                        {
                            self.tab_magnified_pane.remove(&tab_id);
                        }
                        self.sync_active_tab_projection();
                    }
                }
            }
            SidePanelAction::SetTabPlacement { tool_id, placement } => {
                let available = self.available_domain_tools();
                let effective = self.tab_layout.set_placement(&tool_id, placement, &available);
                // Close side panel only if hiding the active tool actually stuck (`sidepanel-127`).
                if effective == ToolbarItemPlacement::Hide
                    && self
                        .focused_domain_tool()
                        .as_ref()
                        .is_some_and(|t| domain_tool_id(t) == tool_id)
                {
                    self.apply(SidePanelAction::ClosePanel);
                }
            }
            SidePanelAction::MoveTab { tool_id, delta } => {
                let available = self.available_domain_tools();
                self.tab_layout.move_item(&tool_id, delta, &available);
                if let Some(SidePanelToolbarPopover::Customize { selected, .. }) = &mut self.toolbar_popover {
                    *selected = self.tab_layout.order.iter()
                        .filter(|tool| available.contains(tool))
                        .position(|tool| domain_tool_id(tool) == tool_id);
                }
            }
            SidePanelAction::ReorderTab {
                dragged_id,
                target_id,
                after,
            } => {
                self.tab_layout.reorder(&dragged_id, &target_id, after);
            }
            SidePanelAction::ResetTabLayout => {
                let plugins: Vec<DomainSidePanelTool> =
                    self.plugin_pages.iter().map(|p| p.tool.clone()).collect();
                self.tab_layout = SidePanelTabLayout::default();
                self.tab_layout.sync_plugin_tools(&plugins);
            }
            SidePanelAction::ToggleToolbarPopover(pop) => {
                self.toolbar_popover = if self.toolbar_popover == Some(pop)
                    && !matches!(pop, SidePanelToolbarPopover::Customize { .. }) {
                    None
                } else {
                    Some(pop)
                };
                self.popover_selected_index = match self.toolbar_popover {
                    None | Some(SidePanelToolbarPopover::Overflow | SidePanelToolbarPopover::SplitHorizontal | SidePanelToolbarPopover::SplitVertical) => None,
                    Some(SidePanelToolbarPopover::DockSelect) => SidePanelDock::ALL.iter().position(|dock| *dock == self.dock),
                    Some(_) => Some(0),
                };
            }
            SidePanelAction::StepToolbarPopover(delta) => {
                if self.toolbar_popover.is_some() {
                    let count = self.toolbar_popover_item_count().max(1);
                    self.popover_selected_index = Some(match self.popover_selected_index {
                        Some(cur) => cur.min(count - 1).saturating_add_signed(delta).min(count - 1),
                        None if delta < 0 => count - 1,
                        None => 0,
                    });
                }
            }
            SidePanelAction::CloseToolbarPopover => {
                self.toolbar_popover = None;
                self.popover_selected_index = None;
            }
            SidePanelAction::FocusPane(pane_id) => {
                self.toolbar_popover = None;
                self.tab_last_pane_focus.insert(
                    self.active_tab_id.clone(),
                    (pane_id.clone(), netcatty_terminal::workspace::next_interaction_seq()),
                );
                if let Some(current) = self.tab_layouts.get(&self.active_tab_id).cloned() {
                    let next = focus_side_panel_pane(&current, &pane_id);
                    if next != current {
                        self.commit_tab_layout(next);
                    }
                }
            }
            SidePanelAction::ClosePane(pane_id) => {
                self.toolbar_popover = None;
                if self
                    .tab_magnified_pane
                    .get(&self.active_tab_id)
                    .is_some_and(|m| m.pane_id == pane_id)
                {
                    self.tab_magnified_pane.remove(&self.active_tab_id);
                }
                let Some(current) = self.tab_layouts.get(&self.active_tab_id).cloned() else {
                    self.open = false;
                    return;
                };
                let closing_tool = collect_side_panel_panes(&current.root)
                    .into_iter()
                    .find(|(id, _)| *id == pane_id)
                    .map(|(_, t)| t.clone());
                if let Some(tool @ (SidePanelTool::HostBrowser | SidePanelTool::Sftp)) =
                    closing_tool.as_ref().and_then(SidePanelTool::from_domain)
                {
                    if tool == SidePanelTool::HostBrowser {
                        self.closed_browser_tabs.insert(self.active_tab_id.clone());
                    }
                    if let Some(mounted) = self.mounted_tabs_by_tool.get_mut(&tool) {
                        mounted.retain(|id| id != &self.active_tab_id);
                    }
                }
                if let Some(next) = close_side_panel_pane_official(&current, &pane_id) {
                    self.commit_tab_layout(next);
                } else {
                    self.tab_layouts.remove(&self.active_tab_id);
                    self.tab_open_tools.remove(&self.active_tab_id);
                    self.last_closed_needs_terminal_refocus = true;
                    self.sync_active_tab_projection();
                }
            }
            SidePanelAction::ClosePanel => {
                self.toolbar_popover = None;
                self.active_split_drag = None;
                self.tab_magnified_pane.remove(&self.active_tab_id);
                if let Some(current) = self.tab_layouts.remove(&self.active_tab_id) {
                    if let Some((focused_id, focused_tool)) = get_focused_side_panel_pane(&current)
                    {
                        self.tab_last_tool
                            .insert(self.active_tab_id.clone(), focused_tool.clone());
                        if let Some(builtin) = SidePanelTool::from_domain(focused_tool) {
                            self.focused_pane_id = focused_id.to_string();
                            self.panes = vec![SidePanelPane {
                                id: focused_id.to_string(),
                                tool: builtin,
                            }];
                        }
                    }
                }
                if let Some(mounted) = self.mounted_tabs_by_tool.get_mut(&SidePanelTool::HostBrowser) {
                    if let Some(index) = mounted.iter().position(|id| id == &self.active_tab_id) {
                        self.closed_browser_tabs.insert(mounted.remove(index));
                    }
                }
                if let Some(mounted) = self.mounted_tabs_by_tool.get_mut(&SidePanelTool::Sftp) {
                    mounted.retain(|id| id != &self.active_tab_id);
                }
                self.tab_open_tools.remove(&self.active_tab_id);
                self.last_closed_needs_terminal_refocus = true;
                self.sync_active_tab_projection();
            }

            // Tool 1: SFTP
            SidePanelAction::SftpSelectEntry(name)=>self.sftp.selected_entry=Some(name),
            SidePanelAction::SftpNavigateParent => {
                if !self.sftp.cwd.is_empty() {
                    let next_cwd = parent_posix_path(&self.sftp.cwd);
                    self.sftp.cwd = next_cwd.clone();
                    self.sftp.selected_entry = None;
                    self.sftp.status_notice = Some(format!("Navigated to {next_cwd}"));
                }
            }
            SidePanelAction::SftpOpenEntry(name) => {
                let is_dir = self
                    .sftp
                    .entries
                    .iter()
                    .find(|e| e.name == name)
                    .map(|e| e.is_dir)
                    .unwrap_or(false);
                if is_dir {
                    let next_cwd = if self.sftp.cwd.is_empty() || self.sftp.cwd == "/" {
                        format!("/{name}")
                    } else {
                        format!("{}/{name}", self.sftp.cwd.trim_end_matches('/'))
                    };
                    self.sftp.cwd = next_cwd.clone();
                    self.sftp.selected_entry = None;
                    self.sftp.status_notice = Some(format!("Opened {next_cwd}"));
                } else {
                    self.sftp.selected_entry = Some(name.clone());
                    self.sftp.status_notice = Some(format!("Selected {name}"));
                }
            }
            SidePanelAction::SftpToggleHostPicker => {
                self.sftp.host_picker_open = !self.sftp.host_picker_open;
                if !self.sftp.host_picker_open {
                    self.sftp.host_picker_query.clear();
                }
            }
            SidePanelAction::SftpSetHostPickerQuery(query) => {
                self.sftp.host_picker_query = query;
            }
            SidePanelAction::SftpSwitchHost(_) => {
                self.sftp.host_picker_open = false;
                self.sftp.host_picker_query.clear();
            }
            SidePanelAction::SftpToggleQueueCollapsed => {
                self.sftp.queue_collapsed = !self.sftp.queue_collapsed;
            }
            SidePanelAction::SftpNavigateHome
            | SidePanelAction::SftpGoToTerminalDirectory
            | SidePanelAction::SftpToggleTerminalDirectoryFollow
            | SidePanelAction::SftpRefresh
            | SidePanelAction::SftpUpload
            | SidePanelAction::SftpDownload(_) => {}
            // Tool 2: Host Browser
            SidePanelAction::BrowserChooseCertificate => {}
            SidePanelAction::BrowserDismissError => {
                self.browser.status_notice = None;
                self.browser.certificate_retry = false;
            }
            SidePanelAction::BrowserFocusAddress=>{}
            SidePanelAction::BrowserReorderTab{tab,before}=>{
                if tab==before || !self.browser.tabs.iter().any(|t|t.id==before) {return;}
                if let Some(from)=self.browser.tabs.iter().position(|t|t.id==tab) {
                    let moved=self.browser.tabs.remove(from);
                    let target=self.browser.tabs.iter().position(|t|t.id==before).expect("validated target");
                    self.browser.tabs.insert(target,moved);
                }
            }
            SidePanelAction::BrowserNewTab => {
                let id = uuid::Uuid::new_v4().to_string();
                self.browser.tabs.push(BrowserTabItem {
                    id: id.clone(),
                    title: "New Tab".to_string(),
                    url: String::new(),
                    loading: false,
                    history:Vec::new(),history_index:0,
                    can_go_back: false,
                    can_go_forward: false,
                });
                self.browser.active_tab_id = id;
                self.browser.url.clear();
                self.browser.loading = false;
            }
            SidePanelAction::BrowserSelectTab(tab_id) => {
                if let Some(tab) = self.browser.tabs.iter().find(|t| t.id == tab_id).cloned() {
                    self.browser.active_tab_id = tab.id;
                    self.browser.url = tab.url;
                    self.browser.loading = tab.loading;
                }
            }
            SidePanelAction::BrowserCloseTab(tab_id) => {
                if self
                    .browser
                    .site_icon_menu
                    .as_ref()
                    .is_some_and(|(id, _)| id == &tab_id)
                {
                    self.browser.site_icon_menu = None;
                }
                if self.browser.tabs.len() > 1 {
                    let Some(index)=self.browser.tabs.iter().position(|t| t.id==tab_id) else{return;};
                    self.browser.tabs.remove(index);
                    if self.browser.active_tab_id == tab_id {
                        let next=&self.browser.tabs[index.min(self.browser.tabs.len()-1)];
                        self.browser.active_tab_id=next.id.clone();
                        self.browser.url=next.url.clone();
                        self.browser.loading=next.loading;
                    }
                } else if self.browser.active_tab_id == tab_id {
                    let fresh = uuid::Uuid::new_v4().to_string();
                    let mut tab = HostBrowserPanelState::default().tabs.remove(0);
                    tab.id = fresh.clone();
                    self.browser.tabs = vec![tab];
                    self.browser.active_tab_id = fresh;
                    self.browser.url.clear();
                    self.browser.loading = false;
                }
            }
            SidePanelAction::BrowserSiteMenu(menu) => self.browser.site_icon_menu = menu,
            SidePanelAction::BrowserCancelSiteIcon => self.browser.site_icon_editor = None,
            SidePanelAction::BrowserEditSiteIcon(_) | SidePanelAction::BrowserResetSiteIcon(_) | SidePanelAction::BrowserSaveSiteIcon => {}
            SidePanelAction::BrowserToggleBookmarks => {
                self.browser.bookmarks_open = !self.browser.bookmarks_open;
                self.browser.downloads_open = false;
            }
            SidePanelAction::BrowserCancelBookmark => {
                self.browser.add_bookmark_open = false;
                self.browser.editing_bookmark = None;
                self.browser.bookmark_icon = Default::default();
                self.browser.status_notice = None;
            }
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            SidePanelAction::BrowserRecoverBookmarks => {}
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            SidePanelAction::BrowserImportBookmarksFile => {}
            SidePanelAction::BrowserNewBookmark => {
                self.browser.add_bookmark_open = true;
                self.browser.bookmarks_open = true;
                self.browser.editing_bookmark = None;
                self.browser.bookmark_shared = false;
                self.browser.status_notice = None;
            }
            SidePanelAction::BrowserEditBookmark(id)=>{
                self.browser.bookmarks_open=true;
                self.browser.add_bookmark_open=true;
                self.browser.editing_bookmark=Some(id);
                self.browser.status_notice=None;
            }
            SidePanelAction::BrowserBookmarkIconMode(mode) => {
                let draft=self.browser.icon_draft_mut();
                draft.mode=mode;
                draft.error=None;
                draft.busy=false;
                draft.revision=uuid::Uuid::new_v4();
            }
            SidePanelAction::BrowserBookmarkColor(color) => self.browser.icon_draft_mut().color=color,
            SidePanelAction::BrowserChooseBookmarkImage | SidePanelAction::BrowserDropBookmarkImage(_) => {}
            SidePanelAction::BrowserRemoveBookmarkImage => {
                let draft=self.browser.icon_draft_mut();
                draft.image=None;
                draft.filename=None;
                draft.error=None;
                draft.busy=false;
                draft.revision=uuid::Uuid::new_v4();
            }
            SidePanelAction::BrowserSetBookmarkScope(shared) => self.browser.bookmark_shared=shared,
            SidePanelAction::BrowserRemoveBookmark(id) => self.browser.bookmarks.retain(|b|b.id!=id),
            SidePanelAction::BrowserAddBookmark { title, url } => {
                match netcatty_domain::browser_bookmarks::new_browser_bookmark(self.browser.bookmark_owner.as_deref().unwrap_or("local"),self.browser.bookmark_shared,&title,&url,chrono::Utc::now().timestamp_millis()) {
                    Ok(bookmark)=>{self.browser.bookmarks.push(BrowserBookmark::from(&bookmark));self.browser.add_bookmark_open=false;self.browser.status_notice=None;}
                    Err(err)=>self.browser.status_notice=Some(err.to_string()),
                }
            }
            SidePanelAction::BrowserBack | SidePanelAction::BrowserForward => {
                let back=matches!(action, SidePanelAction::BrowserBack);
                if let Some(tab)=self.browser.active_tab_mut() {
                    let index=if back {tab.history_index.checked_sub(1)} else {tab.history_index.checked_add(1)};
                    if let Some((index,url))=index.and_then(|i|tab.history.get(i).cloned().map(|u|(i,u))) {
                        tab.history_index=index;
                        tab.can_go_back=index>0;
                        tab.can_go_forward=index+1<tab.history.len();
                        tab.url=url.clone();
                        self.browser.url=url;
                        self.browser.loading=false;
                    }
                }
            }
            SidePanelAction::BrowserReload => {
                self.browser.loading = true;
                self.browser.status_notice = None;
            }
            SidePanelAction::BrowserStop => {
                self.browser.loading = false;
                if let Some(tab) = self.browser.active_tab_mut() {
                    tab.loading = false;
                }
            }
            SidePanelAction::BrowserNavigateUrl(raw) | SidePanelAction::BrowserOpenBookmark(raw) => {
                let url=match netcatty_transport::host_browser::normalize_browser_url(&raw) {
                    Ok(url)=>url,Err(error)=>{self.browser.status_notice=Some(error.into());return;}
                };
                if let Some(tab)=self.browser.active_tab_mut() {
                    if tab.url != url {
                        tab.history.truncate(tab.history_index+1);
                        tab.history.push(url.clone());
                        tab.history_index=tab.history.len()-1;
                        tab.can_go_back=tab.history_index>0;
                        tab.can_go_forward=false;
                    }
                    tab.url=url.clone();
                    tab.title=url.trim_start_matches("http://").trim_start_matches("https://").to_string();
                    tab.loading=true;
                }
                self.browser.url=url;
                self.browser.loading=true;
                self.browser.status_notice=None;
            }
            SidePanelAction::BrowserToggleDownloads => {
                self.browser.downloads_open = !self.browser.downloads_open;
                self.browser.download_menu = None;
            }
            SidePanelAction::BrowserDownloadMenu(id,open) => {
                if open { self.browser.download_menu=Some(id); }
                else if self.browser.download_menu.as_ref()==Some(&id) { self.browser.download_menu=None; }
            }
            SidePanelAction::BrowserDownloadCommand(_, _) => {}
            SidePanelAction::BrowserToggleSocks5 => {} // Only the transport reports a connected route.

            // Tool 3: Scripts / Snippets
            SidePanelAction::ScriptsSetTab(tab) => {
                self.scripts.active_tab = tab;
            }
            SidePanelAction::ScriptsToggleRecord => {
                self.scripts.recording = !self.scripts.recording;
                self.scripts.status_notice = Some(if self.scripts.recording {
                    "Recording terminal commands into new script...".to_string()
                } else {
                    "Stopped recording script".to_string()
                });
            }
            SidePanelAction::ScriptsToggleSearch => {
                self.scripts.search_expanded = !self.scripts.search_expanded;
                if !self.scripts.search_expanded {
                    self.scripts.search_query.clear();
                }
            }
            SidePanelAction::ScriptsSetSearch(query) => {
                self.scripts.search_query = query;
            }
            SidePanelAction::ScriptsTogglePackage(pkg) => {
                if !self.scripts.expanded_packages.remove(&pkg) {
                    self.scripts.expanded_packages.insert(pkg);
                }
            }
            SidePanelAction::ScriptsExpandAllPackages => {
                for pkg in self.scripts.all_packages() {
                    self.scripts.expanded_packages.insert(pkg);
                }
            }
            SidePanelAction::ScriptsCollapseAllPackages => {
                self.scripts.expanded_packages.clear();
            }
            SidePanelAction::ScriptsToggleMultiSelect => {
                self.scripts.multi_select_mode = !self.scripts.multi_select_mode;
                if !self.scripts.multi_select_mode {
                    self.scripts.selected_snippet_ids.clear();
                }
            }
            SidePanelAction::ScriptsToggleSelectSnippet(id) => {
                if !self.scripts.selected_snippet_ids.remove(&id) {
                    self.scripts.selected_snippet_ids.insert(id);
                }
            }
            SidePanelAction::ScriptsClearSelection => {
                self.scripts.selected_snippet_ids.clear();
            }
            // Mutations that require a live vault or terminal are handled by NetcattyShell.
            SidePanelAction::ScriptsDeleteSelected => {}
            SidePanelAction::ScriptsOpenNewItem(mode) => {
                self.scripts.package_error = None;
                self.scripts.new_item_mode = if self.scripts.new_item_mode == Some(mode) {
                    None
                } else {
                    Some(mode)
                };
            }
            SidePanelAction::ScriptsCloseNewItem => {
                self.scripts.new_item_mode = None;
                self.scripts.package_error = None;
            }
            SidePanelAction::ScriptsClearPackageError => self.scripts.package_error = None,
            SidePanelAction::ScriptsCreateSnippet {
                name,
                package_path,
                command,
                is_script,
            } => {
                let name = name.trim().to_string();
                let command = command.trim().to_string();
                if !name.is_empty() && !command.is_empty() {
                    let pkg = package_path.trim().to_string();
                    let id = format!("snip-{}", self.scripts.next_snippet_seq);
                    self.scripts.next_snippet_seq += 1;
                    if !pkg.is_empty() {
                        if !self.scripts.packages.contains(&pkg) {
                            self.scripts.packages.push(pkg.clone());
                        }
                        self.scripts.expanded_packages.insert(pkg.clone());
                    }
                    self.scripts.snippets.push(ScriptSnippet {
                        id,
                        name: name.clone(),
                        package_path: pkg,
                        command,
                        is_script,
                    });
                    self.scripts.new_item_mode = None;
                    let kind = if is_script { "script" } else { "snippet" };
                    self.scripts.status_notice = Some(format!("Created {kind}: {name}"));
                }
            }
            SidePanelAction::ScriptsCreatePackage(name) => {
                match validate_script_package_name(&name, &self.scripts.packages) {
                    Ok(path) => {
                        self.scripts.packages.push(path.clone());
                        self.scripts.expanded_packages.insert(path);
                        self.scripts.new_item_mode = None;
                        self.scripts.package_error = None;
                    }
                    Err(error) => self.scripts.package_error = Some(error),
                }
            }
            SidePanelAction::ScriptsRowMenu(_, _) => {}
            SidePanelAction::ScriptsRunSnippet(_) => {}
            SidePanelAction::ScriptsStopRun(run_id) => {
                if let Some(run) = self.scripts.runs.iter_mut().find(|r| r.id == run_id) {
                    run.status = ScriptRunStatus::Stopped;
                    run.output_preview = "Terminated by user (SIGINT)".to_string();
                    self.scripts.status_notice = Some(format!("Stopped {}", run.name));
                }
            }
            SidePanelAction::ScriptsTogglePauseRun(run_id) => {
                if let Some(run) = self.scripts.runs.iter_mut().find(|r| r.id == run_id) {
                    run.status = match run.status {
                        ScriptRunStatus::Running => ScriptRunStatus::Paused,
                        ScriptRunStatus::Paused => ScriptRunStatus::Running,
                        other => other,
                    };
                }
            }
            SidePanelAction::ScriptsViewRunLogs(run_id) => {
                self.scripts.log_run_id = Some(run_id);
            }
            SidePanelAction::ScriptsCloseRunLogs => {
                self.scripts.log_run_id = None;
            }

            // Tool 4: Command History
            SidePanelAction::HistorySetScope(scope) => {self.history.scope=scope;self.history.selected_id=None;self.history.confirm_clear=false;}
            SidePanelAction::HistorySetSearch(query)=>self.history.search_query=query,
            SidePanelAction::HistorySelectEntry(id)=>self.history.selected_id=if self.history.selected_id.as_ref()==Some(&id){None}else{Some(id)},
            SidePanelAction::HistoryConfirmClear(open)=>self.history.confirm_clear=open,
            SidePanelAction::HistoryClear=>{self.history.global_entries.clear();self.history.confirm_clear=false;self.history.selected_id=None;}
            SidePanelAction::HistoryRefresh | SidePanelAction::HistoryDelete(_) | SidePanelAction::HistoryRunEntry(_) | SidePanelAction::HistorySaveSnippet(_) | SidePanelAction::HistoryInsertEntry(_) => {}
            SidePanelAction::ThemeSelect(theme_id) => {
                if !theme_id.trim().is_empty() {
                    self.theme_font.selected_theme_id = theme_id.clone();
                    self.theme_font.follow_app_theme = false;
                    self.theme_font.status_notice = Some(format!("Applied theme: {theme_id}"));
                }
            }
            SidePanelAction::ThemeSelectFont(font_family) => {
                self.theme_font.font_family = font_family.clone();
                self.theme_font.status_notice = Some(format!("Font: {font_family}"));
            }
            SidePanelAction::ThemeFontSizeDelta(delta) => {
                let next = (self.theme_font.font_size + delta)
                    .clamp(MIN_TERMINAL_FONT_SIZE, MAX_TERMINAL_FONT_SIZE);
                self.theme_font.font_size = next;
                self.theme_font.status_notice = Some(format!("Font size: {:.0}px", next));
            }
            SidePanelAction::ThemeSetFontWeight(weight) => {
                let clamped = (weight / 100).clamp(1, 9) * 100;
                self.theme_font.font_weight = clamped;
                self.theme_font.font_weight_overridden = true;
                self.theme_font.status_notice = Some(format!("Font weight: {clamped}"));
            }
            SidePanelAction::ThemeResetSelection => self.theme_font.theme_overridden = false,
            SidePanelAction::ThemeResetFontFamily => self.theme_font.font_family_overridden = false,
            SidePanelAction::ThemeResetFontSize => self.theme_font.font_size_overridden = false,
            SidePanelAction::ThemeResetFontWeight => {
                self.theme_font.font_weight = 400;
                self.theme_font.font_weight_overridden = false;
                self.theme_font.status_notice = Some("Reset font weight to global".to_string());
            }
            SidePanelAction::ThemeToggleFollowApp => {
                self.theme_font.follow_app_theme = !self.theme_font.follow_app_theme;
                self.theme_font.status_notice = Some(if self.theme_font.follow_app_theme {
                    "Terminal now follows app theme".to_string()
                } else {
                    "Using custom terminal theme override".to_string()
                });
            }

            other => self.apply_ai_and_system(other),
        }
    }
}
