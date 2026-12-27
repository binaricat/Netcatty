//! Equal tracks that reflow within their own container. Width stays local
//! to this mounted grid, including when the plugin has multiple split panes.
use super::*;

// Auto-fit collapses only empty tracks. A full row occupies every available
// track, even when there are fewer siblings than columns. Out-of-flow
// overlays have no effect on occupancy.
pub(super) fn occupied<'a>(layouts: impl Iterator<Item = &'a Value>) -> usize {
    let mut items = 0;
    for layout in layouts {
        if layout["absolute"] == true {
            continue;
        }
        if layout["spanAllColumns"] == true {
            return 64;
        }
        items += 1;
    }
    items
}

fn count(width: f32, min: f32, gap: f32, items: usize, collapse: bool) -> u16 {
    let available = ((width + gap) / (min + gap)).floor().clamp(1., 64.) as u16;
    if collapse {
        available.min(items.clamp(1, 64) as u16)
    } else {
        available
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn responsive(
    grid: Div,
    props: &Value,
    key: SharedString,
    gap: Pixels,
    items: usize,
    geometry: Rc<Geometry>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let min = number(props, "minColumnWidth", 1.).max(1.);
    let collapse = props["collapseEmpty"] == true;
    let layout = &props["layout"];
    let padding = number(layout, "px", number(layout, "p", 0.));
    let edges = number(layout, "pl", padding) + number(layout, "pr", padding);
    let width = window.use_keyed_state(
        SharedString::from(format!("{key}:grid-width")),
        cx,
        |_, _| Cell::new(0.0_f32),
    );
    let columns = |w| count(w, min, gap.as_f32(), items, collapse);
    let current = columns(width.read(cx).get());
    let row_gap = px(number(props, "rowGap", gap.as_f32()));
    grid.grid()
        .grid_cols(current)
        .gap_x(gap)
        .gap_y(row_gap)
        .child(
            canvas(
                move |bounds, window, cx| {
                    let w = (bounds.size.width.as_f32() - edges).max(0.);
                    let old = width.read(cx).replace(w);
                    if old != w && count(w, min, gap.as_f32(), items, collapse) != current {
                        geometry.request_frame(window);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::{count, occupied};
    use serde_json::json;

    #[test]
    fn only_in_flow_spans_keep_all_auto_fit_columns() {
        let item = json!({});
        let banner = json!({"spanAllColumns": true});
        let overlay = json!({"absolute": true, "spanAllColumns": true});
        let cols = |layouts: [&serde_json::Value; 3]| {
            count(760., 184., 8., occupied(layouts.into_iter()), true)
        };
        assert_eq!(cols([&item, &banner, &item]), 4);
        assert_eq!(cols([&item, &item, &item]), 3);
        assert_eq!(cols([&item, &overlay, &item]), 2);
    }

    #[test]
    fn responsive_plugin_grid_tracks_exact_gap_boundaries_and_empty_slots() {
        assert_eq!(count(0., 220., 8., 0, true), 1);
        assert_eq!(count(447.5, 220., 8., 3, false), 1);
        assert_eq!(count(448., 220., 8., 3, false), 2);
        assert_eq!(count(680., 220., 8., 1, false), 3);
        assert_eq!(count(680., 220., 8., 1, true), 1);
        assert_eq!(count(1024., 1., 0., 512, true), 64);
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::prelude::v1::test;

    struct Pane {
        width: f32,
        collapse: bool,
    }

    impl Render for Pane {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let props = json!({
                "minColumnWidth": 220,
                "rowGap": 5,
                "collapseEmpty": self.collapse,
                "layout": { "pl": 6, "pr": 6 },
            });
            let grid = div().relative().w(px(self.width)).px(px(6.));
            div().size_full().child(
                responsive(
                    grid,
                    &props,
                    "probe".into(),
                    px(8.),
                    2,
                    Default::default(),
                    window,
                    cx,
                )
                .child(div().h(px(32.)).debug_selector(|| "first".into()))
                .child(div().h(px(32.)).debug_selector(|| "second".into())),
            )
        }
    }

    #[test]
    fn plugin_grid_reflows_to_the_pane_not_the_window() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (page, ui) = app.add_window_view(|_, _| Pane {
            width: 460.,
            collapse: false,
        });
        for (width, collapse, cols) in [
            (460., false, 2.),
            (459., false, 1.),
            (688., false, 3.),
            (688., true, 2.),
            (460., true, 2.),
        ] {
            ui.update(|_, cx| {
                page.update(cx, |p, cx| {
                    p.width = width;
                    p.collapse = collapse;
                    cx.notify();
                })
            });
            for _ in 0..3 {
                ui.run_until_parked();
                ui.update(|w, cx| w.render_frame(cx));
            }
            let a = ui.debug_bounds("first").unwrap();
            let b = ui.debug_bounds("second").unwrap();
            assert_eq!(a.top() == b.top(), cols > 1., "{width}: {a:?}, {b:?}");
            if cols == 1. {
                assert_eq!(b.top() - a.bottom(), px(5.));
            } else {
                assert_eq!(b.left() - a.right(), px(8.));
            }
            let cell = (width - 12. - (cols - 1.) * 8.) / cols;
            assert!(
                (a.size.width.as_f32() - cell).abs() <= 1.,
                "{width}: {a:?}, expected {cell}"
            );
        }
    }
}
