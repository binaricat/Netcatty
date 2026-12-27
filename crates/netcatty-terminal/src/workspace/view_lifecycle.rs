use super::*;

impl SplitWorkspaceView {
    pub fn new(
        workspace_id: impl Into<String>,
        initial_session_id: impl Into<String>,
        initial_view: Entity<TerminalView>,
    ) -> Self {
        let id = initial_session_id.into();
        Self::from_layout(workspace_id, SplitWorkspaceNode::pane(id.clone()), id.clone(),
            HashMap::from([(id, initial_view)]))
    }

    pub fn from_layout(
        workspace_id: impl Into<String>,
        root: SplitWorkspaceNode,
        focused_session_id: String,
        panes: HashMap<String, Entity<TerminalView>>,
    ) -> Self {
        Self {
            workspace_id: workspace_id.into(),
            root,
            view_mode: WorkspaceViewMode::Split,
            focus_style: WorkspaceFocusStyle::Dim,
            focused_session_id,
            custom_name: None,
            generated_title: false,
            anchor_chat_id: None,
            magnified_session_id: None,
            side_panel_visible: false,
            last_focus_seq: 0,
            magnification_hint: None,
            focus_sidebar_width: FOCUS_SIDEBAR_DEFAULT_WIDTH,
            focus_session_order: Vec::new(),
            drop_hint: None,
            panes,
            sleeping: HashMap::new(),
            compose_panel: None,
            active_split_drag: None,
            active_pane_drag: None,
            active_sidebar_drag: None,
            external_drag_source: None,
            drag_pointer: None,
            focus_before_pane_drag: None,
            previous_focused_session_id: None,
            workspace_bounds: Rc::new(Cell::new(None)),
            hovered_divider: None,
            indicator_prev_rect: Cell::new(None),
            indicator_anim_from: Cell::new(None),
            indicator_anim_seq: Cell::new(0),
            closed_pane_focus: None,
            on_focus_row_menu: None,
            focus_sidebar_drop_target: None,
            row_drag_preview: None,
            row_focus: HashMap::new(),
            sidebar_scroll: gpui_kit::ScrollHandle::new(),
            row_rename: None,
            sidebar_search: None,
            pending_restore_keyboard_focus: false,
        }
    }

    pub fn split_focused(
        &mut self,
        new_session_id: impl Into<String>,
        new_view: Entity<TerminalView>,
        direction: SplitDirection,
        cx: &mut Context<Self>,
    ) {
        let new_session_id = new_session_id.into();
        self.panes.insert(new_session_id.clone(), new_view);
        self.root
            .split_session(&self.focused_session_id, new_session_id.clone(), direction, false);
        // Electron's `splitSession` leaves `focusedSessionId` on the original pane
        // (measured: Ctrl+Shift+D keeps `data-focused` on the source pane).
        self.sync_pane_dimming(cx);
        cx.notify();
    }

    pub fn append_root_pane(
        &mut self,
        session_id: String,
        view: Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) {
        self.root.append_root_pane(&session_id);
        self.panes.insert(session_id.clone(), view);
        self.set_focused(session_id, cx);
    }

    pub fn has_session(&self, id: &str) -> bool {
        self.panes.contains_key(id) || self.sleeping.contains_key(id)
    }

    pub fn session(&self, id: &str, cx: &gpui_kit::App) -> Option<Entity<crate::engine::TerminalSessionEntity>> {
        self.panes.get(id).map(|p| p.read(cx).session.clone())
            .or_else(|| self.sleeping.get(id).map(|(s, _)| s.clone()))
    }

    pub(crate) fn park(&mut self, id: String, entity: gpui_kit::EntityId, view: &TerminalView) {
        if view.embedded.is_some() { return; }
        if self.panes.get(&id).is_none_or(|p| p.entity_id() != entity) { return; }
        if self.compose_panel.as_ref().is_some_and(|(key, _)| key == &id) {
            self.compose_panel = None;
        }
        self.panes.remove(&id);
        self.sleeping.insert(id, (view.session.clone(), view.callbacks.clone()));
    }

    pub fn wake(&mut self, cx: &mut Context<Self>) {
        for pane in self.panes.values() {
            if pane.read(cx).hidden_release.is_some() {
                pane.update(cx, |v, _| v.hidden_release = None);
            }
        }
        if self.sleeping.is_empty() { return; }
        for (id, (session, callbacks)) in self.sleeping.drain() {
            self.panes.insert(id, cx.new(|cx| TerminalView::new(session, callbacks, cx)));
        }
        self.sync_pane_dimming(cx);
    }

