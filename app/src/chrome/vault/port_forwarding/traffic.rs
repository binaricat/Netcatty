//! Port-forwarding diagrams. Coordinates use the original 300 × 170 viewBox.
use super::*;
use gpui_kit::{LineCap, PathStyle};
use gpui_kit::{ObjectFit, PathBuilder, canvas, img, point};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    App,
    Server,
    Target,
    Firewall,
}
#[derive(Clone, Copy)]
enum Line {
    Blocked,
    Flow,
    Reverse,
}
type Segment = (f32, f32, f32, f32, Line);
const LOCAL: &[Segment] = &[
    (78., 44., 122., 44., Line::Blocked),
    (76., 64., 126., 110., Line::Flow),
    (174., 112., 242., 28., Line::Flow),
    (178., 120., 242., 68., Line::Flow),
];
const REMOTE: &[Segment] = &[
    (70., 40., 122., 40., Line::Blocked),
    (68., 58., 124., 128., Line::Flow),
    (250., 58., 176., 128., Line::Reverse),
];
const DYNAMIC: &[Segment] = &[
    (78., 44., 122., 44., Line::Blocked),
    (76., 64., 126., 110., Line::Flow),
    (174., 112., 246., 26., Line::Flow),
    (178., 120., 246., 58., Line::Flow),
    (178., 128., 246., 90., Line::Flow),
    (174., 128., 234., 130., Line::Flow),
];

fn lines(kind: ForwardRuleType) -> &'static [Segment] {
    match kind {
        ForwardRuleType::Local => LOCAL,
        ForwardRuleType::Remote => REMOTE,
        ForwardRuleType::Dynamic => DYNAMIC,
    }
}
fn stroke(
    window: &mut Window,
    b: Bounds<Pixels>,
    line: Segment,
    from: f32,
    to: f32,
    width: f32,
    color: Hsla,
    cap: LineCap,
) {
    let (x1, y1, x2, y2, _) = line;
    let pos = |t: f32| {
        point(
            b.origin.x + b.size.width * ((x1 + (x2 - x1) * t) / 300.),
            b.origin.y + b.size.height * ((y1 + (y2 - y1) * t) / 170.),
        )
    };
    let mut path = PathBuilder::stroke(px(width));
    if let PathStyle::Stroke(options) = &mut path.style {
        options.line_cap = cap;
    }
    path.move_to(pos(from));
    path.line_to(pos(to));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
fn dashes(
    window: &mut Window,
    b: Bounds<Pixels>,
    line: Segment,
    dash: f32,
    gap: f32,
    phase: f32,
    width: f32,
    color: Hsla,
) {
    let len = (line.2 - line.0).hypot(line.3 - line.1);
    let mut start = -phase.rem_euclid(dash + gap);
    while start < len {
        let stop = (start + dash).min(len);
        if stop > 0. {
            stroke(
                window,
                b,
                line,
                start.max(0.) / len,
                stop / len,
                width,
                color,
                if width == 3. {
                    LineCap::Round
                } else {
                    LineCap::Butt
                },
            );
        }
        start += dash + gap;
    }
}
struct OpacityTransition {
    from: f32,
    to: f32,
    started: Instant,
}

impl OpacityTransition {
    const DURATION: Duration = Duration::from_millis(300);

    fn sample(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.started).as_secs_f32()
            / Self::DURATION.as_secs_f32();
        if self.from == self.to || t >= 1.0 {
            return self.to;
        }
        let ease = gpui_kit::base::animation::cubic_bezier(0.4, 0., 0.2, 1.);
        self.from + (self.to - self.from) * ease(t)
    }

    fn select(&mut self, opacity: f32, now: Instant) -> f32 {
        let current = self.sample(now);
        if self.to != opacity {
            self.from = current;
            self.to = opacity;
            self.started = now;
        }
        current
    }
}

#[derive(IntoElement)]
struct HighlightNode {
    name: &'static str,
    opacity: f32,
    node: Div,
}
impl RenderOnce for HighlightNode {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let state = window.use_keyed_state(
            SharedString::from(format!("pf-highlight-{}", self.name)),
            cx,
            |_, _| OpacityTransition {
                from: self.opacity,
                to: self.opacity,
                started: now,
            },
        );
        let opacity = if cx.reduce_motion() {
            self.opacity
        } else {
            state.update(cx, |s, _| s.select(self.opacity, now))
        };
        if (opacity - self.opacity).abs() > f32::EPSILON {
            window.request_animation_frame();
        }
        self.node.opacity(opacity)
    }
}

fn art(path: &'static str, size: f32) -> AnyElement {
    img(path)
        .size(px(size))
        .object_fit(ObjectFit::Contain)
        .into_any_element()
}

