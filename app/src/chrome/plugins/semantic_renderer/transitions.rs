//! Eased changes to primitive paint values. One frame request per surface.
//! Never retain plugin props, callbacks, images or trees between frames.
use super::*;
use std::{sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sample {
    Color(u32),
    Opacity(f32),
    Offset(f32, f32),
    Width(f32, bool),
    Shadow([f32; 4], u32),
}

// Interpolate premultiplied sRGB so transparent black doesn't darken an edge.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let left = (a & 255) as f32 * (1. - t);
    let right = (b & 255) as f32 * t;
    let alpha = left + right;
    if alpha <= 0. {
        return 0;
    }
    let mut out = alpha.round() as u32;
    for shift in [8, 16, 24] {
        let channel = |n: u32| ((n >> shift) & 255u32) as f32;
        out |= (((channel(a) * left + channel(b) * right) / alpha).round() as u32) << shift;
    }
    out
}

impl Sample {
    fn read(name: &str, p: &Value) -> Option<Self> {
        let l = &p["layout"];
        Some(match name {
            "background" => Self::Color(l["backgroundRgba"].as_u64().unwrap_or(0) as u32),
            "border" => Self::Color(l["borderRgba"].as_u64()? as u32),
            "color" => Self::Color(p["colorRgba"].as_u64()? as u32),
            "opacity" => Self::Opacity(number(l, "opacity", 1.)),
            "offset" if l["absolute"] != true => {
                Self::Offset(number(l, "left", 0.), number(l, "top", 0.))
            }
            "width" => match l["width"].as_f64() {
                Some(px) => Self::Width(px as f32, false),
                None => Self::Width(l["width"].as_str()?.strip_suffix('%')?.parse().ok()?, true),
            },
            "shadow" => {
                let s = &l["shadow"];
                Self::Shadow(
                    ["x", "y", "blur", "spread"].map(|key| number(s, key, 0.)),
                    s["colorRgba"].as_u64().unwrap_or(0) as u32,
                )
            }
            _ => return None,
        })
    }

    fn interpolate(self, end: Self, t: f32) -> Option<Self> {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        use Sample::*;
        Some(match (self, end) {
            (Color(a), Color(b)) => Color(mix(a, b, t)),
            (Opacity(a), Opacity(b)) => Opacity(lerp(a, b)),
            (Offset(x, y), Offset(u, v)) => Offset(lerp(x, u), lerp(y, v)),
            (Width(a, unit), Width(b, other)) if unit == other => Width(lerp(a, b), unit),
            (Shadow(a, c), Shadow(b, d)) => {
                Shadow(std::array::from_fn(|i| lerp(a[i], b[i])), mix(c, d, t))
            }
            _ => return None,
        })
    }

    fn paint(self, name: &str, p: &mut Value) {
        if let Self::Color(v) = self {
            match name {
                "background" => p["layout"]["backgroundRgba"] = json!(v),
                "border" => p["layout"]["borderRgba"] = json!(v),
                _ => p["colorRgba"] = json!(v),
            }
            return;
        }
        let l = &mut p["layout"];
        match self {
            Self::Opacity(v) => l["opacity"] = json!(v),
            Self::Offset(x, y) => {
                l["left"] = json!(x);
                l["top"] = json!(y);
            }
            Self::Width(v, true) => l["width"] = json!(format!("{v}%")),
            Self::Width(v, false) => l["width"] = json!(v),
            Self::Shadow([x, y, blur, spread], color) => {
                l["shadow"] = json!({"x":x,"y":y,"blur":blur,"spread":spread,"colorRgba":color})
            }
            Self::Color(_) => unreachable!(),
        }
    }
}

struct Track {
    name: &'static str,
    target: Sample,
    motion: Option<Motion>,
}

struct Motion {
    from: Sample,
    start: Instant,
    duration: f32,
    reverse: Sample,
    factor: f32,
}