    /// Remove the pane view while retaining its transport for a caller that detaches it.
    pub fn take_pane(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<TerminalView>> {
        let pane = self.remove_pane(id, cx)?;
        // Detaching pins the display order of all surviving sessions.
        self.focus_session_order = self.resolved_focus_session_order();
        Some(pane)
    }

    fn remove_pane(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<TerminalView>> {
        let removed = self.panes.remove(id).or_else(|| self.sleeping.remove(id)
            .map(|(session, callbacks)| cx.new(|cx| TerminalView::new(session, callbacks, cx))))?;
        self.root = self.root.clone().remove_session(id).unwrap_or_else(SplitWorkspaceNode::empty);
        let remaining = self.root.collect_session_ids();
        // Closing only prunes saved positions. Unpinned rows must continue
        // to follow the tree when a surviving pane is dragged later.
        self.focus_session_order.retain(|member| remaining.contains(member));
        if self.magnified_session_id.as_deref() == Some(id) {
            self.magnified_session_id = None;
        }
        if !remaining.iter().any(|sid| sid == &self.focused_session_id) {
            self.focused_session_id = remaining.into_iter().next().unwrap_or_default();
        }
        self.sync_pane_dimming(cx);
        cx.notify();
        Some(removed)
    }

    pub fn close_pane(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let was_focused = self.focused_session_id == id;
        if let Some(pane) = self.remove_pane(id, cx) {
            if was_focused {
                self.closed_pane_focus = Some(pane.read(cx).focus_handle.clone());
            }
            pane.read(cx).session.read(cx).sink.close();
        }
        !self.panes.is_empty() || !self.sleeping.is_empty()
    }

    /// Close entire workspace and tear down every child session sink so nothing restarts (#4652).
    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        for (_, (session, _)) in self.sleeping.drain() {
            session.read(cx).sink.close();
        }
        for (_, view) in self.panes.drain() {
            view.read(cx).session.read(cx).sink.close();
        }
        self.magnified_session_id = None;
    }

    pub fn set_focused(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.last_focus_seq = next_interaction_seq();
        // Pane presses run before the drag handle. Even when the pressed pane
        // already has focus, replace the previous gesture's restoration target.
        self.previous_focused_session_id = Some(self.focused_session_id.clone());
        if self.focused_session_id != session_id {
            // Explicit navigation (e.g. adding a session) must reveal its target.
            self.magnified_session_id = None;
            self.magnification_hint = None;
            self.focused_session_id = session_id;
            self.sync_pane_dimming(cx);
            cx.notify();
        }
    }

    /// Move keyboard focus into the currently active `TerminalView` pane.
    pub fn focus_active_pane(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        if let Some(view) = self.panes.get(&self.focused_session_id) {
            let handle = view.read(cx).focus_handle.clone();
            handle.focus(window, cx);
        }
    }

    /// A docked tool counts as a second pane, without turning a standalone
    /// session into a split workspace or enabling detach and focus mode.
    pub fn set_side_panel_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.side_panel_visible == visible {
            return;
        }
        self.side_panel_visible = visible;
        if !visible && self.root.pane_count() < 2 {
            self.magnified_session_id = None;
            self.magnification_hint = None;
        }
        cx.notify();
    }

    pub fn toggle_magnify_focused(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.magnified_session_id.clone() {
            self.set_pane_magnified(&id, false, cx);
        } else {
            self.set_pane_magnified(&self.focused_session_id.clone(), true, cx);
        }
    }