pub(super) fn render(kind: ForwardRuleType, highlight: Option<Role>, ui: &UiTokens) -> AnyElement {
    let primary = ui.primary;
    let danger = ui.destructive;
    let border = ui.border;
    let id = kind.short_label();
    let place = |role: Role, name: &'static str, content: AnyElement| {
        let node = div()
            .debug_selector(move || format!("pf-diagram-{name}"))
            .absolute();
        let node = match (role, kind, name) {
            (Role::Firewall, _, _) => node.left(relative(0.5)).ml(px(-28.)).top(px(16.)),
            (Role::App, ForwardRuleType::Remote, _) => {
                node.left(relative(0.5)).ml(px(-24.)).bottom(px(16.))
            }
            (Role::App, _, _) | (Role::Server, ForwardRuleType::Remote, _) => {
                node.left(px(24.)).top(px(20.))
            }
            (Role::Server, _, _) => node.left(relative(0.5)).ml(px(-20.)).bottom(px(16.)),
            (Role::Target, ForwardRuleType::Remote, _) => node.right(px(24.)).top(px(20.)),
            (Role::Target, _, "cloud") => node.right(px(32.)).bottom(px(24.)),
            (Role::Target, _, _) => node.right(px(16.)).top(px(8.)),
        };
        HighlightNode {
            name,
            opacity: if highlight.is_some_and(|h| h != role) {
                0.30
            } else {
                1.0
            },
            node: node.child(content),
        }
    };
    let logo = crate::chrome::app_logo(48., 9., primary).into_any_element();
    let mut body = div()
        .relative()
        .w(px(300.))
        .max_w_full()
        .aspect_ratio(300. / 170.)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    static START: OnceLock<Instant> = OnceLock::new();
                    let phase = if cx.reduce_motion() {
                        0.
                    } else {
                        START.get_or_init(Instant::now).elapsed().as_secs_f32() % 0.6 / 0.6 * 24.
                    };
                    for &line in lines(kind) {
                        match line.4 {
                            Line::Blocked => {
                                stroke(window, bounds, line, 0., 1., 2.5, danger, LineCap::Butt)
                            }
                            flow => {
                                dashes(window, bounds, line, 6., 4., 0., 2., border);
                                let offset = if matches!(flow, Line::Reverse) {
                                    phase
                                } else {
                                    24. - phase
                                };
                                dashes(window, bounds, line, 12., 12., offset, 3., primary);
                            }
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .with_animation(
                "pf-flow-motion",
                Animation::new(Duration::from_millis(600)).repeat(),
                |el, _| el,
            ),
        );
    body = body.child(place(
        Role::Firewall,
        "firewall",
        art("port-forward/firewall.svg", 56.),
    ));
    match kind {
        ForwardRuleType::Remote => {
            body = body
                .child(place(Role::App, "app", logo))
                .child(place(
                    Role::Server,
                    "ssh-server",
                    art("port-forward/server.svg", 40.),
                ))
                .child(place(
                    Role::Target,
                    "target",
                    art("port-forward/server.svg", 40.),
                ));
        }
        ForwardRuleType::Local | ForwardRuleType::Dynamic => {
            body = body.child(place(Role::App, "app", logo)).child(place(
                Role::Server,
                "ssh-server",
                art("port-forward/server.svg", 40.),
            ));
            let dynamic = kind == ForwardRuleType::Dynamic;
            let targets = if dynamic {
                ("port-forward/cloud.svg", 28., 3, 4.)
            } else {
                ("port-forward/server.svg", 32., 2, 8.)
            };
            let group = div()
                .p(px(8.))
                .border_2()
                .border_color(danger.alpha(0.6))
                .rounded(px(8.))
                .flex()
                .flex_col()
                .gap(px(targets.3))
                .children((0..targets.2).map(|_| art(targets.0, targets.1)))
                .into_any_element();
            body = body.child(place(Role::Target, "target", group));
            if dynamic {
                body = body.child(place(
                    Role::Target,
                    "cloud",
                    art("port-forward/cloud.svg", 32.),
                ));
            }
        }
    }
    div()
        .debug_selector(move || format!("pf-traffic-diagram-{id}"))
        .relative()
        .w_full()
        .h(px(192.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(12.))
        .bg(ui.secondary.alpha(0.60))
        .border_1()
        .border_color(border.alpha(0.50))
        .child(body)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn wizard_role_fades_for_three_hundred_milliseconds_and_can_reverse_midway() {
        let start = Instant::now();
        let mut fade = OpacityTransition { from: 1., to: 1., started: start };
        assert_eq!(fade.select(0.30, start), 1.);
        let midway = start + Duration::from_millis(150);
        let mid = fade.sample(midway);
        assert!(mid > 0.30 && mid < 1.);
        assert_eq!(fade.sample(start + Duration::from_millis(300)), 0.30);
        assert_eq!(fade.select(1., midway), mid);
        assert!(fade.sample(midway + Duration::from_millis(150)) > mid);
        assert_eq!(fade.sample(midway + Duration::from_millis(300)), 1.);
    }
}
