use super::*;

/// A new terminal may see a duplicate navigation event after the previous
/// one lost focus. Electron shares this 200 ms guard across tabs in a window.
#[derive(Default)]
struct LastFocusMove(HashMap<gpui_kit::WindowId, std::time::Instant>);
impl gpui_kit::Global for LastFocusMove {}

impl LastFocusMove {
    fn accept(window: &Window, cx: &mut gpui_kit::App) -> bool {
        let now = cx.background_executor().now();
        let times = &mut cx.default_global::<Self>().0;
        times.retain(|_, last| now.saturating_duration_since(*last) < Duration::from_millis(200));
        let id = window.window_handle().window_id();
        if times.contains_key(&id) {
            return false;
        }
        times.insert(id, now);
        true
    }
}

impl SplitWorkspaceNode {
    fn split_weights_mut(&mut self, split: &str) -> Option<&mut Vec<f32>> {
        let Self::Split {
            id,
            children,
            sizes,
            ..
        } = self
        else {
            return None;
        };
        if id != split {
            return children
                .iter_mut()
                .find_map(|child| child.split_weights_mut(split));
        }
        if sizes.len() != children.len() || sizes.iter().any(|n| !n.is_finite() || *n <= 0.) {
            *sizes = vec![1.; children.len()];
        }
        Some(sizes)
    }
}

impl ActivePaneDrag {
    fn active_at(&self, position: Point<Pixels>) -> bool {
        let delta = position - self.start_pointer;
        self.activated || f32::from(delta.x).hypot(f32::from(delta.y)) >= PANE_DRAG_THRESHOLD_PX
    }
}

impl ActiveSplitDrag {
    fn apply(&self, root: &mut SplitWorkspaceNode) -> bool {
        let Some(sizes) = root.split_weights_mut(&self.split_id) else {
            return false;
        };
        if sizes.len() != self.initial_pixels.len() {
            return false;
        }
        // Like workspaceSplitResize.ts, always recompute from the press snapshot.
        // After a window shrink the two floors can exceed the pair's old total;
        // normalize over all siblings, not just the pair, without cumulative drift.
        sizes.copy_from_slice(&self.initial_pixels);
        let i = self.index;
        (sizes[i], sizes[i + 1]) =
            compute_split_drag_px_pair(sizes[i], sizes[i + 1], self.preview_delta, self.container_extent_px);
        let total = sizes.iter().sum::<f32>();
        for weight in sizes {
            *weight /= total;
        }
        true
    }
}

impl SplitWorkspaceView {
    pub(crate) fn split_resize_active(&self) -> bool {
        self.active_split_drag.is_some() || self.active_sidebar_drag.is_some()
    }

