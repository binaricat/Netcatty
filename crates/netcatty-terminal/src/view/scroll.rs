//! Wheel scrolling follows the terminal viewport, including small trackpad deltas
//! and xterm's optional 120ms easing for larger jumps through history.
use super::*;
use std::time::Instant;

/// Native xterm keydown scrolls before Netcatty's onData handler. The
/// latter already covers printable input and optionally control sequences.
/// Only supplement it on the originating keyboard, never paste or peers.
pub(super) fn native_key_scroll(
    stroke: &gpui_kit::Keystroke,
    data: &[u8],
    config: &crate::TerminalConfig,
) -> bool {
    if !config.scroll_on_input
        || config.scroll_on_key_press
        || !data.first().is_some_and(u8::is_ascii_control)
    {
        return false;
    }

    // Netcatty intercepts configured Shift+Enter and macOS Option shortcuts
    // before xterm and writes their bytes directly.
    let mods = stroke.modifiers;
    let key = stroke.key.as_str();
    if !mods.control && !mods.platform {
        if mods.shift
            && !mods.alt
            && matches!(key, "enter" | "return")
            && config.shift_enter.as_deref().is_some_and(|s| !s.is_empty())
        {
            return false;
        }
        if cfg!(target_os = "macos")
            && mods.alt
            && ((!mods.shift && matches!(key, "left" | "right") && config.option_arrow_word_jump)
                || matches!(data, b"\x1b." | b"\x1b_"))
        {
            return false;
        }
    }
    true
}

#[derive(Default)]
pub(super) struct WheelScroll {
    fraction: f32,
    application_fraction: f32,
    animation: Option<ScrollAnimation>,
}

struct ScrollAnimation {
    from: i32,
    target: i32,
    last: i32,
    start: Instant,
}

impl WheelScroll {
    pub(super) fn cancel(&mut self) {
        self.animation = None;
    }

    /// xterm's passive viewport chooses the predominant wheel axis before
    /// applying Alt's fast-scroll multiplier. A horizontal swipe must not
    /// contribute even a fractional row to the next vertical gesture.
    pub(super) fn whole_lines(&mut self, event: &ScrollEvent, delta: f32) -> i32 {
        let horizontal = match event.delta {
            ScrollDelta::Lines(p) => p.x.abs() > p.y.abs(),
            ScrollDelta::Pixels(p) => f32::from(p.x).abs() > f32::from(p.y).abs(),
        };
        if horizontal || delta == 0. {
            return 0;
        }
        self.fraction += delta * if event.modifiers.alt { 5. } else { 1. };
        let lines = self.fraction.round() as i32;
        self.fraction -= lines as f32;
        lines
    }
}

impl ScrollAnimation {
    fn line(&self, progress: f32, viewport: i32) -> i32 {
        let from = self.from as f32;
        let target = self.target as f32;
        let distance = target - from;
        let viewport = viewport as f32;
        let (a, b, t) = if distance.abs() <= 2.5 * viewport {
            (from, target, progress)
        } else if progress < 0.33 {
            (
                from,
                from + 0.75 * viewport * distance.signum(),
                progress / 0.33,
            )
        } else {
            (
                target - 0.75 * viewport * distance.signum(),
                target,
                (progress - 0.33) / 0.67,
            )
        };
        (a + (b - a) * (1. - (1. - t).powi(3))).round() as i32
    }
}

impl TerminalView {
    /// xterm emits at most one application event per wheel gesture. Accumulate
    /// tiny trackpad deltas separately from ordinary scrollback.
    pub(super) fn application_wheel(
        &mut self,
        event: &ScrollEvent,
        mode: TermMode,
        delta: f32,
        cx: &mut Context<Self>,
    ) {
        self.wheel_scroll.cancel();
        if delta == 0. || event.modifiers.shift {
            return;
        }
        if let ScrollDelta::Pixels(p) = event.delta {
            let speed = if event.modifiers.alt || event.modifiers.control {
                5.
            } else {
                1.
            };
            let trackpad = if f32::from(p.y).abs() < 50. { 0.3 } else { 1. };
            let fraction = &mut self.wheel_scroll.application_fraction;
            *fraction += delta * trackpad * speed;
            if fraction.abs() < 1. {
                return;
            }
            *fraction %= 1.;
        }
        if mode.intersects(TermMode::MOUSE_MODE) {
            let button = if delta > 0. {
                TermMouseButton::WheelUp
            } else {
                TermMouseButton::WheelDown
            };
            self.report_button(button, true, event.position, event.modifiers, cx);
        } else {
            let sequence = match (mode.contains(TermMode::APP_CURSOR), delta > 0.) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1bOB",
                (false, true) => b"\x1b[A",
                (false, false) => b"\x1b[B",
            };
            self.send_pointer_input(Bytes::from_static(sequence), false, cx);
        }
    }

    pub(super) fn scroll_wheel_lines(&mut self, lines: i32, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if !session.config.smooth_scrolling {
            self.wheel_scroll.cancel();
            self.session.update(cx, |s, cx| s.scroll_lines(lines, cx));
            self.reposition_completion_popup(cx);
            return;
        }
        let (current, limit, _) = session.engine.scroll_position();
        let previous = self
            .wheel_scroll
            .animation
            .as_ref()
            .filter(|a| a.last == current);
        let target = previous
            .map_or(current, |a| a.target)
            .saturating_add(lines)
            .clamp(0, limit);
        if previous.is_some_and(|a| a.target == target) {
            return;
        }
        self.wheel_scroll.animation = (current != target).then(|| ScrollAnimation {
            from: current,
            last: current,
            target,
            start: cx.background_executor().now(),
        });
        if self.wheel_scroll.animation.is_some() {
            cx.notify();
        }
    }

    pub(super) fn advance_wheel_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(animation) = &mut self.wheel_scroll.animation else {
            return;
        };
        let session = self.session.read(cx);
        let (current, limit, viewport) = session.engine.scroll_position();
        if !session.config.smooth_scrolling || current != animation.last {
            self.wheel_scroll.cancel();
            return;
        }
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(animation.start);
        let progress = ((elapsed.as_secs_f32() + 0.010) / 0.130).clamp(0., 1.);
        animation.target = animation.target.min(limit);
        animation.last = animation.line(progress, viewport);
        if animation.last != current {
            session.engine.scroll_display(animation.last - current);
        }
        if progress >= 1. {
            self.wheel_scroll.cancel();
        } else {
            let id = cx.entity().entity_id();
            window.on_next_frame(move |_, cx| cx.notify(id));
        }
    }
}
