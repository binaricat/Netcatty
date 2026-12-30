//! Ordered local paths. Only the current frame owns the paint data.
//! Coordinates, colors and budgets are validated before the tree is committed.
use super::*;

enum Brush {
    Stroke,
    Fill,
    Dots,
}

struct Command {
    brush: Brush,
    color: Rgba,
    end_color: Option<Rgba>,
    dash: Option<[Pixels; 2]>,
    size: Pixels,
    points: Vec<Point<Pixels>>,
}

impl Command {
    fn parse(v: &Value) -> Option<Self> {
        let brush = match v["kind"].as_str()? {
            "stroke" => Brush::Stroke,
            "fill" => Brush::Fill,
            "dots" => Brush::Dots,
            _ => return None,
        };
        let points = v["points"]
            .as_array()?
            .chunks_exact(2)
            .map(|xy| {
                Some(point(
                    px(xy[0].as_f64()? as f32),
                    px(xy[1].as_f64()? as f32),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            brush,
            color: rgba(u32::try_from(v["colorRgba"].as_u64()?).ok()?),
            end_color: v
                .get("endColorRgba")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .map(rgba),
            dash: if let Some(d) = v.get("dash") {
                Some([px(d[0].as_f64()? as f32), px(d[1].as_f64()? as f32)])
            } else {
                None
            },
            size: px(v["size"].as_f64().unwrap_or(1.) as f32),
            points,
        })
    }

    fn paint(&self, origin: Point<Pixels>, w: &mut Window) {
        let mut path = match self.brush {
            Brush::Dots => {
                let r = self.size;
                let clip = w.content_mask().bounds;
                for &p in &self.points {
                    let bounds = Bounds::new(origin + p - point(r, r), size(r * 2., r * 2.));
                    if bounds.intersects(&clip) {
                        w.paint_quad(fill(bounds, self.color).corner_radii(r));
                    }
                }
                return;
            }
            Brush::Fill => PathBuilder::fill(),
            Brush::Stroke => PathBuilder::stroke(self.size),
        };
        if let Some(pattern) = self.dash {
            path = path.dash_array(&pattern);
        }
        let Some((&first, rest)) = self.points.split_first() else {
            return;
        };
        path.move_to(origin + first);
        for &p in rest {
            path.line_to(origin + p);
        }
        if matches!(self.brush, Brush::Fill) {
            path.close();
        }
        if let Ok(path) = path.build() {
            if let Some(end) = self.end_color {
                let ink = linear_gradient(
                    180.,
                    linear_color_stop(self.color, 0.),
                    linear_color_stop(end, 1.),
                );
                w.paint_path(path, ink);
            } else {
                w.paint_path(path, self.color);
            }
        }
    }
}

pub(super) fn paint(el: Div, layout: &Value) -> Div {
    let Some(raw) = layout["drawing"].as_array() else {
        return el;
    };
    let commands: Vec<_> = raw.iter().filter_map(Command::parse).collect();
    #[cfg(test)]
    let el = el.debug_selector(|| "plugin-drawing".to_string());
    el.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                if !bounds.intersects(&w.content_mask().bounds) {
                    return;
                }
                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                    for command in &commands {
                        command.paint(bounds.origin, w);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}