impl Track {
    fn step(&mut self, target: Sample, duration: f32, now: Instant) -> Option<Sample> {
        let mut current = self.target;
        let mut factor = 1.;
        if let Some(m) = &self.motion {
            let elapsed = now.saturating_duration_since(m.start).as_secs_f32();
            if elapsed >= m.duration {
                self.motion = None;
            } else {
                let t = gpui_kit::base::animation::cubic_bezier(0.25, 0.1, 0.25, 1.)(
                    elapsed / m.duration,
                );
                current = m.from.interpolate(self.target, t)?;
                if target == m.reverse {
                    factor = (1. - m.factor + m.factor * t).clamp(0., 1.);
                }
            }
        }
        if self.target != target {
            let reverse = self.target;
            self.target = target;
            self.motion =
                (current != target && factor > 0. && current.interpolate(target, 0.).is_some())
                    .then_some(Motion {
                        from: current,
                        start: now,
                        duration: duration * factor,
                        reverse,
                        factor,
                    });
        }
        self.motion.as_ref().map(|_| current)
    }
}

#[derive(Default)]
pub(super) struct Timeline {
    items: HashMap<Arc<str>, Vec<Track>>,
    now: Option<Instant>,
    active: bool,
}

impl Timeline {
    pub(super) fn begin(&mut self, now: Instant, reduced: bool) {
        self.now = (!reduced).then_some(now);
        self.active = false;
    }

