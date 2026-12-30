//! Tab ↔ workspace drag-to-split wiring (QIS-66).
//!
//! Electron drags a session tab over the terminal layer (HTML5 DnD) and drops it into the
//! workspace at the hinted edge; a pane drag handle released over the top tab bar detaches
//! the pane into a standalone tab. Both directions are driven by the live
//! `SplitWorkspaceView` of the active tab.

use gpui_kit::*;
use netcatty_terminal::workspace::{PaneDragDroppedOutside, PaneDragPointer, SplitWorkspaceView};

use super::NetcattyShell;
use crate::chrome::top_tabs;

impl NetcattyShell {
    /// The session behind `tab_id` when that tab is a single-pane terminal tab.
    /// Only standalone tabs carry Electron's session-id payload. An explicit
    /// workspace keeps its own identity even after all but one pane detach.
    fn single_session_tab(&self, tab_id: &str, cx: &gpui_kit::App) -> Option<String> {
        if self.workspace_tab_ids.contains(tab_id)
            || self.workspace_controller.is_explicit_workspace(tab_id)
            || self.catty_opened_sessions.is_silent(tab_id)
            || self.terminal_popups.is_moved_tab(tab_id)
        {
            return None;
        }
        if self
            .tabs
            .iter()
            .any(|tab| tab.id == tab_id && tab.kind.remote_desktop_protocol().is_some())
            && self.desktop_targets.contains_key(tab_id)
        {
            return Some(tab_id.to_owned());
        }
        let workspace = self.workspace_controller.get_workspace(tab_id)?;
        let view = workspace.read(cx);
        if view.root.pane_count() != 1 {
            return None;
        }
        view.root.collect_session_ids().into_iter().next()
    }

    fn active_workspace(&self) -> Option<Entity<SplitWorkspaceView>> {
        self.workspace_controller.get_workspace(&self.active_tab_id)
    }

    pub(super) fn update_stage_drag(
        &mut self,
        dragged: &str,
        point: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.active_workspace().is_some() {
            self.update_tab_drag_over_workspace(dragged, point, cx);
            return;
        }
        let next = if !self.app_locked
            && bounds.contains(&point)
            && dragged != self.active_tab_id
            && self.desktop_targets.contains_key(&self.active_tab_id)
            && self.single_session_tab(dragged, cx).is_some()
        {
            let nx = f32::from(point.x - bounds.origin.x) / f32::from(bounds.size.width).max(1.);
            let ny = f32::from(point.y - bounds.origin.y) / f32::from(bounds.size.height).max(1.);
            Some((
                dragged.to_owned(),
                netcatty_terminal::SplitDropHint {
                    target_session_id: self.active_tab_id.clone(),
                    position: netcatty_terminal::drop_zone_for_normalized_point(nx, ny),
                },
            ))
        } else {
            None
        };
        if next != self.desktop_drop {
            self.desktop_drop = next;
            cx.notify();
        }
    }

    pub(super) fn desktop_drop_preview(&self) -> Option<Div> {
        use netcatty_terminal::SplitDropPosition::*;
        let (_, hint) = self.desktop_drop.as_ref()?;
        if hint.target_session_id != self.active_tab_id {
            return None;
        }
        let overlay = div()
            .absolute()
            .border_1()
            .border_color(rgba(0x34d399b3))
            .bg(rgba(0x05966959));
        Some(match hint.position {
            Top => overlay.top_0().left_0().w_full().h(relative(0.5)),
            Bottom => overlay.bottom_0().left_0().w_full().h(relative(0.5)),
            Left => overlay.top_0().left_0().h_full().w(relative(0.5)),
            Right => overlay.top_0().right_0().h_full().w(relative(0.5)),
        })
    }

    /// A session tab is being dragged: keep the active workspace's drop hint in sync.
    pub(super) fn update_tab_drag_over_workspace(
        &mut self,
        dragged_tab_id: &str,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.active_workspace() else {
            return;
        };
        let Some(session_id) = self.single_session_tab(dragged_tab_id, cx) else {
            workspace.update(cx, |view, cx| view.cancel_external_drag(cx));
            return;
        };
        if workspace.read(cx).external_drag_source() != Some(session_id.as_str()) {
            workspace.update(cx, |view, cx| view.begin_external_drag(session_id, cx));
        }
        workspace.update(cx, |view, cx| view.update_external_drag_hint(position, cx));
    }

