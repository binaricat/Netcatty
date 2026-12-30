use super::*;

impl SidePanelState {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the active tab's recursive split-tree layout (if the side panel is open for `active_tab_id`).
    pub fn active_layout(&self) -> Option<&DomainSidePanelLayout> {
        self.tab_layouts.get(&self.active_tab_id)
    }

    /// Sync `self.open`, `self.panes`, `self.focused_pane_id`, and `self.panel_size`
    /// from the authoritative per-tab `tab_layouts` map so callers reading legacy fields
    /// always observe an exact projection of the active tab's split tree.
    pub fn sync_active_tab_projection(&mut self) {
        self.panel_size = match self.dock {
            SidePanelDock::Bottom => self.panel_height,
            SidePanelDock::Left | SidePanelDock::Right => self.panel_width,
        };
        if let Some(layout) = self.tab_layouts.get(&self.active_tab_id) {
            let collected = collect_side_panel_panes(&layout.root);
            // Magnification follows the pane ID. Switching tools in that pane
            // must also switch the overlay, even when initiated by a shortcut.
            if let Some(target) = self.tab_magnified_pane.get_mut(&self.active_tab_id) {
                if let Some((_, tool)) = collected.iter().find(|(id, _)| *id == target.pane_id) {
                    target.tool.clone_from(tool);
                }
                // A workspace remap can project a transient layout without the target.
                // The visibility query checks membership. Close and prune own cleanup.
            }
            self.open = !collected.is_empty();
            self.focused_pane_id = get_focused_side_panel_pane(layout)
                .map(|(id, _)| id.to_string())
                .unwrap_or_else(|| layout.focused_pane_id.clone());
            self.panes = collected
                .into_iter()
                .filter_map(|(id, tool)| {
                    SidePanelTool::from_domain(tool).map(|builtin| SidePanelPane {
                        id: id.to_string(),
                        tool: builtin,
                    })
                })
                .collect();
            if let DomainSidePanelNode::Split { direction, .. } = &layout.root {
                self.split_direction = SplitDirection::from_domain(*direction);
            }
        } else {
            self.open = false;
            if let Some(last) = self.tab_last_tool.get(&self.active_tab_id) {
                if let Some(builtin) = SidePanelTool::from_domain(last) {
                    if let Some(first) = self.panes.first_mut() {
                        first.tool = builtin;
                        self.focused_pane_id = first.id.clone();
                    }
                    self.panes.truncate(1);
                }
            }
        }
    }

    /// Switch the active terminal/workspace tab without leaking another tab's side panel state.
    pub fn switch_active_tab(&mut self, tab_id: impl Into<String>) {
        let next_tab_id = tab_id.into();
        if next_tab_id == self.active_tab_id {
            return;
        }
        self.last_closed_needs_terminal_refocus = false;
        let prev_tab_id = std::mem::replace(&mut self.active_tab_id, next_tab_id);
        // The system toolbar order and visibility belong to the profile, not the session.
        let system_layout = self.system.tab_layout.take();
        let prev_system = std::mem::take(&mut self.system);
        let prev_ai = std::mem::take(&mut self.ai);
        let prev_sftp = std::mem::take(&mut self.sftp);
        let mut next_ai = self
            .tab_ai_states
            .remove(&self.active_tab_id)
            .unwrap_or_default();
        next_ai.inherit_window_context_from(&prev_ai);
        self.tab_system_states.insert(prev_tab_id.clone(), prev_system);
        self.tab_ai_states.insert(prev_tab_id.clone(), prev_ai);
        self.tab_sftp_states.insert(prev_tab_id, prev_sftp);
        if let Some(restored) = self.tab_system_states.remove(&self.active_tab_id) {
            self.system = restored;
        }
        self.system.tab_layout = system_layout;
        self.ai = next_ai;
        if let Some(restored) = self.tab_sftp_states.remove(&self.active_tab_id) {
            self.sftp = restored;
        }
        self.toolbar_popover = None;
        self.popover_selected_index = None;
        self.show_magnification_hint = false;
        self.active_split_drag = None;
        self.sync_active_tab_projection();
    }