    pub(crate) fn set_pane_magnified(&mut self, id: &str, magnify: bool, cx: &mut Context<Self>) {
        if magnify {
            if self.view_mode == WorkspaceViewMode::Focus
                || (!self.side_panel_visible && self.root.pane_count() < 2)
                || !self.panes.contains_key(id)
            {
                return;
            }
            self.focused_session_id = id.to_owned();
            self.magnified_session_id = Some(id.to_owned());
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(1800));
            self.magnification_hint = Some(cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = weak.update(cx, |ws, cx| ws.dismiss_magnification_hint(cx));
            }));
        } else if self.magnified_session_id.as_deref() == Some(id) {
            self.magnified_session_id = None;
            self.magnification_hint = None;
        } else {
            return;
        }
        self.request_restore_keyboard_focus();
        self.sync_pane_dimming(cx);
        cx.notify();
    }

    pub fn dismiss_magnification_hint(&mut self, cx: &mut Context<Self>) {
        if self.magnification_hint.take().is_some() {
            cx.notify();
        }
    }

    pub fn request_restore_keyboard_focus(&mut self) {
        self.pending_restore_keyboard_focus = true;
    }

    pub fn toggle_view_mode(&mut self, cx: &mut Context<Self>) {
        self.magnified_session_id = None;
        self.magnification_hint = None;
        self.view_mode = match self.view_mode {
            WorkspaceViewMode::Split => WorkspaceViewMode::Focus,
            WorkspaceViewMode::Focus => WorkspaceViewMode::Split,
        };
        self.sync_pane_dimming(cx);
        cx.notify();
    }

    pub fn set_focus_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.focus_sidebar_width = width.clamp(FOCUS_SIDEBAR_MIN_WIDTH, FOCUS_SIDEBAR_MAX_WIDTH);
        cx.notify();
    }

    pub(super) fn should_dim_pane(&self, sid: &str, multi: bool) -> bool {
        multi && self.view_mode == WorkspaceViewMode::Split
            && self.focus_style == WorkspaceFocusStyle::Dim
            && self.magnified_session_id.is_none()
            && sid != self.focused_session_id
    }

    pub(super) fn sync_pane_dimming(&self, cx: &mut Context<Self>) {
        let multi = self.root.pane_count() > 1;
        for (sid, view) in &self.panes {
            let should_dim = self.should_dim_pane(sid, multi);
            view.update(cx, |v, cx| {
                v.dimmed = should_dim;
                v.show_close_button = multi;
                cx.notify();
            });
        }
    }

    /// The work tab follows the focused session if it still belongs to this
    /// split tree, otherwise the first mounted pane in tree order.
    pub fn target_pane(&self) -> Option<&Entity<TerminalView>> {
        let focused = self.focused_session_id.as_str();
        if let Some(view) = self.panes.get(focused) {
            if self.root.first_session_matching(&|id| id == focused).is_some() {
                return Some(view);
            }
        }
        let id = self.root.first_session_matching(&|id| self.panes.contains_key(id))?;
        self.panes.get(id)
    }

    /// Only a visible shared composer separates the pane from the window edge.
    pub fn compose_bar_open(&self, cx: &gpui_kit::App) -> bool {
        self.panes.get(&self.focused_session_id).is_some_and(|pane| {
            let session = pane.read(cx).session.read(cx);
            session.workspace_compose && session.compose.open
        })
    }

    pub fn resolve_focused_visual(
        &self,
        cx: &gpui_kit::App,
    ) -> crate::themes::ResolvedTerminalVisual {
        if let Some(global_appearance) = cx.try_global::<crate::themes::GlobalTerminalAppearance>() {
            if let Some(view) = self.target_pane() {
                let s = view.read(cx).session.read(cx);
                return global_appearance.resolve_for_host(
                    s.host_id.as_deref(),
                    s.host_theme_override,
                    s.host_theme_id.as_deref(),
                    s.is_ephemeral,
                );
            }
            return global_appearance.global.clone();
        }
        let fallback_theme = self.target_pane()
            .map(|v| v.read(cx).session.read(cx).theme.clone())
            .unwrap_or_else(default_dark_theme);
        crate::themes::ResolvedTerminalVisual::from_theme(fallback_theme, "manual-global")
    }

    pub(super) fn chrome_colors(&self, cx: &Context<Self>) -> TerminalChromeColors {
        self.resolve_focused_visual(cx).chrome
    }

    pub(super) fn split_container_extent_px(
        &self,
        split_id: &str,
        direction: SplitDirection,
        window: &Window,
        cx: &Context<Self>,
    ) -> f32 {
        // Exact container extent from the split tree and the painted workspace bounds. The
        // terminal grids are inset inside their panes, so their union is a few pixels short
        // and would shift the 120px clamp (Electron clamps against the container itself).
        if let (Some(bounds), Some(rect)) = (self.workspace_bounds.get(), self.root.find_split_rect(split_id)) {
            let extent = match direction {
                SplitDirection::Horizontal => f32::from(bounds.size.width) * rect.w,
                SplitDirection::Vertical => f32::from(bounds.size.height) * rect.h,
            };
            if extent > 1.0 {
                return extent;
            }
        }
        // Otherwise fall back to the union of painted pane bounds belonging to this split subtree.
        if let Some(session_ids) = self.root.find_split_session_ids(split_id) {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for sid in session_ids {
                if let Some(view) = self.panes.get(&sid) {
                    let b: Bounds<Pixels> = view.read(cx).pane_bounds();
                    let w = f32::from(b.size.width);
                    let h = f32::from(b.size.height);
                    if w > 1.0 && h > 1.0 {
                        let x0 = f32::from(b.origin.x);
                        let y0 = f32::from(b.origin.y);
                        min_x = min_x.min(x0);
                        min_y = min_y.min(y0);
                        max_x = max_x.max(x0 + w);
                        max_y = max_y.max(y0 + h);
                    }
                }
            }
            if min_x.is_finite() && max_x > min_x + 1.0 && max_y > min_y + 1.0 {
                return match direction {
                    SplitDirection::Horizontal => max_x - min_x,
                    SplitDirection::Vertical => max_y - min_y,
                };
            }
        }
        // Fallback: viewport size scaled by this split's normalized rect.
        let vp = window.viewport_size();
        let rect = self.root.find_split_rect(split_id).unwrap_or(PaneRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        });
        match direction {
            SplitDirection::Horizontal => (f32::from(vp.width) * rect.w).max(200.0),
            SplitDirection::Vertical => (f32::from(vp.height) * rect.h).max(200.0),
        }
    }

}
