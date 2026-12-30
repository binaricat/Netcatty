use super::*;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(180);

#[derive(Clone, Debug, Default)]
pub(crate) struct GridMotion(Rc<RefCell<Option<Layout>>>);

#[derive(Debug)]
struct Layout {
    started: Instant,
    cols: usize,
    stride: Point<Pixels>,
    slots: BTreeMap<String, usize>,
}

impl GridMotion {
    pub(super) fn start(&self, items: &[PfRuleSnapshot], cols: usize, size: Size<Pixels>) {
        self.0.replace(Some(Layout {
            started: Instant::now(),
            cols,
            stride: point(size.width + px(12.), size.height + px(12.)),
            slots: items
                .iter()
                .enumerate()
                .map(|(i, item)| (item.id.clone(), i))
                .collect(),
        }));
    }

    pub(super) fn sample(
        &self,
        cols: usize,
        window: &mut Window,
        cx: &App,
    ) -> impl Fn(&str, usize) -> Point<Pixels> + '_ {
        let mut layout = self.0.borrow_mut();
        let mut remaining = 0.;
        if let Some(prev) = layout.as_ref() {
            let elapsed = prev.started.elapsed();
            if elapsed >= DURATION || cols != prev.cols || cx.reduce_motion() {
                layout.take();
            } else {
                let ease = gpui_kit::base::animation::cubic_bezier(0.2, 0., 0., 1.);
                remaining = 1. - ease(elapsed.as_secs_f32() / DURATION.as_secs_f32());
                window.request_animation_frame();
            }
        }
        move |id, index| {
            let Some(prev) = layout.as_ref() else {
                return Point::default();
            };
            let Some(&old) = prev.slots.get(id) else {
                return Point::default();
            };
            point(
                prev.stride.x * ((old % cols) as f32 - (index % cols) as f32) * remaining,
                prev.stride.y * ((old / cols) as f32 - (index / cols) as f32) * remaining,
            )
        }
    }
}