    /// Apply a workspace promote/demote tab remap across all per-tab side-panel maps
    /// (`domain/workspaceSidePanelTabRemap.ts`).
    pub fn apply_workspace_tab_remap(&mut self, remap: &SidePanelTabRemap) {
        self.notes.navigation = remap_side_panel_tab_map(&self.notes.navigation, remap);
        self.notes.return_by_tab = remap_side_panel_tab_map(&self.notes.return_by_tab, remap);
        self.notes.open_by_tab = remap_side_panel_tab_map(&self.notes.open_by_tab, remap);
        self.tab_layouts = remap_side_panel_tab_map(&self.tab_layouts, remap);
        self.tab_open_tools = remap_side_panel_tab_map(&self.tab_open_tools, remap);
        self.tab_last_tool = remap_side_panel_tab_map(&self.tab_last_tool, remap);
        self.tab_system_states = remap_side_panel_tab_map(&self.tab_system_states, remap);
        self.tab_ai_states = remap_side_panel_tab_map(&self.tab_ai_states, remap);
        self.tab_sftp_states = remap_side_panel_tab_map(&self.tab_sftp_states, remap);
        self.tab_magnified_pane = move_side_panel_tab_map(&self.tab_magnified_pane, remap);
        for mounted in self.mounted_tabs_by_tool.values_mut() {
            *mounted = remap_mounted_side_panel_tab_ids(mounted, remap);
        }
        self.sync_active_tab_projection();
    }

    /// Prune closed tab IDs from per-tab layout/memory maps (`pruneTerminalTabMemoryState`).
    pub fn prune_tabs(&mut self, valid_tab_ids: &HashSet<String>) {
        self.notes.navigation.retain(|id, _| valid_tab_ids.contains(id));
        self.notes.return_by_tab.retain(|id, _| valid_tab_ids.contains(id));
        self.notes.open_by_tab.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_layouts.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_open_tools.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_last_tool.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_system_states.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_ai_states.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_sftp_states.retain(|id, _| valid_tab_ids.contains(id));
        self.tab_magnified_pane
            .retain(|id, _| valid_tab_ids.contains(id));
        for mounted in self.mounted_tabs_by_tool.values_mut() {
            mounted.retain(|id| valid_tab_ids.contains(id));
        }
        self.live_store.prune(valid_tab_ids);
        self.sync_active_tab_projection();
    }

    pub fn toolbar_fit_width(&self) -> f32 {
        match self.dock {
            SidePanelDock::Bottom => self.terminal_layer_width,
            SidePanelDock::Left | SidePanelDock::Right => self.clamped_shell_size(),
        }
    }

    pub fn overflow_tools(&self) -> Vec<DomainSidePanelTool> {
        self.visible_and_overflow_domain_tools(self.toolbar_fit_width()).1
    }

    /// Number of keyboard-navigable rows in the currently open toolbar popover (`sidepanel-115`).
    pub fn toolbar_popover_item_count(&self) -> usize {
        match self.toolbar_popover {
            Some(SidePanelToolbarPopover::Overflow) => self.overflow_tools().len(),
            Some(SidePanelToolbarPopover::SplitHorizontal | SidePanelToolbarPopover::SplitVertical) => {
                self.available_split_tools().len().max(1)
            }
            Some(SidePanelToolbarPopover::DockSelect) => 3,
            Some(SidePanelToolbarPopover::DefaultLayout { .. }) => 2,
            Some(SidePanelToolbarPopover::Customize { .. }) => self.available_domain_tools().len().max(1),
            None => 0,
        }
    }

    #[cfg(test)]
    /// Dismiss any open side-panel popover or magnified overlay. Returns `true` if something closed.
    pub fn dismiss_active_popovers(&mut self) -> bool {
        let mut closed = false;
        if self.toolbar_popover.take().is_some() {
            self.popover_selected_index = None;
            closed = true;
        }
        if self.system.tab_customize.take().is_some() {
            closed = true;
        }
        if self.system.tab_overflow_open {
            self.system.tab_overflow_open = false;
            closed = true;
        }
        if self.browser.downloads_open {
            self.browser.downloads_open = false;
            closed = true;
        }
        if self.tab_magnified_pane.remove(&self.active_tab_id).is_some() {
            closed = true;
        }
        closed
    }

    /// Minimum content width required by the active tab's recursive split tree.
    pub fn content_minimum_width(&self) -> f32 {
        self.active_layout()
            .map(|l| get_side_panel_node_minimum_pixels(&l.root, DomainSplitDirection::Vertical))
            .unwrap_or(0.0)
    }

    /// Minimum content height required by the active tab's recursive split tree + 36px toolbar.
    pub fn content_minimum_height(&self) -> f32 {
        self.active_layout()
            .map(|l| {
                get_side_panel_node_minimum_pixels(&l.root, DomainSplitDirection::Horizontal)
                    + TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT
            })
            .unwrap_or(0.0)
    }

