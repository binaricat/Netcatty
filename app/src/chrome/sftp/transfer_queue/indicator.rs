use super::*;
use SftpTransferStatus as Status;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Spin,
    Bounce,
    Pulse,
    Still,
}

fn motion(item: &SftpTransferItem) -> Motion {
    match item.status {
        _ if item.reconnecting() => Motion::Spin,
        Status::Active => Motion::Spin,
        Status::Pausing if !item.pause_failed() => Motion::Spin,
        Status::Queued if item.details.is_directory => Motion::Pulse,
        Status::Queued => Motion::Bounce,
        _ => Motion::Still,
    }
}

fn pulse(t: f32) -> f32 {
    0.5 + 0.5 * (2. * t - 1.).abs()
}

pub(super) fn icon(item: &SftpTransferItem, tokens: &NetcattyTokens) -> AnyElement {
    let muted = tokens.muted_foreground;
    let amber: Hsla = rgb(0xf59e0b).into();
    let (name, color) = match item.status {
        _ if item.reconnecting() => (IconName::LoaderCircle, tokens.primary),
        Status::Active => (IconName::LoaderCircle, tokens.primary),
        Status::Queued if item.details.is_directory => (IconName::FolderUp, muted),
        Status::Queued => (IconName::ArrowDown, muted),
        Status::Pausing if !item.pause_failed() => (IconName::LoaderCircle, amber),
        Status::Paused | Status::Interrupted | Status::Attention | Status::Pausing => {
            (IconName::Pause, amber)
        }
        Status::Completed => (IconName::CircleCheck, rgb(0x22c55e).into()),
        Status::Failed => (IconName::CircleX, tokens.destructive),
        Status::Cancelled => (IconName::CircleX, muted),
    };
    let icon = Icon::new(name).size(px(12.)).text_color(color);
    match motion(item) {
        Motion::Spin => icon
            .with_animation(
                "spin",
                Animation::new(Duration::from_secs(1)).repeat(),
                |icon, t| icon.transform(Transformation::rotate(percentage(t))),
            )
            .into_any_element(),
        Motion::Pulse => div()
            .child(icon)
            .with_animation(
                "pulse",
                Animation::new(Duration::from_secs(2)).repeat(),
                |el, t| el.opacity(pulse(t)),
            )
            .into_any_element(),
        Motion::Bounce => div()
            .relative()
            .child(icon)
            .with_animation(
                "bounce",
                Animation::new(Duration::from_secs(1)).repeat(),
                |el, t| el.top(px(-3. * (2. * t - 1.).powi(2))),
            )
            .into_any_element(),
        Motion::Still => icon.into_any_element(),
    }
}

#[derive(Clone, Copy)]
struct Width {
    from: f32,
    to: f32,
    start: Instant,
}

impl Width {
    fn new(to: f32, start: Instant) -> Self {
        Self {
            from: to,
            to,
            start,
        }
    }

    fn sample(&mut self, next: f32, now: Instant) -> f32 {
        let t = (now.duration_since(self.start).as_secs_f32() / 0.220).min(1.);
        let shown = if t == 1. {
            self.to
        } else {
            self.from + (self.to - self.from) * t
        };
        // A new sample can arrive before the previous 220ms transition ends.
        if next != self.to {
            *self = Self {
                from: shown,
                to: next,
                start: now,
            };
        }
        shown
    }
}

#[derive(IntoElement)]
pub(super) struct Bar {
    fraction: f32,
    pulse: bool,
    color: Hsla,
    gradient: bool,
}

pub(super) fn bar(
    item: &SftpTransferItem,
    progress: &progress::Progress,
    tokens: &NetcattyTokens,
) -> Bar {
    let paused = matches!(item.status, Status::Paused | Status::Interrupted);
    let color = if paused {
        Hsla::from(rgb(0xf59e0b)).alpha(0.8)
    } else if progress.pulse {
        tokens.muted_foreground.alpha(0.5)
    } else {
        tokens.primary
    };
    Bar {
        fraction: progress.fraction,
        pulse: progress.pulse,
        color,
        gradient: !paused && !progress.pulse,
    }
}

impl RenderOnce for Bar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        // The enclosing row is keyed by transfer id. A recycled visible slot
        // must not animate from the previous task's checkpoint.
        let state = window.use_keyed_state("tx-width", cx, |_, _| {
            Cell::new(Width::new(self.fraction, now))
        });
        let state = state.read(cx);
        let mut width = state.get();
        let shown = width.sample(self.fraction, now);
        state.set(width);
        if shown != self.fraction {
            window.request_animation_frame();
        }
        let bar = div().h_full().w(relative(shown));
        if self.gradient {
            let half = |start: Hsla, end: Hsla| {
                div().h_full().w(relative(0.5)).bg(linear_gradient(
                    90.,
                    linear_color_stop(start, 0.),
                    linear_color_stop(end, 1.),
                ))
            };
            let middle = self.color.alpha(0.9);
            bar.flex()
                .child(half(self.color, middle))
                .child(half(middle, self.color))
                .into_any_element()
        } else if self.pulse {
            bar.bg(self.color)
                .with_animation(
                    "sftp-progress-pulse",
                    Animation::new(Duration::from_secs(2)).repeat(),
                    |el, t| el.opacity(pulse(t)),
                )
                .into_any_element()
        } else {
            bar.bg(self.color).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn width_follows_latest_sample_without_jumping_or_restarting_on_redraw() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut width = Width::new(0.25, start);
        assert_eq!(width.sample(0.75, start), 0.25);
        assert_eq!(width.sample(0.75, at(55)), 0.375);
        assert_eq!(width.sample(1., at(110)), 0.5);
        assert_eq!(width.sample(1., at(220)), 0.75);
        assert_eq!(width.sample(1., at(330)), 1.);
        assert_eq!(width.sample(0., at(500)), 1.);
        assert_eq!(width.sample(0., at(720)), 0.);
    }

    #[::core::prelude::v1::test]
    fn queued_icon_tracks_file_folder_reconnect_and_pause_refusal() {
        let mut item = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
        item.error = None;
        item.details = Default::default();
        item.status = Status::Queued;
        assert_eq!(motion(&item), Motion::Bounce);
        item.details.is_directory = true;
        assert_eq!(motion(&item), Motion::Pulse);
        item.details.reconnect_required = true;
        assert_eq!(motion(&item), Motion::Spin);
        item.details.reconnect_required = false;
        item.status = Status::Pausing;
        assert_eq!(motion(&item), Motion::Spin);
        item.details.pause_failure = Some("refused".into());
        assert_eq!(motion(&item), Motion::Still);
        item.status = Status::Completed;
        assert_eq!(motion(&item), Motion::Still);
    }
}
