//! Animate only a mounted split. Switching back to an already enlarged tab
//! should not start another transition, nor should transfer progress restart it.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy)]
struct Motion {
    side: SftpPaneSide,
    start: Instant,
    from: f32,
    to: f32,
}

impl Motion {
    fn amount(self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        if elapsed >= 0.150 || self.from == self.to {
            return self.to;
        }
        let ease_out = gpui_kit::base::animation::cubic_bezier(0., 0., 0.2, 1.);
        self.from + (self.to - self.from) * ease_out(elapsed / 0.150)
    }
}

pub(super) fn frame(
    target: Option<SftpPaneSide>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(SftpPaneSide, f32)> {
    let now = cx.background_executor().now();
    let state = window.use_keyed_state("sftp-zoom-motion", cx, |_, _| {
        Cell::new(target.map(|side| Motion { side, start: now, from: 1., to: 1. }))
    });
    let current = state.read(cx);
    let previous = current.get();
    let side = target.or_else(|| previous.map(|old| old.side))?;
    let to = if target.is_some() { 1. } else { 0. };
    let old = previous.filter(|old| old.side == side);
    let motion = old.filter(|old| old.to == to).unwrap_or_else(|| Motion {
        side,
        start: now,
        from: old.map_or(0., |old| old.amount(now)),
        to,
    });
    let amount = if cx.reduce_motion() { to } else { motion.amount(now) };
    if amount == to {
        current.set(target.map(|_| Motion { from: to, ..motion }));
        target.map(|side| (side, to))
    } else {
        current.set(Some(motion));
        window.request_animation_frame();
        Some((side, amount))
    }
}

// Interpolate the four edges against the current split, including custom
// widths and the vertical layout. Avoid a cached destination on resize.
pub(super) fn position(
    pane: Stateful<Div>,
    side: SftpPaneSide,
    amount: f32,
    stacked: bool,
    ratio: f32,
    size: Size<Pixels>,
) -> Stateful<Div> {
    let inset = px(12.) * amount;
    let remaining = 1. - amount;
    let before = if side == SftpPaneSide::Right { ratio } else { 0. };
    let after = if side == SftpPaneSide::Left { 1. - ratio } else { 0. };
    let w = if stacked { px(0.) } else { size.width * remaining };
    let h = if stacked { size.height * remaining } else { px(0.) };
    pane.left(inset + w * before)
        .right(inset + w * after)
        .top(inset + h * before)
        .bottom(inset + h * after)
}
