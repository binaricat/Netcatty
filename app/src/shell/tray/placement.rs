//! Original trayPanelBounds.cjs in logical screen coordinates (top-left origin).
use gpui_kit::{Bounds, Pixels, point, px, size};

pub(super) fn place(anchor: Bounds<Pixels>, work_area: Bounds<Pixels>) -> Bounds<Pixels> {
    let width = px(360.).min(work_area.size.width);
    let height = px(520.).min(work_area.size.height);
    let left = (anchor.center().x - width / 2.).clamp(work_area.left(), work_area.right() - width);
    let below = anchor.bottom() + px(6.);
    let above = anchor.top() - height - px(6.);
    let top = if below + height <= work_area.bottom() {
        below
    } else if above >= work_area.top() {
        above
    } else {
        below.clamp(work_area.top(), work_area.bottom() - height)
    };
    // JavaScript Math.round rounds negative ties towards positive infinity.
    let round = |p: Pixels| px((f32::from(p) + 0.5).floor());
    Bounds::new(
        point(
            round(left),
            round(top.clamp(work_area.top(), work_area.bottom() - height)),
        ),
        size(width, height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }
    #[::core::prelude::v1::test]
    fn popup_stays_inside_each_work_area() {
        let area = rect(-1440., 30., 1440., 870.);
        assert_eq!(
            place(rect(-250., 4., 23., 23.), area),
            rect(-418., 33., 360., 520.)
        );
        assert_eq!(
            place(rect(-24., 900., 20., 23.), area),
            rect(-360., 374., 360., 520.)
        );
        assert_eq!(
            place(rect(-2600., -120., 20., 20.), area),
            rect(-1440., 30., 360., 520.)
        );
        let small = rect(20., 20., 240., 320.);
        assert_eq!(place(rect(30., 5., 16., 16.), small), small);
    }
}