    // Observers save the workspace whenever root changes. Render a transient
    // layout during the gesture so that no intermediate ratio reaches disk.
    pub(super) fn layout_for_render(&self) -> std::borrow::Cow<'_, SplitWorkspaceNode> {
        if let Some(drag) = &self.active_split_drag {
            let mut preview = self.root.clone();
            drag.apply(&mut preview);
            std::borrow::Cow::Owned(preview)
        } else {
            std::borrow::Cow::Borrowed(&self.root)
        }
    }

    fn finish_split_drag(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.active_split_drag.take() else { return };
        if commit {
            drag.apply(&mut self.root);
        }
        self.remeasure_after_drag(cx);
    }

    fn finish_sidebar_drag(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.active_sidebar_drag.take() else { return };
        if commit {
            let width = FocusSidebarWidth(self.focus_sidebar_width);
            cx.set_global(width);
            cx.emit(width);
        } else {
            self.focus_sidebar_width = drag.initial_width;
        }
        self.remeasure_after_drag(cx);
    }

    fn remeasure_after_drag(&self, cx: &mut Context<Self>) {
        // The final layout can have exactly the same bounds as the last
        // preview. Wake the terminal views to apply their deferred PTY resize.
        for pane in self.panes.values() {
            pane.update(cx, |view, cx| {
                view.remeasure_after_split = true;
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(super) fn begin_split_drag(
        &mut self,
        split_id: String,
        index: usize,
        direction: SplitDirection,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let container_extent_px = self.split_container_extent_px(&split_id, direction, window, cx);
        let Some(weights) = self.root.split_weights_mut(&split_id) else {
            return;
        };
        let total = weights.iter().sum::<f32>();
        if index >= weights.len().saturating_sub(1)
            || !total.is_finite()
            || !container_extent_px.is_finite()
            || container_extent_px <= 0.
        {
            return;
        }
        let drag = ActiveSplitDrag {
            split_id,
            index,
            direction,
            start_pointer: event.position,
            preview_delta: 0.,
            initial_pixels: weights
                .iter()
                .map(|n| n / total * container_extent_px)
                .collect(),
            container_extent_px,
        };
        self.active_split_drag = Some(drag);
        self.active_pane_drag = None;
        self.drop_hint = None;
        cx.notify();
    }

    /// Begin a pane drag gesture from the pane's drag handle (Electron `onDetachPointerDown`).
    /// The gesture activates once the pointer moves `PANE_DRAG_THRESHOLD_PX`.
    pub fn begin_pane_drag(
        &mut self,
        session_id: impl Into<String>,
        start_pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let session_id = session_id.into();
        // A focused or magnified pane can still detach via the tab bar.
        // Only the visible pane owns a handle in those modes.
        let tiled = self.view_mode == WorkspaceViewMode::Split && self.magnified_session_id.is_none();
        if (!tiled && session_id != self.focused_session_id)
            || self.root.pane_count() < 2
            || !self.panes.contains_key(&session_id)
        {
            return;
        }
        // Only tiled panes switch focus on press. Restoring an older selection
        // in the single visible pane modes could route keys to a hidden session.
        self.focus_before_pane_drag = self
            .previous_focused_session_id
            .clone()
            .filter(|id| tiled && id != &session_id);
        self.active_pane_drag = Some(ActivePaneDrag {
            source_session_id: session_id,
            start_pointer,
            activated: false,
        });
        self.finish_split_drag(false, cx);
        self.drop_hint = None;
        cx.notify();
    }

    /// Begin a drag owned by another view (a top tab dragged over this workspace).
    pub fn begin_external_drag(&mut self, source_session_id: impl Into<String>, cx: &mut Context<Self>) {
        self.external_drag_source = Some(source_session_id.into());
        self.drop_hint = None;
        cx.notify();
    }

    pub fn external_drag_source(&self) -> Option<&str> {
        self.external_drag_source.as_deref()
    }

    /// Window-space pixel rect `(x, y, w, h)` of a pane container, derived from the split
    /// tree and the painted workspace bounds. Electron hints and paints its indicator against
    /// the whole pane element (toolbar included), never the terminal grid alone.
    pub(super) fn pane_rect_px(&self, session_id: &str) -> Option<(f32, f32, f32, f32)> {
        let rect = self
            .root
            .compute_pane_rects()
            .into_iter()
            .find(|(id, _)| id == session_id)
            .map(|(_, rect)| rect)?;
        self.layout_rect_px(rect)
    }

    fn layout_rect_px(&self, rect: PaneRect) -> Option<(f32, f32, f32, f32)> {
        let bounds = self.workspace_bounds.get()?;
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        Some((
            f32::from(bounds.origin.x) + rect.x * width,
            f32::from(bounds.origin.y) + rect.y * height,
            rect.w * width,
            rect.h * height,
        ))
    }

    /// Update the live `SplitDropHint` overlay based on pointer position over sibling panes.
    pub fn update_drag_to_split_hint(
        &mut self,
        source_session_id: &str,
        pointer_pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.update_drag_to_split_hint_for(source_session_id, pointer_pos, true, cx);
    }

    /// `exclude_source` mirrors Electron: a pane drag never hints on its own pane, while a tab
    /// drag of a standalone session previews on every pane it is over — including its own pane,
    /// where the drop is then a no-op (`commit_external_drop` rejects a session already here).
    pub(super) fn update_drag_to_split_hint_for(
        &mut self,
        source_session_id: &str,
        pointer_pos: Point<Pixels>,
        exclude_source: bool,
        cx: &mut Context<Self>,
    ) {
        let next_hint = self.split_hint_at(pointer_pos)
            .filter(|hit| !exclude_source || hit.target_session_id != source_session_id);
        if self.drop_hint != next_hint {
            self.drop_hint = next_hint;
            cx.notify();
        }
    }

    fn split_hint_at(&self, pointer_pos: Point<Pixels>) -> Option<SplitDropHint> {
        if self.view_mode != WorkspaceViewMode::Split || self.magnified_session_id.is_some() {
            return None;
        }
        let px_x = f32::from(pointer_pos.x);
        let px_y = f32::from(pointer_pos.y);
        // Both panes include their shared edge. Match Electron's first hit in
        // layout order, then reject a self-drop without falling through to a
        // sibling. Rebuilding the tree for every candidate also costs O(n²).
        for (sid, rect) in self.root.compute_pane_rects() {
            if !self.panes.contains_key(&sid) {
                continue;
            }
            let (bx, by, bw, bh) = self.layout_rect_px(rect)?;
            if bw <= 1.0 || bh <= 1.0 {
                continue;
            }
            if px_x >= bx && px_x <= bx + bw && px_y >= by && px_y <= by + bh {
                let nx = ((px_x - bx) / bw).clamp(0.0, 1.0);
                let ny = ((px_y - by) / bh).clamp(0.0, 1.0);
                return Some(SplitDropHint {
                    target_session_id: sid,
                    position: drop_zone_for_normalized_point(nx, ny),
                });
            }
        }
        None
    }

    /// Follow the pointer of an activated pane drag while it is outside this workspace
    /// (over the top tab bar, where the workspace itself receives no pointer moves).
    /// The shell paints the ghost from the `PaneDragPointer` global and the top tab bar
    /// resolves its insertion line from the same position.
    pub fn update_pane_drag_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(source) = self
            .active_pane_drag
            .as_ref()
            .filter(|drag| drag.activated)
            .map(|drag| drag.source_session_id.clone())
        else {
            return;
        };
        if self.drag_pointer == Some(position) {
            return;
        }
        self.drag_pointer = Some(position);
        cx.set_global(PaneDragPointer {
            session_id: source.clone(),
            position,
        });
        // The pointer is over the tab bar or another part of the shell, not over a pane:
        // Electron's hint is null there.
        self.update_drag_to_split_hint_for(&source, position, true, cx);
        cx.notify();
    }

    /// Update the hint for a drag owned by another view.
    pub fn update_external_drag_hint(&mut self, pointer_pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(source) = self.external_drag_source.clone() else {
            return;
        };
        self.drag_pointer = Some(pointer_pos);
        self.update_drag_to_split_hint_for(&source, pointer_pos, false, cx);
    }

    /// Electron drops the hint and lets the ghost leave with the pointer once it is outside the
    /// workspace; GPUI receives no pointer moves outside the window, so the last hint and ghost
    /// would stay on screen until the release. The drag itself stays active and resumes on the
    /// next pointer move inside the window.
    pub fn handle_pointer_left_window(&mut self, cx: &mut Context<Self>) {
        if self.active_pane_drag.is_none() && self.external_drag_source.is_none() {
            return;
        }
        let mut changed = self.drop_hint.take().is_some();
        changed |= self.drag_pointer.take().is_some();
        if cx.try_global::<PaneDragPointer>().is_some() {
            cx.remove_global::<PaneDragPointer>();
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Commit the active `drop_hint` by relocating `source_session_id` around the target pane.
    /// Focus is left on the pane that was focused before the gesture (Electron `movePaneInWorkspace`).
    pub fn commit_drag_to_split(
        &mut self,
        source_session_id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(hint) = self.drop_hint.take() else {
            return false;
        };
        if let Some(updated) = self.root.move_session_to_hint(source_session_id, &hint) {
            self.root = updated;
            self.sync_pane_dimming(cx);
            cx.notify();
            return true;
        }
        cx.notify();
        false
    }

    /// Insert a pane dragged in from another tab at the active `drop_hint`.
    /// Returns `false` when there is no hint (pointer outside the workspace or over the
    /// dragged session itself), in which case nothing changes.
    pub fn commit_external_drop(
        &mut self,
        session_id: String,
        view: Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(hint) = self.drop_hint.take() else {
            return false;
        };
        if self.panes.contains_key(&session_id) {
            return false;
        }
        let (direction, insert_before) = split_axis_for_position(hint.position);
        let inserted = if self.root.pane_count() == 0 {
            self.root = SplitWorkspaceNode::pane(session_id.clone());
            true
        } else if self.root.first_session_matching(&|id| id == hint.target_session_id).is_some() {
            self.root
                .split_session(&hint.target_session_id, session_id.clone(), direction, insert_before)
        } else {
            // No target pane under the pointer: wrap the whole root, dragged pane on the hinted side.
            let pane = SplitWorkspaceNode::pane(session_id.clone());
            let existing = self.root.clone();
            let children = if insert_before {
                vec![pane, existing]
            } else {
                vec![existing, pane]
            };
            self.root = SplitWorkspaceNode::Split {
                id: Uuid::new_v4().to_string(),
                direction,
                children,
                sizes: vec![1.0, 1.0],
            };
            true
        };
        if !inserted {
            cx.notify();
            return false;
        }
        // Existing workspaces retain their saved focus order. The resolver
        // appends missing panes in tree order, including this new member.
        self.panes.insert(session_id, view);
        // The owning drag is over: a stale source would swallow every later pointer move
        // (`handle_mouse_move` ignores moves while an external drag is registered).
        self.external_drag_source = None;
        self.drag_pointer = None;
        self.sync_pane_dimming(cx);
        cx.notify();
        true
    }

    /// Cancel any active drag-to-split preview without mutating the layout tree.
    pub fn cancel_drag_to_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_split_drag(false, cx);
        self.finish_sidebar_drag(false, cx);
        if self.active_pane_drag.is_none() {
            if self.external_drag_source.is_some() {
                self.cancel_external_drag(cx);
            }
            return;
        }
        self.drop_hint = None;
        let activated = self.active_pane_drag.as_ref().is_some_and(|drag| drag.activated);
        self.finish_pane_drag(activated, window, cx);
    }

    /// Cancel a drag owned by another view.
    pub fn cancel_external_drag(&mut self, cx: &mut Context<Self>) {
        self.external_drag_source = None;
        self.drop_hint = None;
        self.drag_pointer = None;
        cx.notify();
    }

    pub(super) fn finish_pane_drag(&mut self, activated: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active_pane_drag = None;
        self.drag_pointer = None;
        if cx.try_global::<PaneDragPointer>().is_some() {
            cx.remove_global::<PaneDragPointer>();
        }
        if let Some(previous) = self.focus_before_pane_drag.take() {
            if activated
                && self.view_mode == WorkspaceViewMode::Split
                && self.magnified_session_id.is_none()
                && self.panes.contains_key(&previous)
                && self.focused_session_id != previous
            {
                self.focused_session_id = previous;
                self.sync_pane_dimming(cx);
                self.focus_active_pane(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn divider_id_at(&self, position: Point<Pixels>) -> Option<String> {
        if self.view_mode != WorkspaceViewMode::Split || self.magnified_session_id.is_some() {
            return None;
        }
        let bounds = self.workspace_bounds.get()?;
        let px = f32::from(position.x);
        let py = f32::from(position.y);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        for handle in self.root.compute_split_handles() {
            let is_row = handle.direction == SplitDirection::Horizontal;
            let x = ox + handle.rect.x * w;
            let y = oy + handle.rect.y * h;
            let (left, top, width, height) = if is_row {
                (x - 5.0, y, 10.0, handle.rect.h * h)
            } else {
                (x, y - 5.0, handle.rect.w * w, 10.0)
            };
            if px >= left && px <= left + width && py >= top && py <= top + height {
                return Some(format!("{}-{}", handle.split_id, handle.index));
            }
        }
        None
    }

    pub(super) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hovered = self.divider_id_at(event.position);
        if hovered != self.hovered_divider {
            self.hovered_divider = hovered;
            cx.notify();
        }
        if self.external_drag_source.is_some() {
            return;
        }
        if let Some(drag) = &mut self.active_split_drag {
            if event.pressed_button != Some(MouseButton::Left) {
                self.finish_split_drag(false, cx);
                return;
            }
            let delta_px = match drag.direction {
                SplitDirection::Horizontal => {
                    f32::from(event.position.x) - f32::from(drag.start_pointer.x)
                }
                SplitDirection::Vertical => {
                    f32::from(event.position.y) - f32::from(drag.start_pointer.y)
                }
            };
            if drag.preview_delta != delta_px {
                drag.preview_delta = delta_px;
                cx.notify();
            }
            return;
        }

        if let Some(sb) = self.active_sidebar_drag.clone() {
            if event.pressed_button != Some(MouseButton::Left) {
                self.finish_sidebar_drag(false, cx);
                return;
            }
            // Electron uses integer clientX for both ends of this drag.
            let dx = f32::from(event.position.x).round() - sb.start_x;
            self.set_focus_sidebar_width(sb.initial_width + dx, cx);
            return;
        }

        if let Some(mut pane_drag) = self.active_pane_drag.clone() {
            if event.pressed_button != Some(MouseButton::Left) {
                self.cancel_drag_to_split(window, cx);
                return;
            }
            if !pane_drag.activated {
                if !pane_drag.active_at(event.position) {
                    return;
                }
                pane_drag.activated = true;
                self.active_pane_drag = Some(pane_drag.clone());
            }
            self.drag_pointer = Some(event.position);
            cx.set_global(PaneDragPointer {
                session_id: pane_drag.source_session_id.clone(),
                position: event.position,
            });
            // The ghost and the tab bar insertion line follow every pointer move.
            cx.notify();
            self.update_drag_to_split_hint(&pane_drag.source_session_id, event.position, cx);
        }
    }

    pub(super) fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_split_drag(true, cx);
        self.finish_sidebar_drag(true, cx);
        if let Some(pane_drag) = self.active_pane_drag.take() {
            let outside = self
                .workspace_bounds
                .get()
                .is_some_and(|bounds| !bounds.contains(&event.position));
            // A final move may be coalesced or never delivered. Electron's gesture
            // owner checks the threshold and resolves the live layout on pointerup.
            let activated = pane_drag.active_at(event.position);
            if activated && !outside {
                self.update_drag_to_split_hint(&pane_drag.source_session_id, event.position, cx);
                let _ = self.commit_drag_to_split(&pane_drag.source_session_id, cx);
            } else {
                self.drop_hint = None;
            }
            if activated && outside {
                cx.emit(PaneDragDroppedOutside {
                    session_id: pane_drag.source_session_id.clone(),
                    position: event.position,
                });
            }
            if !activated && !outside && pane_drag.source_session_id == self.focused_session_id {
                if let Some(pane) = self.panes.get(&self.focused_session_id) {
                    pane.update(cx, |view, cx| view.focus_disconnected_pane(window, cx));
                }
            }
            self.finish_pane_drag(activated, window, cx);
        }
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = cx
            .try_global::<crate::input::font_zoom::Bindings>()
            .and_then(|bindings| {
                let chord = bindings.event_chord(&event.keystroke, window.modifiers().shift);
                bindings.application_action_for_chord(&chord)
            });
        if !matches!(action, Some("toggle-pane-zoom" | "move-focus")) {
            return;
        }
        // An embedded desktop can own the keyboard independently of its pane.
        let contexts = window.context_stack();
        if contexts.iter().any(|context| {
            context.secondary().any(|entry| entry.key.as_ref() == "remote_desktop_capture")
        }) {
            return;
        }
        match action {
            Some("toggle-pane-zoom") => {
                // Electron reserves this chord even when no pane can be enlarged.
                window.prevent_default();
                cx.stop_propagation();
                self.toggle_magnify_focused(cx);
            }
            Some("move-focus") => {
                if contexts.iter().any(|context| context.primary().is_some_and(|item| item.key.as_ref() == "Input")) {
                    return;
                }
                let Some(direction) = FocusDirection::from_key(&event.keystroke.key) else {
                    return;
                };
                window.prevent_default();
                cx.stop_propagation();
                if self.magnified_session_id.is_some() || !LastFocusMove::accept(window, cx) {
                    return;
                }
                let Some(next) = next_focus_session_id(&self.root, &self.focused_session_id, direction) else {
                    return;
                };
                self.set_focused(next, cx);
                self.focus_active_pane(window, cx);
            }
            _ => {}
        }
    }

}
