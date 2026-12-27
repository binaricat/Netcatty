use super::*;
use gpui_kit::base::{Progress, Transition, transition};

#[derive(IntoElement)]
pub(super) struct ContextRing {
    pub(super) id: ElementId,
    pub(super) used: u64,
    pub(super) capacity: u64,
    pub(super) track: Hsla,
}

fn tokens(n: u64) -> String {
    let decimal = |scale: f64| {
        let value = n as f64 / scale;
        // JS toFixed(1) rounds exact ties above zero, including 1.25 and 1.75.
        if matches!(value.fract(), 0.25 | 0.75) {
            format!("{:.1}", (value * 10.).round() / 10.)
        } else {
            format!("{value:.1}")
        }
    };
    if n >= 1_000_000 {
        format!("{}M", decimal(1_000_000.))
    } else if n >= 100_000 {
        format!("{}K", (n + 500) / 1000)
    } else if n >= 1_000 {
        format!("{}K", decimal(1_000.))
    } else {
        n.to_string()
    }
}

pub(super) fn color(percent: f32) -> Hsla {
    rgb(if percent >= 80. {
        netcatty_ui::tokens::RED_400
    } else if percent >= 50. {
        netcatty_ui::tokens::AMBER_400
    } else {
        netcatty_ui::tokens::EMERALD_400
    })
    .into()
}

impl RenderOnce for ContextRing {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let percent =
            (self.used as f64 / self.capacity.max(1) as f64 * 100.).clamp(0., 100.) as f32;
        let usage = format!("{} / {}", tokens(self.used), tokens(self.capacity));
        let label = netcatty_ui::i18n::Messages::current(cx).format(
            "ai.chat.contextUsage",
            &[("usage", &usage)],
        );
        let sweep = transition(
            (self.id.clone(), "sweep"),
            percent,
            Transition::new(Duration::from_millis(300)),
            window,
            cx,
        );
        let ink = color(percent);
        let track = self.track;
        Progress::new(self.id)
            .value(percent.round())
            .accessibility_label(label.clone())
            .size(px(16.))
            .flex_shrink_0()
            .debug_selector(|| "ai-context-usage".into())
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let center = b.center();
                        // The original SVG has radius 10 and stroke width 3.5 in a 28-unit view box.
                        let radius = b.size.width * (10. / 28.);
                        let radii = point(radius, radius);
                        let top = point(center.x, center.y - radius);
                        let bottom = point(center.x, center.y + radius);
                        let stroke = StrokeOptions {
                            line_width: f32::from(b.size.width) * 3.5 / 28.,
                            line_cap: LineCap::Round,
                            ..Default::default()
                        };
                        for (fraction, ink) in [(1., track), (sweep.clamp(0., 100.) / 100., ink)] {
                            if fraction <= 0. {
                                continue;
                            }
                            let mut path =
                                PathBuilder::default().with_style(PathStyle::Stroke(stroke));
                            path.move_to(top);
                            if fraction >= 1. {
                                path.arc_to(radii, px(0.), false, true, bottom);
                                path.arc_to(radii, px(0.), false, true, top);
                            } else {
                                let angle = fraction * std::f32::consts::TAU;
                                let end = point(
                                    center.x + radius * angle.sin(),
                                    center.y - radius * angle.cos(),
                                );
                                path.arc_to(radii, px(0.), fraction > 0.5, true, end);
                            }
                            if let Ok(shape) = path.build() {
                                w.paint_path(shape, ink);
                            }
                        }
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn tooltip_labels_follow_the_original_decimal_and_kilo_thresholds() {
        assert_eq!(
            [
                0, 999, 1_000, 1_250, 99_999, 100_000, 999_500, 1_000_000, 1_250_000
            ]
            .map(tokens),
            [
                "0", "999", "1.0K", "1.3K", "100.0K", "100K", "1000K", "1.0M", "1.3M"
            ]
        );
    }
}
