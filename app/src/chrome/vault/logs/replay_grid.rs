use gpui_kit::*;
use netcatty_terminal::{
    element::{TerminalElement, TerminalLayoutMetrics},
    engine::{CursorShape, TerminalConfig, TerminalEngine},
    themes::TerminalPalette,
};
use parking_lot::Mutex;
use std::sync::Arc;

pub type Transcript = Arc<str>;

struct GridState {
    source: Transcript,
    engine: Arc<TerminalEngine>,
    metrics: Arc<Mutex<TerminalLayoutMetrics>>,
    pending_scroll: f32,
    drag_position: Option<Point<Pixels>>,
    column_drag: bool,
    scroll_tick: Option<Task<()>>,
}
impl GridState {
    fn new() -> Self {
        Self {
            source: Arc::from(""),
            engine: Arc::new(TerminalEngine::new(80, 24, 10_000)),
            metrics: Default::default(),
            pending_scroll: 0.0,
            drag_position: None,
            column_drag: false,
            scroll_tick: None,
        }
    }
    fn update(&mut self, source: &Transcript) {
        if Arc::ptr_eq(source, &self.source) || source == &self.source {
            return;
        }
        let (cols, rows) = self.engine.dimensions();
        let engine = Arc::new(TerminalEngine::new(cols, rows, 10_000));
        engine.feed_bytes(source.as_bytes());
        engine.drain_side_events();
        self.source = source.clone();
        self.engine = engine;
        self.end_drag();
        self.pending_scroll = 0.;
    }

    fn pointer_cell(&self, position: Point<Pixels>) -> (usize, usize, bool) {
        let metrics = self.metrics.lock();
        let (x, y) = metrics.pixel_to_cell(position);
        (x, y, position.x > metrics.cell_bounds(x, y).center().x)
    }

    fn end_drag(&mut self) {
        self.drag_position = None;
        self.scroll_tick = None;
    }

    // xterm SelectionService ramps from one to fifteen rows per 50 ms.
    // The native engine takes positive deltas towards older lines.
    fn scroll_delta(&self) -> i32 {
        let Some(position) = self.drag_position else {
            return 0;
        };
        let metrics = self.metrics.lock();
        let y = f32::from(position.y - metrics.origin.y);
        let height = f32::from(metrics.line_height) * metrics.rows as f32;
        let outside = y - y.clamp(0., height);
        if outside == 0. {
            return 0;
        }
        let fraction = outside.clamp(-50., 50.) / 50.;
        -(fraction.signum() + (fraction * 14. + 0.5).floor()) as i32
    }

    fn extend_drag(&self, position: Point<Pixels>) {
        let (mut x, y, mut right) = self.pointer_cell(position);
        if !self.column_drag {
            let delta = self.scroll_delta();
            if delta > 0 {
                (x, right) = (0, false);
            } else if delta < 0 {
                (x, right) = (self.metrics.lock().cols.saturating_sub(1), true);
            }
        }
        self.engine.drag_log_selection(x, y, right);
    }

    fn drag(&mut self, position: Point<Pixels>, window: &mut Window) {
        if self.drag_position.is_some_and(|start| start != position) {
            self.drag_position = Some(position);
            self.extend_drag(position);
            window.refresh();
        }
    }

