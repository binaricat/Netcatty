use super::*;
use std::time::Duration;

const ROTATION_TIME: Duration = Duration::from_millis(200);

#[derive(Default)]
struct View {
    scroll: ScrollHandle,
    follow: Option<usize>,
    timer: bool,
    disclosure: Disclosure,
}

#[derive(Default)]
pub(super) struct Disclosure {
    expanded: Option<bool>,
    rotate_from: Option<(Instant, f32)>,
}

impl Disclosure {
    pub(super) fn update(&mut self, expanded: bool, duration: Duration) -> Option<f32> {
        let now = Instant::now();
        if let Some(previous) = self.expanded.replace(expanded) {
            if previous != expanded {
                let end = if previous { 1. } else { 0. };
                let current = self.rotate_from.map_or(end, |(start, from)| {
                    let phase =
                        (now.duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.);
                    from + (end - from) * ease_in_out(phase)
                });
                self.rotate_from = Some((now, current));
            }
        }
        self.rotate_from
            .filter(|(start, _)| now.duration_since(*start) < duration)
            .map(|(_, angle)| angle)
    }
}

pub(super) fn presentation(
    key: String,
    len: usize,
    expanded: bool,
    streaming: bool,
    w: &mut Window,
    cx: &mut App,
) -> (ScrollHandle, Option<f32>) {
    let view = w.use_keyed_state(SharedString::from(key), cx, |_, _| View::default());
    let (scroll, angle, start) = view.update(cx, |v, _| {
        let follow = (streaming && expanded).then_some(len);
        if v.follow != follow && follow.is_some() {
            v.scroll.scroll_to_bottom();
        }
        v.follow = follow;
        let start = streaming && !v.timer;
        if start {
            v.timer = true;
        }
        (
            v.scroll.clone(),
            v.disclosure.update(expanded, ROTATION_TIME),
            start,
        )
    });
    if start {
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        let view = view.downgrade();
        let window = w.window_handle();
        cx.spawn(async move |cx| {
            timer.await;
            let _ = window.update(cx, |_, w, cx| {
                let _ = view.update(cx, |v, _| v.timer = false);
                w.refresh();
            });
        })
        .detach();
    }
    (scroll, angle)
}