    /// Rendered shell size clamped against available surface & recursive split minimums.
    pub fn clamped_shell_size(&self) -> f32 {
        match self.dock {
            SidePanelDock::Bottom => clamp_terminal_side_panel_height(
                self.panel_height,
                self.available_surface_height,
                self.content_minimum_height(),
            ),
            SidePanelDock::Left | SidePanelDock::Right => clamp_terminal_side_panel_width(
                self.panel_width,
                self.available_surface_width,
                self.content_minimum_width(),
            ),
        }
    }

    /// Check whether the focused session is an RDP/VNC remote desktop (`sidepanel-084`).
    pub fn is_focused_remote_desktop(&self) -> bool {
        self.focused_session_protocol
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case("rdp") || p.eq_ignore_ascii_case("vnc"))
    }

    /// Return all tools available for the focused session protocol (built-in + registered plugin pages).
    pub fn available_domain_tools(&self) -> Vec<DomainSidePanelTool> {
        let mut all: Vec<DomainSidePanelTool> = SidePanelTool::ALL
            .iter()
            .map(|t| DomainSidePanelTool::from(*t))
            .collect();
        for page in &self.plugin_pages {
            if !all.contains(&page.tool) {
                all.push(page.tool.clone());
            }
        }
        if self.is_focused_remote_desktop() {
            all.retain(|t| {
                matches!(
                    t,
                    DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Ai)
                        | DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Notes)
                        | DomainSidePanelTool::PluginView(_)
                ) || (self.remote_desktop_companion_sftp
                    && matches!(t, DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Sftp)))
            });
        }
        all
    }

    pub fn tool_label(&self, tool: &DomainSidePanelTool) -> String {
        if let Some(builtin) = SidePanelTool::from_domain(tool) {
            return builtin.label().to_string();
        }
        if let Some(page) = self.plugin_pages.iter().find(|p| &p.tool == tool) {
            return page.display_label();
        }
        domain_tool_id(tool).to_string()
    }

    /// Partition toolbar tools for rendering using user customization + responsive width fit.
    pub fn visible_and_overflow_domain_tools(
        &self,
        fit_width: f32,
    ) -> (Vec<DomainSidePanelTool>, Vec<DomainSidePanelTool>) {
        let available = self.available_domain_tools();
        let (mut shown, collapsed, _hidden) = self.tab_layout.partition(&available);
        let active = self.focused_domain_tool();
        // If an external path opens a hidden tool, temporarily show its chip while active (`sidepanel-128`).
        if let Some(ref act) = active {
            if available.contains(act) && !shown.contains(act) && !collapsed.contains(act) {
                shown.push(act.clone());
            }
        }
        let max_shown = get_terminal_side_panel_max_shown_tools(fit_width);
        fit_terminal_side_panel_tabs(&shown, &collapsed, active.as_ref(), max_shown)
    }

    pub fn focused_pane(&self) -> Option<&SidePanelPane> {
        self.panes
            .iter()
            .find(|p| p.id == self.focused_pane_id)
            .or_else(|| self.panes.first())
    }

    pub fn focused_domain_tool(&self) -> Option<DomainSidePanelTool> {
        self.active_layout()
            .and_then(|l| get_focused_side_panel_pane(l).map(|(_, t)| t.clone()))
            .or_else(|| self.focused_pane().map(|p| DomainSidePanelTool::from(p.tool)))
    }

    pub fn focused_tool(&self) -> Option<SidePanelTool> {
        self.focused_domain_tool()
            .and_then(|t| SidePanelTool::from_domain(&t))
    }

    pub fn has_domain_tool(&self, tool: &DomainSidePanelTool) -> bool {
        side_panel_layout_has_tool(self.active_layout(), tool)
    }

    pub fn has_tool(&self, tool: SidePanelTool) -> bool {
        let domain_tool = DomainSidePanelTool::from(tool);
        if self.active_layout().is_some() {
            self.has_domain_tool(&domain_tool)
        } else {
            self.panes.iter().any(|p| p.tool == tool)
        }
    }

    pub fn active_pane_count(&self) -> usize {
        self.active_layout()
            .map(|l| collect_side_panel_panes(&l.root).len())
            .unwrap_or_else(|| if self.open { self.panes.len() } else { 0 })
    }

    /// Unoccupied available tools eligible for a new split pane (`SidePanelSplitMenu`).
    pub fn available_split_tools(&self) -> Vec<DomainSidePanelTool> {
        self.available_domain_tools()
            .into_iter()
            // The desktop split menu only offers AI, Notes and optional companion SFTP.
            .filter(|t| !self.is_focused_remote_desktop() || matches!(t, DomainSidePanelTool::Builtin(_)))
            .filter(|t| !self.has_domain_tool(t))
            .collect()
    }

    pub fn can_split(&self) -> bool {
        self.active_pane_count() < MAX_SIDE_PANEL_PANES && !self.available_split_tools().is_empty()
    }

    /// The menu must wait for the focused pane itself to be measured. The dock
    /// may be much larger than a nested child, even when the dock is at minimum width.
    pub fn can_split_axis(&self, direction: SplitDirection) -> bool {
        self.can_split() && self.focused_pane_axis(direction).is_some_and(can_split_side_panel_pane_at_size)
    }

    pub(super) fn focused_pane_axis(&self, direction: SplitDirection) -> Option<f32> {
        let (id, _) = get_focused_side_panel_pane(self.active_layout()?)?;
        let size = self.pane_bounds.lock().get(id)?.size;
        Some(match direction {
            SplitDirection::Vertical => size.width.as_f32(),
            SplitDirection::Horizontal => size.height.as_f32(),
        })
    }

    pub(super) fn unmeasured_split_axis(&self, direction: SplitDirection) -> f32 {
        let length = match direction {
            SplitDirection::Vertical => self.panel_width,
            SplitDirection::Horizontal => self.panel_height - TERMINAL_SIDE_PANEL_TOOLBAR_HEIGHT,
        };
        length.max(MIN_SIDE_PANEL_PANE_PIXELS * 2.0 + SIDE_PANEL_SPLIT_DIVIDER_PIXELS)
    }

    pub fn magnified_pane_for_active_tab(&self) -> Option<&MagnifiedSidePanelPane> {
        let mag = self.tab_magnified_pane.get(&self.active_tab_id)?;
        let layout = self.active_layout()?;
        collect_side_panel_panes(&layout.root)
            .iter()
            .any(|(id, _)| *id == mag.pane_id)
            .then_some(mag)
    }

    pub(super) fn record_mounted_tool(&mut self, tool: &DomainSidePanelTool) {
        if let Some(builtin) = SidePanelTool::from_domain(tool) {
            let list = self.mounted_tabs_by_tool.entry(builtin).or_default();
            if !list.iter().any(|id| id == &self.active_tab_id) {
                list.push(self.active_tab_id.clone());
            }
        }
    }

    /// The connecting terminal may already be in the background.
    pub fn mount_initial_layout(&mut self, tab: String, mut layout: DomainSidePanelLayout) {
        if self.tab_layouts.contains_key(&tab) {
            return;
        }
        layout.dock = self.dock.into();
        for (_, tool) in collect_side_panel_panes(&layout.root) {
            if let Some(builtin) = SidePanelTool::from_domain(tool) {
                let mounted = self.mounted_tabs_by_tool.entry(builtin).or_default();
                if !mounted.contains(&tab) {
                    mounted.push(tab.clone());
                }
            }
        }
        if let Some((_, tool)) = get_focused_side_panel_pane(&layout) {
            self.tab_open_tools.insert(tab.clone(), tool.clone());
            self.tab_last_tool.insert(tab.clone(), tool.clone());
        }
        let active = self.active_tab_id == tab;
        self.tab_layouts.insert(tab, layout);
        if active {
            self.last_closed_needs_terminal_refocus = false;
            self.sync_active_tab_projection();
        }
    }

    pub(super) fn commit_tab_layout(&mut self, layout: DomainSidePanelLayout) {
        if let Some((_, focused_tool)) = get_focused_side_panel_pane(&layout) {
            let tool_owned = focused_tool.clone();
            self.tab_open_tools
                .insert(self.active_tab_id.clone(), tool_owned.clone());
            self.tab_last_tool
                .insert(self.active_tab_id.clone(), tool_owned.clone());
            self.record_mounted_tool(&tool_owned);
        }
        self.tab_layouts.insert(self.active_tab_id.clone(), layout);
        self.sync_active_tab_projection();
    }

    /// Open the side panel (if closed) and show `tool` for the active tab.
    /// If another split pane already hosts `tool`, focuses that pane;
    /// otherwise switches the focused pane to `tool`.
    pub fn open_domain_tool(&mut self, tool: DomainSidePanelTool) {
        self.last_closed_needs_terminal_refocus = false;
        if tool == DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Notes) && self.open {
            if let Some(previous) = self.focused_domain_tool().filter(|previous| previous != &tool) {
                self.notes.return_by_tab.insert(self.active_tab_id.clone(), previous);
            }
        }
        let next = if let Some(existing) = self.tab_layouts.get(&self.active_tab_id) {
            select_side_panel_tool(existing, tool)
        } else {
            let pane_id = self.alloc_pane_id();
            let mut layout = create_side_panel_layout(tool, pane_id);
            layout.dock = self.dock.into();
            layout
        };
        self.commit_tab_layout(next);
    }

    pub fn open_tool(&mut self, tool: SidePanelTool) {
        self.open_domain_tool(DomainSidePanelTool::from(tool));
    }

    /// Toggle shortcuts close an already focused tool. Toolbar selectors use open_tool.
    pub fn toggle_tool_from_external_trigger(&mut self, tool: SidePanelTool) {
        let domain_tool = DomainSidePanelTool::from(tool);
        let is_active = self.open && self.focused_domain_tool().as_ref() == Some(&domain_tool);
        if is_active {
            self.apply(SidePanelAction::ClosePanel);
        } else {
            self.open_domain_tool(domain_tool);
        }
    }

    /// Whether SFTP is available for the active tab's focused session (`TerminalLayer.tsx:2153`, `sidepanel-055`).
    pub fn sftp_available_for_active_tab(&self) -> bool {
        if self.is_focused_remote_desktop() {
            return self.remote_desktop_companion_sftp;
        }
        match self.focused_session_protocol.as_deref() {
            Some(proto) => {
                proto.eq_ignore_ascii_case("ssh")
                    || proto.eq_ignore_ascii_case("mosh")
                    || proto.eq_ignore_ascii_case("et")
                    || proto.eq_ignore_ascii_case("sftp")
            }
            None => {
                self.sftp.sidebar_tabs.iter().any(|t| t.host_id.is_some())
                    || !self.sftp.cwd.is_empty()
            }
        }
    }

    /// Resolve Electron's `Cmd/Ctrl+\` fallback tool (`sidepanel-055`, `TerminalLayer.tsx:2153-2163`):
    /// `Sftp` when a remote host supports SFTP, otherwise `Scripts` (or `AiCatty` for remote
    /// desktop sessions without companion SFTP where `Scripts` is unavailable).
    pub fn default_toggle_fallback_tool(&self) -> SidePanelTool {
        if self.sftp_available_for_active_tab() {
            SidePanelTool::Sftp
        } else if self.is_focused_remote_desktop() {
            SidePanelTool::AiCatty
        } else {
            SidePanelTool::Scripts
        }
    }

    /// Toggle side panel shortcut (`Cmd/Ctrl+\` -> `resolveSidePanelToggleIntent`, `sidepanel-055`):
    /// if open -> close whole panel (clearing split tree);
    /// if closed -> reopen remembered `last_tab` for this tab or host-aware `sftp`/`scripts` fallback.
    pub fn toggle_side_panel_for_tab(&mut self, fallback_tool: SidePanelTool) {
        let sftp_available = self.sftp_available_for_active_tab();
        let effective_fallback = if fallback_tool == SidePanelTool::AiCatty {
            self.default_toggle_fallback_tool()
        } else {
            fallback_tool
        };
        let last = self.tab_last_tool.get(&self.active_tab_id);
        match resolve_side_panel_toggle_intent(
            self.open,
            last,
            DomainSidePanelTool::from(effective_fallback),
        ) {
            SidePanelToggleIntent::Close => self.apply(SidePanelAction::ClosePanel),
            SidePanelToggleIntent::Open(tool) => {
                let target = if matches!(
                    tool,
                    DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Sftp)
                ) && !sftp_available
                {
                    DomainSidePanelTool::from(if self.is_focused_remote_desktop() {
                        SidePanelTool::AiCatty
                    } else {
                        SidePanelTool::Scripts
                    })
                } else {
                    tool
                };
                self.open_domain_tool(target);
            }
        }
    }


    pub(super) fn alloc_pane_id(&mut self) -> String {
        let id = format!("pane-{}", self.next_pane_seq);
        self.next_pane_seq += 1;
        id
    }

    pub(super) fn alloc_split_id(&mut self) -> String {
        let id = format!("split-{}", self.next_split_seq);
        self.next_split_seq += 1;
        id
    }
}
