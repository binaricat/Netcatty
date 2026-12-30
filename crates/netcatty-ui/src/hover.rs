use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::{Duration, Instant};

#[derive(Default)]
struct HoverFade {
    from: f32,
    hovered: bool,
    started: Option<Instant>,
}

impl HoverFade {
    const DURATION: Duration = Duration::from_millis(150);
    fn sample(&self, now: Instant) -> (f32, bool) {
        let target = if self.hovered { 1. } else { 0. };
        let Some(started) = self.started else {
            return (target, false);
        };
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= Self::DURATION {
            return (target, false);
        }
        let ease = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.);
        let fraction = ease(elapsed.as_secs_f32() / Self::DURATION.as_secs_f32());
        (self.from + (target - self.from) * fraction, true)
    }
    fn set(&mut self, hovered: bool, now: Instant) {
        if self.hovered != hovered {
            self.from = self.sample(now).0;
            self.hovered = hovered;
            self.started = Some(now);
        }
    }
}

/// Attach a 150ms CSS-style hover transition to this control. The return value ranges
/// from zero at rest to one while hovered, and reverses from its current value.
pub fn hover_progress(
    id: impl Into<ElementId>,
    control: Stateful<Div>,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, f32) {
    let fade = window.use_keyed_state(id.into(), cx, |_, _| HoverFade::default());
    let state = fade.read(cx);
    let (amount, animating) = state.sample(Instant::now());
    let amount = if cx.reduce_motion() {
        if state.hovered {
            1.
        } else {
            0.
        }
    } else {
        if animating {
            window.request_animation_frame();
        }
        amount
    };
    let control = control.on_hover(move |over, _, cx| {
        fade.update(cx, |s, cx| {
            s.set(*over, Instant::now());
            cx.notify();
        })
    });
    (control, amount)
}

/// Official `.elevate` (`index.css:693-699`), used by every Vault grid card:
/// `transition: transform 140ms ease` and `.elevate:hover { transform: translateY(-2px) }`.
/// Measured in the Electron window: 2px upward, 140ms, CSS `ease`
/// (cubic-bezier(0.25, 0.1, 0.25, 1)), same curve in reverse on mouse-out, and no
/// shadow/border/background/scale change.
pub const VAULT_GRID_HOVER_LIFT_PX: f32 = 2.0;
pub const VAULT_GRID_HOVER_LIFT_DURATION: Duration = Duration::from_millis(140);

#[derive(Default)]
struct HoverLift {
    from: f32,
    hovered: bool,
    started: Option<Instant>,
}

impl HoverLift {
    fn sample(&self, now: Instant) -> (f32, bool) {
        let target = if self.hovered {
            VAULT_GRID_HOVER_LIFT_PX
        } else {
            0.
        };
        let Some(started) = self.started else {
            return (target, false);
        };
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= VAULT_GRID_HOVER_LIFT_DURATION {
            return (target, false);
        }
        let ease = gpui_kit::base::animation::cubic_bezier(0.25, 0.1, 0.25, 1.);
        let fraction = ease(elapsed.as_secs_f32() / VAULT_GRID_HOVER_LIFT_DURATION.as_secs_f32());
        (self.from + (target - self.from) * fraction, true)
    }
    fn set(&mut self, hovered: bool, now: Instant) {
        if self.hovered != hovered {
            self.from = self.sample(now).0;
            self.hovered = hovered;
            self.started = Some(now);
        }
    }
}

/// Attach the `.elevate` hover lift to a Vault grid card. The card is shifted up by
/// [`VAULT_GRID_HOVER_LIFT_PX`] over [`VAULT_GRID_HOVER_LIFT_DURATION`] with the CSS
/// `ease` curve, and returns along the same curve when the pointer leaves. A hover
/// change mid-transition continues from the current offset, as a CSS transition does.
///
/// GPUI has no element transform, so the shift is applied as a relative `top` offset:
/// the painted card moves while its layout box stays put, like `transform` does.
/// At rest no offset is applied at all, so the card renders exactly as before.
pub fn vault_grid_hover_lift(
    id: impl Into<ElementId>,
    control: Stateful<Div>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let lift = window.use_keyed_state(id.into(), cx, |_, _| HoverLift::default());
    let (offset, hovered, animating) = {
        let state = lift.read(cx);
        let (offset, animating) = state.sample(Instant::now());
        (offset, state.hovered, animating)
    };
    let offset = if cx.reduce_motion() {
        if hovered {
            VAULT_GRID_HOVER_LIFT_PX
        } else {
            0.
        }
    } else {
        if animating {
            window.request_animation_frame();
        }
        offset
    };
    control
        .on_hover(move |over, _, cx| {
            lift.update(cx, |s, cx| {
                s.set(*over, Instant::now());
                cx.notify();
            });
            cx.refresh_windows();
        })
        .when(offset > 0., |row| row.top(px(-offset)))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn hover_reverses_from_its_current_color_and_stops_at_150ms() {
        let now = Instant::now();
        let mut fade = HoverFade::default();
        assert_eq!(fade.sample(now), (0., false));
        fade.set(true, now);
        let mid = now + Duration::from_millis(75);
        let value = fade.sample(mid).0;
        assert!(value > 0. && value < 1.);
        fade.set(false, mid);
        assert_eq!(fade.sample(mid).0, value);
        assert_eq!(fade.sample(mid + Duration::from_millis(150)), (0., false));
        fade.set(true, mid + Duration::from_secs(1));
        assert_eq!(fade.sample(mid + Duration::from_millis(1150)), (1., false));
    }

    #[::core::prelude::v1::test]
    fn grid_lift_reaches_2px_in_140ms_and_reverses_on_the_same_curve() {
        let now = Instant::now();
        let mut lift = HoverLift::default();
        assert_eq!(lift.sample(now), (0., false));
        lift.set(true, now);
        let mid = now + Duration::from_millis(70);
        let value = lift.sample(mid).0;
        assert!(value > 0. && value < VAULT_GRID_HOVER_LIFT_PX);
        assert_eq!(
            lift.sample(now + VAULT_GRID_HOVER_LIFT_DURATION),
            (VAULT_GRID_HOVER_LIFT_PX, false)
        );
        lift.set(false, mid);
        assert_eq!(lift.sample(mid).0, value);
        assert_eq!(
            lift.sample(mid + VAULT_GRID_HOVER_LIFT_DURATION),
            (0., false)
        );
    }

    #[::core::prelude::v1::test]
    fn grid_lift_eases_like_css_ease() {
        let ease = gpui_kit::base::animation::cubic_bezier(0.25, 0.1, 0.25, 1.);
        assert_eq!(ease(0.), 0.);
        assert_eq!(ease(1.), 1.);
        // CSS `ease` is ahead of linear in the first half and settles at the end.
        assert!(ease(0.25) > 0.25);
        assert!(ease(0.75) > 0.75);
        assert!(ease(0.95) > 0.95);
    }
}
