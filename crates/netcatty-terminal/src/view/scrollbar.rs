//! Xterm's vertical scrollbar reserves its width even when the primary buffer
//! has no history. The slider uses each terminal's own foreground color.
use super::*;
use gpui_kit::{canvas, AnyElement, App, DispatchPhase, Hsla};
use std::time::{Duration, Instant};

pub(super) const WIDTH: f32 = 14.;

#[derive(Clone, Copy)]
struct Drag {
    point: gpui_kit::Point<Pixels>,
    offset: i32,
    history: i32,
    travel: f32,
}

#[derive(Default)]
pub(super) struct ScrollBar {
    over_grid: bool,
    over_thumb: bool,
    drag: Option<Drag>,
    last_position: Option<(i32, i32, i32)>,
    reveal_until: Option<Instant>,
    transition: Option<(Instant, f32, bool)>,
}

impl ScrollBar {
    fn opacity(&self, now: Instant) -> f32 {
        let Some((start, from, show)) = self.transition else {
            return 0.;
        };
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        let time = if show { 0.100 } else { 0.800 };
        let wanted = if show { 1. } else { 0. };
        from + (wanted - from) * (elapsed / time).min(1.)
    }

    pub(super) fn hover_grid(&mut self, inside: bool) {
        self.over_grid = inside;
        if !inside {
            self.reveal_until = None;
        }
    }
}

impl TerminalView {
    pub(super) fn vertical_scrollbar(
        &mut self,
        foreground: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session.read(cx);
        let mode = session.engine.mode();
        let (offset, history, rows) = session.engine.scroll_position();
        if mode.contains(TermMode::ALT_SCREEN) || history == 0 || session.config.scrollback == 0 {
            self.scrollbar.drag = None;
            self.scrollbar.reveal_until = None;
            self.scrollbar.transition = None;
            self.scrollbar.over_thumb = false;
            self.scrollbar.last_position = None;
            return None;
        }
        let size = self.metrics.lock();
        let height = f32::from(size.line_height) * rows as f32;
        let origin = size.origin.y;
        drop(size);
        let thumb = (height * rows as f32 / (history + rows) as f32)
            .floor()
            .max(20.)
            .min(height);
        let travel = (height - thumb).max(0.);
        if travel == 0. {
            return None;
        }
        let top = (travel * (history - offset) as f32 / history as f32).round();
        let now = cx.background_executor().now();
        let state = &mut self.scrollbar;
        let position = (history - offset, history, rows);
        if state.last_position.replace(position) != Some(position) {
            state.reveal_until = Some(now + Duration::from_millis(500));
        }
        let linger = state.reveal_until.is_some_and(|time| time > now);
        let visible = state.over_grid || state.drag.is_some() || linger;
        let opacity = state.opacity(now);
        if state.transition.map(|(_, _, v)| v) != Some(visible) {
            state.transition = Some((now, opacity, visible));
        }
        if (visible && opacity < 1.) || (!visible && opacity > 0.) || (linger && !state.over_grid) {
            let id = cx.entity().entity_id();
            window.on_next_frame(move |_, app| app.notify(id));
        }
        if !visible && opacity <= 0. {
            return None;
        }
        let alpha = if state.drag.is_some() {
            128. / 255.
        } else if state.over_thumb {
            0.4
        } else {
            0.2
        };
        let slider = div()
            .id("terminal-scroll-thumb")
            .debug_selector(|| "terminal-scroll-thumb".into())
            .absolute()
            .left_0()
            .top(px(top))
            .w_full()
            .h(px(thumb))
            .bg(foreground.alpha(alpha * opacity))
            .when(visible, |e| {
                e.on_hover(cx.listener(|v, over, _, cx| {
                    v.scrollbar.over_thumb = *over;
                    cx.notify();
                }))
            });
        let mut track = div()
            .id("terminal-scroll-track")
            .debug_selector(|| "terminal-scroll-track".into())
            .cursor_default()
            .absolute()
            .right_0()
            .top(px(4.))
            .w(px(WIDTH))
            .h(px(height))
            .child(slider);
        if visible {
            track = track
                .on_scroll(cx.listener(Self::handle_scroll_wheel))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        v.wheel_scroll.cancel();
                        let y = f32::from(event.position.y - origin);
                        let initial = if y >= top && y <= top + thumb {
                            offset
                        } else {
                            (history - ((y - thumb / 2.) * history as f32 / travel).round() as i32)
                                .clamp(0, history)
                        };
                        v.session.read(cx).engine.scroll_display(initial - offset);
                        v.scrollbar.drag = Some(Drag {
                            point: event.position,
                            offset: initial,
                            history,
                            travel,
                        });
                        cx.notify();
                    }),
                );
        }
        if state.drag.is_some() {
            let view = cx.weak_entity();
            track = track.child(
                canvas(
                    |_, _, _| {},
                    move |_, (), window, _| {
                        let mouse_move = view.clone();
                        window.on_mouse_event(
                            move |event: &MouseMoveEvent, phase, _, app: &mut App| {
                                if phase != DispatchPhase::Capture {
                                    return;
                                }
                                let _ = mouse_move.update(app, |v, cx| {
                                    let Some(drag) = v.scrollbar.drag else {
                                        return;
                                    };
                                    if event.pressed_button != Some(MouseButton::Left) {
                                        v.scrollbar.drag = None;
                                        cx.notify();
                                        return;
                                    }
                                    let moved = if cfg!(target_os = "windows")
                                        && (event.position.x - drag.point.x).abs() > px(140.)
                                    {
                                        0
                                    } else {
                                        (f32::from(event.position.y - drag.point.y)
                                            * drag.history as f32
                                            / drag.travel)
                                            .round() as i32
                                    };
                                    let engine = &v.session.read(cx).engine;
                                    let (current, history, _) = engine.scroll_position();
                                    let next = (drag.offset - moved).clamp(0, history);
                                    if next != current {
                                        engine.scroll_display(next - current);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                });
                            },
                        );
                        let mouse_up = view.clone();
                        window.on_mouse_event(
                            move |event: &MouseUpEvent, phase, _, app: &mut App| {
                                if phase == DispatchPhase::Capture
                                    && event.button == MouseButton::Left
                                {
                                    let _ = mouse_up.update(app, |v, cx| {
                                        v.scrollbar.drag = None;
                                        cx.stop_propagation();
                                        cx.notify();
                                    });
                                }
                            },
                        );
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        Some(track.into_any_element())
    }
}
