//! xterm SelectionService tracks the pointer on the document during a drag.
//! The grid's hover listeners alone miss movement over the toolbar or a sibling.
use super::*;
use gpui_kit::{App, DispatchPhase, Task, canvas};
use std::time::Duration;

pub(super) struct DragScroll {
    pointer: Point<Pixels>,
    _timer: Task<()>,
}

fn outside_distance(m: &TerminalLayoutMetrics, y: Pixels) -> f32 {
    let bottom = m.origin.y + m.line_height * m.rows as f32;
    f32::from(y - y.clamp(m.origin.y, bottom))
}

impl TerminalView {
    pub(super) fn cancel_selection_drag(&mut self) {
        self.selection_scroll = None;
        self.selecting = false;
        self.selection_before_extension = None;
        self.select_started = None;
    }

    pub(super) fn pointer_drag_capture(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, w, app: &mut App| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = weak.update(app, |view, cx| {
                        // rightClickLongPress observes document movement even
                        // over another pane or a text field. Never consume it.
                        if matches!(view.right_press, Some(super::pointer::RightPress::Pending { .. })) {
                            view.cancel_moved_press(event);
                            if view.right_press.is_none() {
                                cx.notify();
                            }
                        }
                        let Some(button) = event.pressed_button else { return };
                        // xterm MouseService owns this drag on the document until
                        // mouseup, even over a sibling pane or a history overlay.
                        if view.reports_button(button) {
                            view.cancel_moved_press(event);
                            view.forward_mouse_motion(event, cx);
                            cx.stop_propagation();
                        } else if view.selecting && button == MouseButton::Left {
                            view.handle_mouse_move(event, w, cx);
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn drag_selection_to(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let m = *self.metrics.lock();
        let offset = outside_distance(&m, pointer.y);
        let engine = &self.session.read(cx).engine;
        let Some(kind) = engine.selection_kind() else {
            self.cancel_selection_drag();
            cx.notify();
            return;
        };
        let (col, row) = m.pixel_to_cell(pointer);
        let (col, side) = if offset != 0. && kind != SelectionType::Block {
            if offset < 0. {
                (0, Side::Left)
            } else {
                (m.cols.saturating_sub(1), Side::Right)
            }
        } else {
            engine.pointer_selection_edge(col, row, pointer.x > m.cell_bounds(col, row).center().x)
        };
        engine.update_selection(col, row, side);
        cx.notify();
        if offset == 0. {
            self.selection_scroll = None;
            return;
        }
        let (current, history, _) = self.session.read(cx).engine.scroll_position();
        if (offset < 0. && current >= history) || (offset > 0. && current <= 0) {
            self.selection_scroll = None;
            return;
        }
        self.wheel_scroll.cancel();
        if let Some(scroll) = &mut self.selection_scroll {
            scroll.pointer = pointer;
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(50));
        let task = cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |view, cx| {
                let Some(scroll) = view.selection_scroll.take() else {
                    return;
                };
                let pointer = scroll.pointer;
                let m = *view.metrics.lock();
                let offset = outside_distance(&m, pointer.y);
                if offset != 0.
                    && view.selecting
                    && view.session.read(cx).engine.selection_kind().is_some()
                {
                    // xterm scales 1..15 lines over the first 50 CSS pixels.
                    let lines =
                        offset.signum() + (offset.clamp(-50., 50.) * 14. / 50. + 0.5).floor();
                    view.session.read(cx).engine.scroll_display(-(lines as i32));
                    view.drag_selection_to(pointer, cx);
                }
            });
        });
        self.selection_scroll = Some(DragScroll {
            pointer,
            _timer: task,
        });
    }
}

impl TerminalView {
    /// Match TerminalSelectionAIOverlay's delayed write for user selections.
    /// Never schedule for search, restoration, or a history preview.
    pub(super) fn schedule_auto_copy(&mut self, cx: &mut Context<Self>) {
        self.pending_auto_copy = None;
        if !self.copies_pointer_selection(cx) || self.history_preview.is_some() {
            return;
        }
        let session = self.session.read(cx);
        let Some(range) = session.engine.manual_selection_range() else {
            return;
        };
        let Some(text) = session.copy_selection().filter(|s| !s.is_empty()) else {
            return;
        };
        let timer = cx.background_executor().timer(Duration::from_millis(80));
        self.pending_auto_copy = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |view, cx| {
                let session = view.session.read(cx);
                if view.copies_pointer_selection(cx)
                    && view.history_preview.is_none()
                    && session.engine.manual_selection_range() == Some(range)
                    && session.copy_selection().as_ref() == Some(&text)
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            });
        }));
    }
}
