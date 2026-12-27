//! Link hover and archive gestures. Archive actions insert a draft in the clicked pane, never a submitted command.
use super::*;
use crate::engine::archive_links::ArchiveLink;

fn modifier_matches(config: LinkModifier, mods: gpui_kit::Modifiers) -> bool {
    match config {
        LinkModifier::None => mods.control || mods.platform,
        other => other.matches_modifiers(mods),
    }
}
impl TerminalView {
    pub(super) fn update_link_hover(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some((down_pos, _, _)) = self.pending_archive.as_ref() {
            let dx = f32::from(event.position.x - down_pos.x);
            let dy = f32::from(event.position.y - down_pos.y);
            if dx.hypot(dy) > 4.0 {
                self.pending_archive = None;
            }
        }
        if self.selecting {
            return;
        }
        // xterm's linkifier tracks the cell even when activation requires a
        // modifier. Resolve the live target again at selection time.
        self.selection_hover = (!self.left_reported && event.pressed_button.is_none())
            .then(|| self.metrics.lock().pixel_to_cell(event.position));
        let next_hover = self
            .selection_hover
            .and_then(|_| self.hover_span_at(event.position, cx));
        if next_hover.is_none() && self.has_url_open_handler() {
            self.selection_hover = None;
        }
        if self.hovered_link != next_hover {
            self.hovered_link = next_hover;
            cx.notify();
        }
    }

    fn hover_span_at(&self, pos: Point<Pixels>, cx: &gpui_kit::App) -> Option<HoverSpan> {
        self.link_under_cursor(pos, cx).or_else(|| {
            self.archive_at(pos, cx)
                .map(|(_, link)| link.span)
        })
    }

    // Like xterm's Linkifier, re-evaluate an active hover when output or
    // scrolling replaces the cells underneath a stationary pointer. Do not
    // synthesize mouse events, which would also write to mouse-reporting PTYs.
    pub(super) fn refresh_link_hover(&mut self, window: &Window, cx: &gpui_kit::App) {
        if self.hovered_link.is_none() {
            return;
        }
        let pos = window.mouse_position();
        self.hovered_link = self
            .selection_hover
            .and_then(|_| self.hover_span_at(pos, cx));
        // SelectionService prioritizes only a currently hovered link. After
        // plain output, a later OSC 8 label must not inherit the old hover.
        self.selection_hover = self
            .hovered_link
            .map(|_| self.metrics.lock().pixel_to_cell(pos));
    }

    pub(super) fn archive_at(
        &self,
        pos: Point<Pixels>,
        cx: &gpui_kit::App,
    ) -> Option<(usize, ArchiveLink)> {
        let s = self.session.read(cx);
        if !s.archive_links_eligible
            || s.status != SessionStatus::Connected
            || self.history_preview.is_some()
            || self.has_ui_blocking_overlay()
            || s.is_awaiting_user_input
            || s.active_prompt.is_some()
            || s.file_upload.is_some()
            || s.zmodem_overwrite.is_some()
            || s.osc52_read_prompt.is_some()
            || s.osc8_link_confirm.is_some()
            || s.osc7_setup_open
            || s.osc7337_confirm.is_some()
            || s.broadcast
                .as_ref()
                .is_some_and(|b| b.scope() != BroadcastScope::Off)
        {
            return None;
        }
        let metrics = *self.metrics.lock();
        if !metrics.bounds.contains(&pos)
            || pos.x < metrics.origin.x + metrics.gutter_width
            || pos.y < metrics.origin.y
        {
            return None;
        }
        let (col, row) = metrics.pixel_to_cell(pos);
        if !metrics.cell_bounds(col, row).contains(&pos) {
            return None;
        }
        let link = s.engine.archive_link_at(col, row)?;
        if !s
            .engine
            .is_ready_for_insertion(true, s.compose.pending_shell_input)
        {
            return None;
        }
        Some((row, link))
    }

    pub(super) fn press_archive(
        &mut self,
        event: &MouseDownEvent,
        mouse_mode: bool,
        cx: &gpui_kit::App,
    ) -> bool {
        let active = modifier_matches(
            self.session.read(cx).resolved_config(cx).link_modifier,
            event.modifiers,
        );
        if mouse_mode && !active {
            return false;
        }
        let Some((row, link)) = self.archive_at(event.position, cx) else {
            return false;
        };
        self.pending_archive = Some((event.position, row, link));
        active
    }

    pub(super) fn release_archive(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((pos, row, link)) = self.pending_archive.take() else {
            return false;
        };
        if f32::from(event.position.x - pos.x).hypot(f32::from(event.position.y - pos.y)) > 4.
            || !modifier_matches(
                self.session.read(cx).resolved_config(cx).link_modifier,
                event.modifiers,
            )
            || !self
                .archive_at(event.position, cx)
                .is_some_and(|(r, fresh)| row == r && fresh == link)
        {
            return false;
        }
        self.selecting = false;
        self.select_started = None;
        self.hovered_link = None;
        self.focus_handle.focus(window, cx);
        self.session.update(cx, |s, cx| {
            s.engine.clear_selection();
            s.insert_archive_draft(&link.command, cx);
        });
        cx.notify();
        true
    }
}