    pub(super) fn frame(&mut self, id: &Arc<str>, p: &Value) -> Option<Value> {
        let now = self.now?;
        let timing = p["layout"]["easeMs"].as_object()?;
        let tracks = self.items.entry(id.clone()).or_default();
        tracks.retain(|track| {
            timing.contains_key(track.name) && Sample::read(track.name, p).is_some()
        });
        let mut output = None;
        for name in [
            "background",
            "border",
            "color",
            "width",
            "opacity",
            "offset",
            "shadow",
        ] {
            let Some(ms) = timing.get(name).and_then(Value::as_f64) else {
                continue;
            };
            let Some(target) = Sample::read(name, p) else {
                continue;
            };
            if let Some(track) = tracks.iter_mut().find(|track| track.name == name) {
                if let Some(sample) = track.step(target, ms as f32 / 1000., now) {
                    sample.paint(name, output.get_or_insert_with(|| p.clone()));
                    self.active = true;
                }
            } else {
                tracks.push(Track {
                    name,
                    target,
                    motion: None,
                });
            }
        }
        output
    }
    pub(super) fn finish(&mut self, tree: &SemanticView) -> bool {
        if self.now.is_none() {
            self.items.clear();
        } else {
            self.items.retain(|id, tracks| {
                !tracks.is_empty()
                    && tree
                        .node(id)
                        .is_some_and(|n| n.props["layout"]["easeMs"].is_object())
            });
        }
        if self.items.capacity() > 64.max(self.items.len() * 4) {
            self.items.shrink_to_fit();
        }
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;
    use std::time::Duration;

    #[test]
    fn opening_and_interrupted_hover_follow_css_ease() {
        let mut timeline = Timeline::default();
        let id = Arc::from("item");
        let mut p = json!({"layout":{"easeMs":{"background":120,"width":180,"opacity":120,
            "offset":120,"border":120,"color":120,"shadow":120},"width":"0%","borderRgba":0},"colorRgba":255});
        let now = Instant::now();
        timeline.begin(now, false);
        assert!(timeline.frame(&id, &p).is_none());
        let original = p.clone();
        p["layout"]["backgroundRgba"] = json!(0xff0000ffu32);
        p["layout"]["borderRgba"] = json!(0xffu32);
        p["layout"]["opacity"] = json!(0.);
        p["layout"]["width"] = json!("100%");
        p["layout"]["left"] = json!(2.);
        p["layout"]["shadow"] = json!({"x":0,"y":0,"blur":0,"spread":4,"colorRgba":255});
        p["colorRgba"] = json!(0xffffffffu32);
        assert_eq!(timeline.frame(&id, &p).unwrap()["layout"]["width"], "0%");
        timeline.begin(now + Duration::from_millis(60), false);
        let mid = timeline.frame(&id, &p).unwrap();
        let l = &mid["layout"];
        assert_eq!(l["backgroundRgba"], 0xff0000cdu32);
        assert_eq!(l["borderRgba"], 205);
        assert_eq!(mid["colorRgba"], 0xcdcdcdffu32);
        assert!((number(l, "opacity", 1.) - 0.1976).abs() < 0.001);
        assert!((number(l, "left", 0.) - 1.6048).abs() < 0.001);
        assert!((number(&l["shadow"], "spread", 0.) - 3.2096).abs() < 0.001);
        let width = string(l, "width")
            .trim_end_matches('%')
            .parse::<f32>()
            .unwrap();
        assert!((width - 57.586).abs() < 0.02);
        let reversed = timeline.frame(&id, &original).unwrap();
        assert_eq!(mid["layout"], reversed["layout"]);
        timeline.begin(now + Duration::from_millis(170), false);
        assert!(timeline.frame(&id, &original).is_none());
        assert!(!timeline.active);
    }

    #[test]
    fn meter_never_interpolates_pixels_as_percent_and_leaves_no_frame_on_close() {
        let now = Instant::now();
        let tree = SemanticView::new("test".into());
        let mut timeline = Timeline::default();
        for i in 0..100 {
            let id = Arc::from(format!("reading{i}"));
            let mut p = json!({"layout":{"easeMs":{"width":150},"width":50}});
            timeline.begin(now, false);
            assert!(timeline.frame(&id, &p).is_none());
            p["layout"]["width"] = json!("33.333%");
            assert!(timeline.frame(&id, &p).is_none());
            p["layout"]["width"] = json!("66.667%");
            assert!(timeline.frame(&id, &p).is_some());
            timeline.begin(now, i % 2 == 0);
            assert!(!timeline.finish(&tree));
            assert!(timeline.items.is_empty());
        }
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::{prelude::v1::test, time::Duration};

    struct Probe(&'static str);
    impl Render for Probe {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut tree = SemanticView::new("meter".into());
            let message = json!({"kind":"host-ui.v2.update","instanceId":"meter","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":{
              "id":"line","kind":"Stack","props":{"direction":"col","layout":{"width":300,"height":40}},
              "children":[{"id":"indicator","kind":"Button","props":{"variant":"plain","title":"meter",
                 "layout":{"easeMs":{"width":180},"width":self.0,"height":20,"backgroundRgba":255}}}]
            }}]});
            tree.apply(&serde_json::to_vec(&message).unwrap(), Instant::now(), 0)
                .unwrap();
            div().size_full().child(super::super::render(
                "meter",
                &tree,
                &UiTokens::light_snow(),
                w,
                cx,
            ))
        }
    }
    #[test]
    fn native_meter_interpolates_actual_bounds_and_honors_reduced_motion() {
        let mut app = TestAppContext::single();
        app.update(gpui_kit::init);
        let (view, ui) = app.add_window_view(|_, _| Probe("33.333%"));
        let mut draw = |reading, elapsed, reduce| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(elapsed));
            ui.update(|w, cx| {
                cx.set_reduce_motion(reduce);
                view.update(cx, |v, cx| {
                    v.0 = reading;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            ui.debug_bounds("plugin-button-meter")
                .unwrap()
                .size
                .width
                .as_f32()
        };
        for (reading, elapsed, reduce, expected) in [
            ("33.333%", 0, false, 100.),
            ("100%", 0, false, 100.),
            ("100%", 90, false, 260.48),
            ("100%", 90, false, 300.),
            ("50%", 0, true, 150.),
            ("25%", 0, false, 75.),
        ] {
            let width = draw(reading, elapsed, reduce);
            assert!(
                (width - expected).abs() < 1.,
                "{reading}: {width} vs {expected}"
            );
        }
    }
}
