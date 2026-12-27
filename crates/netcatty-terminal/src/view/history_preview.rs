//! Shift-scroll explicitly requests terminal history, even when the application
//! is listening for ordinary mouse reports or requesting the Page keys.
use super::*;
use gpui_kit::{Keystroke, Modifiers};

fn shift_only(mods: Modifiers) -> bool {
    mods.shift && !mods.alt && !mods.control && !mods.platform
}

use crate::engine::{history_preview::SavedRows, TerminalEngine};

pub(super) struct Preview {
    generation: u64,
    live_inset: Point<Pixels>,
    source: Arc<SavedRows>,
    top: usize,
    page: TerminalEngine,
    down: Option<Point<Pixels>>,
}

impl Preview {
    pub(super) fn screen_text(&self) -> String {
        self.source.screen_text(self.top, self.page.dimensions().1)
    }
    fn caret(&self, metrics: &TerminalLayoutMetrics, position: Point<Pixels>) -> (usize, usize) {
        let (_, row) = metrics.pixel_to_cell(position);
        let x = f32::from(position.x - metrics.origin.x) / f32::from(metrics.cell_width).max(1.);
        (row, self.source.preview_caret(self.top + row, x))
    }

    fn selected_text(&self) -> Option<String> {
        self.page.copy_preview_selection()
    }

    pub(super) fn select_all(&self) {
        self.page.select_all();
    }
}

impl TerminalView {
    // An application drag that began on the live grid keeps reporting in
    // that grid's coordinate system. The preview has different padding.
    pub(super) fn application_metrics(&self) -> TerminalLayoutMetrics {
        let mut metrics = *self.metrics.lock();
        if let Some(preview) = &self.history_preview {
            metrics.origin = metrics.bounds.origin + preview.live_inset;
        }
        metrics
    }

