use gpui_kit::{point, px, size, Bounds, Pixels};

pub(super) fn popup_frame(
    source: Bounds<Pixels>,
    work: Bounds<Pixels>,
    avoid: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let preferred = size(
        px(920.).min(work.size.width),
        px(580.).min(work.size.height),
    );
    let finish = |x: Pixels, y: Pixels, width: Pixels, height: Pixels| {
        Bounds::new(
            point(
                x.clamp(work.left(), work.right() - width).round(),
                y.clamp(work.top(), work.bottom() - height).round(),
            ),
            size(width.round(), height.round()),
        )
    };
    let centered = |region: Bounds<Pixels>, width: Pixels, height: Pixels| {
        finish(
            region.left() + (region.size.width - width) / 2.,
            region.top() + (region.size.height - height) / 2.,
            width,
            height,
        )
    };
    let fallback = centered(source, preferred.width, preferred.height);
    let Some(panel) = avoid.filter(|p| p.size.width > px(0.) && p.size.height > px(0.)) else {
        return fallback;
    };
    let rect = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| Bounds::new(point(x, y), size(w, h));
    let slots = [
        rect(
            source.left(),
            source.top(),
            panel.left() - source.left(),
            source.size.height,
        ),
        rect(
            panel.right(),
            source.top(),
            source.right() - panel.right(),
            source.size.height,
        ),
        rect(
            source.left(),
            source.top(),
            source.size.width,
            panel.top() - source.top(),
        ),
        rect(
            source.left(),
            panel.bottom(),
            source.size.width,
            source.bottom() - panel.bottom(),
        ),
    ];
    let mut best = None;
    let mut best_area = 0.;
    for candidate in slots {
        let region = candidate.intersect(&work);
        let width = region.right().floor() - region.left().ceil();
        let height = region.bottom().floor() - region.top().ceil();
        let area = f32::from(width) * f32::from(height);
        if width >= px(480.) && height >= px(320.) && area > best_area {
            best = Some(rect(
                region.left().ceil(),
                region.top().ceil(),
                width,
                height,
            ));
            best_area = area;
        }
    }
    let Some(slot) = best else {
        return fallback;
    };
    let width = preferred.width.min(slot.size.width);
    let height = preferred.height.min(slot.size.height);
    let frame = centered(slot, width, height);
    if !frame.intersects(&panel) {
        return frame;
    }
    let pinned = finish(slot.left(), slot.top(), width, height);
    if pinned.intersects(&panel) {
        fallback
    } else {
        pinned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }
    #[::core::prelude::v1::test]
    fn right_left_bottom_and_small_monitor_popup_frame_match_original() {
        let source = rect(0., 0., 1440., 900.);
        assert_eq!(
            popup_frame(source, source, Some(rect(1000., 40., 440., 860.))),
            rect(40., 160., 920., 580.)
        );
        assert_eq!(
            popup_frame(source, source, Some(rect(0., 40., 440., 860.))),
            rect(480., 160., 920., 580.)
        );
        assert_eq!(
            popup_frame(source, source, Some(rect(0., 600., 1440., 300.))),
            rect(260., 10., 920., 580.)
        );
        let screen = rect(-800., 20., 800., 580.);
        assert_eq!(
            popup_frame(screen, screen, Some(rect(-500., 20., 300., 580.))),
            screen
        );
    }
}