    pub(super) fn cancel_tab_drag_over_workspace(&mut self, cx: &mut Context<Self>) {
        if self.desktop_drop.take().is_some() {
            cx.notify();
        }
        if let Some(workspace) = self.active_workspace() {
            workspace.update(cx, |view, cx| view.cancel_external_drag(cx));
        }
    }

    /// A session tab was dropped on the terminal layer: join the active workspace at the hint.
    pub(super) fn drop_tab_on_workspace(&mut self, dragged_tab_id: &str, cx: &mut Context<Self>) {
        let active = self.active_tab_id.clone();
        let Some(session_id) = self.single_session_tab(dragged_tab_id, cx) else {
            self.cancel_tab_drag_over_workspace(cx);
            return;
        };
        if self.app_locked || dragged_tab_id == active {
            self.cancel_tab_drag_over_workspace(cx);
            return;
        }
        let staged = self.active_workspace().is_none();
        let was_standalone = staged || (!self.workspace_tab_ids.contains(&active)
            && !self.workspace_controller.is_explicit_workspace(&active));
        // Electron collapses two standalone tabs into their earlier slot. Joining
        // an existing workspace instead keeps that workspace in its own slot.
        let merge_order = was_standalone.then(|| self.all_work_tab_ids());
        let base_tab = active.clone();
        let active = if staged {
            let Some((_, hint)) = self.desktop_drop.take().filter(|(source, hint)| {
                source == dragged_tab_id && hint.target_session_id == active
            }) else {
                return;
            };
            let Some(id) = self.stage_desktop_drop(hint, cx) else {
                return;
            };
            id
        } else {
            if !self
                .active_workspace()
                .is_some_and(|ws| ws.read(cx).drop_hint.is_some())
            {
                self.cancel_tab_drag_over_workspace(cx);
                return;
            }
            active
        };
        // Electron only composes a merged title when the target was a standalone session tab;
        // dropping into an existing workspace leaves its label alone.
        let desktop = self
            .tabs
            .iter()
            .any(|tab| tab.id == dragged_tab_id && tab.kind.remote_desktop_protocol().is_some());
        let moved = if desktop {
            self.move_desktop_into_workspace(dragged_tab_id, &active, cx)
                .then_some(true)
        } else {
            self.workspace_controller.move_pane_to_workspace(
                dragged_tab_id,
                &session_id,
                &active,
                cx,
            )
        };
        let Some(source_left_empty) = moved else {
            if staged {
                self.workspace_controller.close_workspace(&active, cx);
            }
            self.cancel_tab_drag_over_workspace(cx);
            return;
        };
        if staged {
            self.finish_desktop_drop(&active, cx);
        }
        if let Some(mut order) = merge_order {
            if let Some(slot) = order.iter().position(|id| id == dragged_tab_id || *id == base_tab) {
                order.retain(|id| id != dragged_tab_id && *id != base_tab);
                order.insert(slot, active.clone());
                self.tab_order = order;
            }
            if let Some(workspace) = self.active_workspace() {
                workspace.update(cx, |view, cx| {
                    // A left/top drop reverses tree order only. The base stays
                    // first in the focus sidebar (domain/workspace.ts).
                    view.focus_session_order = vec![view.focused_session_id.clone(), session_id.clone()];
                    view.generated_title = true;
                    cx.notify();
                });
            }
        }
        self.workspace_tab_ids.insert(active.clone());
        // Electron promotes the joining orphan, preserving an existing workspace
        // layout. Park the native tab's original layout under the stable session
        // ID first so detaching it later can recover its own tools.
        if source_left_empty && dragged_tab_id != session_id {
            self.side_panel_state.apply_workspace_tab_remap(
                &crate::chrome::side_panel::SidePanelTabRemap::Promote {
                    from_tab_ids: vec![dragged_tab_id.to_owned()],
                    to_tab_id: session_id.clone(),
                    preferred_from_tab_id: None,
                },
            );
        }
        self.promote_side_panel_for_workspace(&active, cx);
        if source_left_empty && !desktop {
            self.close_tab(dragged_tab_id, cx);
        }
        if was_standalone {
            self.align_tabs_to_workspace_order();
        }
        self.prune_stale_session_runtime_maps(cx);
        self.persist_session_tabs(cx);
        cx.notify();
    }