    fn schedule_scroll(
        &mut self,
        offset: usize,
        history: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = self.scroll_delta();
        if delta == 0 || (delta > 0 && offset >= history) || (delta < 0 && offset == 0) {
            self.scroll_tick = None;
            return;
        }
        if self.scroll_tick.is_some() {
            return;
        }
        let weak = cx.weak_entity();
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(50));
        self.scroll_tick = Some(window.spawn(cx, async move |cx| {
            timer.await;
            let _ = cx.update(|window, cx| {
                let _ = weak.update(cx, |grid, _| {
                    grid.scroll_tick = None;
                    if let Some(position) = grid.drag_position {
                        grid.engine.scroll_display(grid.scroll_delta());
                        grid.extend_drag(position);
                        window.refresh();
                    }
                });
            });
        }));
    }

    fn copy(&self, cx: &mut App) {
        if let Some(text) = self.engine.copy_selection(false).filter(|s| !s.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}
#[derive(IntoElement)]
pub(super) struct ReplayGrid {
    pub id: String,
    pub transcript: Transcript,
    pub size: f32,
    pub palette: TerminalPalette,
}
impl RenderOnce for ReplayGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            SharedString::from(format!("log-terminal-{}", self.id)),
            cx,
            |_, _| GridState::new(),
        );
        state.update(cx, |state, _| state.update(&self.transcript));
        let current = state.read(cx);
        let engine = current.engine.clone();
        let config = TerminalConfig {
            font_size: self.size,
            font_family: "JetBrains Mono".into(),
            cursor_blink: false,
            cursor_shape: CursorShape::Underline,
            ..TerminalConfig::default()
        };
        let snapshot = engine.snapshot(false);
        let metrics = current.metrics.clone();
        if current.drag_position.is_some() {
            state.update(cx, |grid, cx| {
                grid.schedule_scroll(snapshot.display_offset, snapshot.history_size, window, cx)
            });
        }
        let engine_resize = engine.clone();
        let dims = (snapshot.cols, snapshot.rows);
        let grid = TerminalElement::new(
            "log-terminal-grid",
            snapshot,
            self.palette,
            config,
            vec![],
            Arc::default(),
            0,
            None,
            false,
            metrics,
            Some(Arc::new(move |cols, rows| {
                engine_resize.resize(cols as usize, rows as usize);
            })),
        )
        .with_paint_input({
            let engine = engine.clone();
            let movement = state.clone();
            move |_, w, _| {
                // A drag remains owned by the grid after crossing its hitbox.
                w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                    if phase.capture() && movement.read(cx).drag_position.is_some() {
                        movement.update(cx, |grid, _| {
                            if ev.pressed_button == Some(MouseButton::Left) {
                                grid.drag(ev.position, w);
                            } else {
                                grid.end_drag();
                            }
                        });
                    }
                });
                if dims != engine.dimensions() {
                    w.on_next_frame(|w, _| w.refresh())
                }
            }
        });
        let focus = window
            .use_keyed_state(
                SharedString::from(format!("log-terminal-focus-{}", self.id)),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let down = state.clone();
        let up = state.clone();
        let release = move |ev: &MouseUpEvent, w: &mut Window, cx: &mut App| {
            up.update(cx, |s, _| {
                s.drag(ev.position, w);
                s.end_drag();
            });
        };
        let copy = state.clone();
        let keys = state.clone();
        div()
            .id("log-terminal-viewport")
            .debug_selector(|| "log-terminal-viewport".into())
            .track_focus(&focus)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                w.focus(&focus, cx);
                down.update(cx, |s, _| {
                    let (x, y, right) = s.pointer_cell(ev.position);
                    s.engine.start_log_selection(
                        x,
                        y,
                        right,
                        ev.click_count as usize,
                        ev.modifiers,
                    );
                    s.end_drag();
                    s.column_drag = ev.modifiers.alt && ev.click_count == 1;
                    s.drag_position = Some(ev.position);
                });
                w.refresh();
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, release.clone())
            .on_mouse_up_out(MouseButton::Left, release)
            .on_action(move |_: &gpui_kit::base::input::Copy, _, cx| {
                copy.update(cx, |s, cx| s.copy(cx));
                cx.stop_propagation();
            })
            .on_key_down(move |ev: &KeyDownEvent, w, cx| {
                let mods = ev.keystroke.modifiers;
                let primary = if cfg!(target_os = "macos") {
                    mods.platform && !mods.control
                } else {
                    mods.control && !mods.platform
                };
                if !primary || mods.alt {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "c" => keys.update(cx, |s, cx| s.copy(cx)),
                    "a" if !mods.shift => {
                        keys.read(cx).engine.select_all();
                        w.refresh();
                    }
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            })
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(8.))
            .bg(self.palette.background)
            .on_scroll(move |e, window, cx| {
                let height = px(self.size.max(1.));
                let delta = f32::from(e.delta.pixel_delta(height).y) / f32::from(height);
                if delta != 0.0 {
                    state.update(cx, |s, _| {
                        s.pending_scroll += delta;
                        let lines = s.pending_scroll.trunc() as i32;
                        s.pending_scroll -= lines as f32;
                        if lines != 0 {
                            s.engine.scroll_display(lines);
                        }
                    });
                    window.refresh();
                    cx.stop_propagation();
                }
            })
            .child(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn log_replay_drag_speed_and_column_selection_match_xterm() {
        let mut grid = GridState::new();
        {
            let mut metrics = grid.metrics.lock();
            metrics.origin = point(px(0.), px(60.));
            metrics.cols = 80;
            metrics.rows = 24;
            metrics.line_height = px(10.);
            metrics.cell_width = px(8.);
        }
        for (y, lines) in [
            (0., 15),
            (35., 8),
            (59., 1),
            (60., 0),
            (300., 0),
            (325., -8),
            (400., -15),
        ] {
            grid.drag_position = Some(point(px(32.), px(y)));
            assert_eq!(grid.scroll_delta(), lines);
        }
        grid.engine.feed_bytes(b"abcdef\r\nabcdef\r\nabcdef");
        let modifiers = Modifiers {
            alt: true,
            ..Default::default()
        };
        grid.engine.start_log_selection(1, 2, false, 1, modifiers);
        grid.column_drag = true;
        grid.drag_position = Some(point(px(32.), px(20.)));
        grid.extend_drag(grid.drag_position.unwrap());
        assert_eq!(
            grid.engine.copy_selection(false).unwrap().trim_end(),
            "bcd\nbcd\nbcd"
        );
        grid.end_drag();
        assert_eq!(grid.scroll_delta(), 0);
    }

    #[::core::prelude::v1::test]
    fn replay_displays_edited_terminal_output_and_discards_side_effects() {
        let source =
            Transcript::from("temporary\r\x1b[2Kfirst\r\nsecond\r\n新行\x1b]0;Log title\x07");
        let mut grid = GridState::new();
        grid.update(&source);
        let text = grid.engine.screen_snapshot_text(100);
        assert!(text.contains("first") && text.contains("second") && text.contains("新行"));
        assert!(!text.contains("temporary") && !text.contains("Log title"));
        assert!(grid.engine.drain_side_events().is_empty());
        let existing = grid.engine.clone();
        grid.update(&source);
        assert!(Arc::ptr_eq(&existing, &grid.engine));
    }
}