    pub(super) fn preview_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(preview) = self.history_preview.as_ref() else {
            return false;
        };
        let mods = key.modifiers;
        let action = cx
            .try_global::<crate::input::font_zoom::Bindings>()
            .and_then(|b| b.application_action(key));
        let name = key.key.as_str();
        if matches!(name, "shift" | "control" | "alt" | "meta" | "super" | "cmd") {
            return true;
        }
        if action == Some("select-all") {
            preview.page.select_all();
            cx.notify();
            return true;
        }
        let native_copy = action.is_none()
            && !mods.alt
            && ((name == "c" && (mods.platform || mods.control))
                || (name == "insert" && mods.control && !mods.platform && !mods.shift));
        if action == Some("copy") || native_copy {
            if let Some(text) = preview.selected_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                return true;
            }
        }
        self.history_preview = None;
        cx.notify();
        false
    }

    pub(super) fn canvas_menu_state(&self, cx: &gpui_kit::App) -> crate::chrome::CanvasMenuState {
        let session = self.session.read(cx);
        crate::chrome::CanvasMenuState {
            has_selection: self.history_preview.as_ref().map_or_else(
                || session.engine.has_selection(), |p| p.page.has_selection()
            ),
            alternate_screen: session.engine.mode().contains(TermMode::ALT_SCREEN),
            reconnectable: !session.attached_popup
                && self.callbacks.on_reconnect.is_some()
                && matches!(session.status, SessionStatus::Disconnected | SessionStatus::Error)
                && session.auto_reconnect_notice.is_none(),
        }
    }

    pub(super) fn display_selection(&self, cx: &gpui_kit::App) -> Option<String> {
        if let Some(preview) = &self.history_preview {
            preview.selected_text()
        } else {
            self.session.read(cx).copy_selection()
        }
    }

    /// Copy and Paste Selection prefer highlighted history, then the same
    /// pane's live selection. Pointer auto-copy and AI only see visible text.
    pub(super) fn clipboard_selection(&self, cx: &gpui_kit::App) -> Option<String> {
        self.history_preview
            .as_ref()
            .and_then(|preview| preview.selected_text())
            .filter(|text| !text.is_empty())
            .or_else(|| self.session.read(cx).copy_selection())
            .filter(|text| !text.is_empty())
    }

    pub(super) fn preview_snapshot(
        &mut self,
        live: crate::engine::TerminalRenderSnapshot,
    ) -> crate::engine::TerminalRenderSnapshot {
        if !live.alt_screen
            || self
                .history_preview
                .as_ref()
                .is_some_and(|p| p.generation != live.history_generation)
        {
            self.history_preview = None;
        }
        let Some(view) = &mut self.history_preview else {
            return live;
        };
        if view.page.dimensions() != (live.cols, live.rows) {
            view.down = None;
            view.source = Arc::new(view.source.resize(live.cols, live.rows));
            view.top = view.top.min(view.source.max_top(live.rows));
            view.page = view.source.page(live.cols, live.rows, view.top);
        }
        let mut page = view.page.snapshot(false);
        page.cursor_visible = false;
        page.alt_screen = true;
        page
    }
    pub(super) fn preview_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = &mut self.history_preview else {
            return false;
        };
        // Electron captures middle down/up in the container, then handles auxclick
        // even with the history overlay visible. Use the normal local gesture path.
        if event.button == MouseButton::Middle {
            return false;
        }
        if event.button == MouseButton::Left {
            preview.down = Some(event.position);
            let metrics = *self.metrics.lock();
            let (row, col) = preview.caret(&metrics, event.position);
            let side = if col >= metrics.cols { Side::Right } else { Side::Left };
            preview.page.start_selection(SelectionType::Simple, col, row, side);
        } else if event.button == MouseButton::Right {
            self.open_canvas_menu(event.position, cx);
        }
        cx.notify();
        true
    }
    // The preview owns only gestures begun and released inside its text.
    // An outside release leaves the selection intact without copying it.
    pub(super) fn cancel_preview_drag(&mut self) {
        if let Some(preview) = &mut self.history_preview {
            preview.down = None;
        }
    }

    pub(super) fn preview_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = &mut self.history_preview else {
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            preview.down = None;
        } else if preview.down.is_some() {
            let metrics = *self.metrics.lock();
            let (row, col) = preview.caret(&metrics, event.position);
            let side = if col >= metrics.cols { Side::Right } else { Side::Left };
            preview.page.update_selection(col, row, side);
            cx.notify();
        }
        true
    }
    pub(super) fn preview_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preview) = &mut self.history_preview else {
            return false;
        };
        if event.button != MouseButton::Left {
            return event.button != MouseButton::Middle;
        }
        if let Some(start) = preview.down.take() {
            let delta = event.position - start;
            if delta.x.as_f32().hypot(delta.y.as_f32()) <= 4. {
                self.history_preview = None;
            } else if self.copies_pointer_selection(cx) {
                if let Some(text) = self.display_selection(cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn history_scroll_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !shift_only(key.modifiers) {
            return false;
        }
        let direction = match key.key.as_str() {
            "pageup" => 1,
            "pagedown" => -1,
            _ => return false,
        };
        let rows = self.session.read(cx).engine.dimensions().1;
        self.scroll_forced_history(direction * rows.saturating_sub(1).max(1) as i32, w, cx)
    }

    pub(super) fn history_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !shift_only(event.modifiers) {
            return false;
        }
        let lines = match event.delta {
            // gpui's X11 backend maps a physical Shift+vertical wheel to x
            // and drops the original horizontal axis, including on XWayland.
            ScrollDelta::Lines(point)
                if point.y == 0. && point.x != 0. && cx.compositor_name() == "X11" =>
            {
                point.x.signum() as i32 * point.x.abs().round().max(1.) as i32
            }
            ScrollDelta::Lines(point) if point.y != 0. => {
                point.y.signum() as i32 * point.y.abs().round().max(1.) as i32
            }
            ScrollDelta::Pixels(point) if point.y != px(0.) => {
                if point.y > px(0.) {
                    3
                } else {
                    -3
                }
            }
            _ => return false,
        };
        self.scroll_forced_history(lines, w, cx)
    }

    fn scroll_forced_history(
        &mut self,
        lines: i32,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .session
            .read(cx)
            .engine
            .mode()
            .contains(TermMode::ALT_SCREEN)
        {
            let engine = &self.session.read(cx).engine;
            let (cols, rows) = engine.dimensions();
            if let Some(source) = engine.saved_history() {
                let generation = engine.history_generation();
                let current = self
                    .history_preview
                    .as_ref()
                    .filter(|p| p.generation == generation)
                    .map_or(source.initial_top(), |p| p.top);
                let top = current
                    .saturating_add_signed(-(lines as isize))
                    .min(source.max_top(rows));
                let page = source.page(cols, rows, top);
                let live_inset = self.history_preview.as_ref().map_or_else(|| {
                    let m = self.metrics.lock();
                    m.origin - m.bounds.origin
                }, |p| p.live_inset);
                self.cancel_selection_drag();
                self.pending_archive = None;
                self.pending_link_click = None;
                self.history_preview = Some(Preview {
                    generation,
                    live_inset,
                    source,
                    top,
                    page,
                    down: None,
                });
                cx.notify();
            }
            return true;
        }
        self.history_preview = None;
        self.scroll_wheel_lines(lines, cx);
        true
    }
}