    /// Keep an activated pane drag following the pointer while it is outside the workspace
    /// (the tab bar gets no workspace pointer moves, so the ghost and the insertion line
    /// would otherwise freeze at the workspace edge).
    pub(super) fn follow_pane_drag_pointer(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = cx
            .try_global::<PaneDragPointer>()
            .map(|pointer| pointer.session_id.clone())
        else {
            return;
        };
        let Some(workspace_id) = self
            .workspace_controller
            .workspace_for_session(&session_id, cx)
            .map(str::to_owned)
        else {
            return;
        };
        let Some(workspace) = self.workspace_controller.get_workspace(&workspace_id) else {
            return;
        };
        workspace.update(cx, |view, cx| view.update_pane_drag_pointer(position, cx));
        cx.notify();
    }

    /// Electron's pane drag ghost: `position: fixed` at pointer + (12, 10). Painted by the
    /// shell so it stays visible over the top tab bar.
    pub(super) fn render_pane_drag_ghost(&self, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        let drag = cx.try_global::<PaneDragPointer>()?;
        let position = drag.position;
        let session_id = drag.session_id.clone();
        let workspace_id = self
            .workspace_controller
            .workspace_for_session(&session_id, cx)?;
        let pane = self
            .workspace_controller
            .get_workspace(workspace_id)?
            .read(cx)
            .panes
            .get(&session_id)?
            .clone();
        let session = pane.read(cx).session.read(cx);
        let label = session.tab_title(cx);
        let theme = gpui_kit::component::Theme::global(cx).colors;
        Some(
            gpui_kit::div()
                .absolute()
                .left(gpui_kit::px(f32::from(position.x) + 12.0))
                .top(gpui_kit::px(f32::from(position.y) + 10.0))
                .max_w(gpui_kit::px(220.0))
                .px(gpui_kit::px(10.0))
                .py(gpui_kit::px(5.0))
                .rounded(gpui_kit::px(7.0))
                .border_1()
                .border_color(theme.primary.alpha(0.6))
                .bg(theme.background.alpha(0.9))
                .text_color(theme.foreground)
                .shadow(vec![gpui_kit::BoxShadow::new(
                    gpui_kit::px(0.0),
                    gpui_kit::px(12.0),
                    gpui_kit::Hsla::from(gpui_kit::rgb(0x000000).alpha(0.28)),
                )
                .blur_radius(gpui_kit::px(28.0))])
                .text_size(gpui_kit::px(12.0))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(gpui_kit::SharedString::from(label)),
        )
    }

    /// A pane drag handle was released outside the workspace. Over the top tab bar this
    /// detaches the pane into a standalone tab at the insertion target; anywhere else the
    /// gesture is cancelled.
    pub(super) fn handle_pane_drag_dropped_outside(
        &mut self,
        workspace: &Entity<SplitWorkspaceView>,
        event: &PaneDragDroppedOutside,
        cx: &mut Context<Self>,
    ) {
        let source = workspace.read(cx).workspace_id.clone();
        if !workspace.read(cx).panes.contains_key(&event.session_id) {
            return;
        }
        let insertion = top_tabs::pane_insertion_target(cx, event.position);
        let Some((target_id, after)) = insertion else {
            cx.notify();
            return;
        };
        self.detach_terminal_pane(&source, &event.session_id, cx);
        let detached = self.active_tab_id.clone();
        if detached == source || workspace.read(cx).has_session(&event.session_id) {
            return;
        }
        if detached != target_id {
            let mut order = self.all_work_tab_ids();
            if top_tabs::reorder_tabs_in_place(&mut order, &detached, &target_id, after) {
                self.tab_order = order;
                self.align_tabs_to_workspace_order();
                self.persist_session_tabs(cx);
            }
        }
        cx.notify();
    }

    fn align_tabs_to_workspace_order(&mut self) {
        let positions: std::collections::HashMap<_, _> = self.tab_order.iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        self.tabs.sort_by_key(|t| positions.get(&t.id).copied());
    }
}
