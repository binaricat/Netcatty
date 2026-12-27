//! Image dialog used by the conversation's attachment buttons.
use super::*;
use gpui_kit::base::A11yDisabledExt as _;
use std::time::Instant;

gpui_kit::actions!(
    netcatty_ai_preview,
    [NextControl, PreviousControl, ClosePreview]
);
const PREVIEW_KEYS: &str = "NetcattyAiImagePreview";
struct PreviewBindings;
impl Global for PreviewBindings {}

#[derive(Clone, Copy)]
struct Transform {
    zoom: f32,
    offset: Point<Pixels>,
}

#[derive(Clone)]
pub(super) struct ImagePreview {
    name: SharedString,
    image: Option<Arc<Image>>,
    width: f32,
    title_width: f32,
    height: f32,
    dimensions: Option<netcatty_chat_ui::ai::AiImageDimensions>,
    zoom: i32,
    offset: Point<Pixels>,
    motion: Option<(Instant, Transform)>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    dragged: bool,
    controls: [FocusHandle; 4],
    return_to: Option<FocusHandle>,
}

impl ImagePreview {
    pub(super) fn new(
        name: SharedString,
        image: Option<Arc<Image>>,
        dimensions: Option<netcatty_chat_ui::ai::AiImageDimensions>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let measure = |size: f32, weight: FontWeight| {
            let mut style = window.text_style();
            style.font_weight = weight;
            window
                .text_system()
                .shape_line(name.clone(), px(size), &[style.to_run(name.len())], None)
                .width
                .as_f32()
        };
        let title_width = measure(14., FontWeight::MEDIUM);
        let width = 16. + measure(16., FontWeight::NORMAL);
        let height = 24.;
        if !cx.has_global::<PreviewBindings>() {
            cx.bind_keys([
                KeyBinding::new("tab", NextControl, Some(PREVIEW_KEYS)),
                KeyBinding::new("shift-tab", PreviousControl, Some(PREVIEW_KEYS)),
                KeyBinding::new("escape", ClosePreview, Some(PREVIEW_KEYS)),
            ]);
            cx.set_global(PreviewBindings);
        }
        let controls = std::array::from_fn(|_| cx.focus_handle());
        let return_to = window.focused(cx);
        let initial = controls[1].clone();
        initial.focus(window, cx);
        window.on_next_frame(move |w, cx| {
            if initial.is_rendered(w) {
                initial.focus(w, cx);
            }
        });
        Self {
            dimensions,
            name,
            image,
            width,
            height,
            title_width,
            zoom: 100,
            offset: Point::default(),
            motion: None,
            drag: None,
            dragged: false,
            controls,
            return_to,
        }
    }

    fn transform(&self, now: Instant) -> (Transform, bool) {
        let target = Transform {
            zoom: self.zoom as f32,
            offset: self.offset,
        };
        let Some((start, from)) = self.motion else {
            return (target, false);
        };
        let progress = now.saturating_duration_since(start).as_secs_f32() / 0.25;
        if progress >= 1. {
            return (target, false);
        }
        let ease = gpui_kit::base::animation::cubic_bezier(0.25, 0.1, 0.25, 1.)(progress);
        (
            Transform {
                zoom: from.zoom + (target.zoom - from.zoom) * ease,
                offset: from.offset + (target.offset - from.offset) * ease,
            },
            true,
        )
    }

    fn set_zoom(&mut self, delta: i32, reset: bool, animate: bool, cx: &App) {
        let now = cx.background_executor().now();
        let from = self.transform(now).0;
        if reset {
            self.zoom = 100;
            self.dragged = false;
            self.offset = Point::default();
        } else {
            self.zoom = (self.zoom + delta).clamp(25, 200);
        }
        self.motion = (animate && !cx.reduce_motion()).then_some((now, from));
    }

    fn finish_drag(&mut self) {
        if self.drag.take().is_some() && self.offset != Point::default() {
            self.dragged = true;
        }
    }
    pub(super) fn focused_control(&self, window: &Window) -> Option<usize> {
        self.controls.iter().position(|f| f.is_focused(window))
    }

    fn move_focus(&self, from: usize, backwards: bool, window: &mut Window, cx: &mut App) {
        let len = self.controls.len();
        let step = if backwards { len - 1 } else { 1 };
        if let Some(next) = (1..=len)
            .map(|n| (from + n * step) % len)
            .find(|i| self.enabled(*i))
        {
            self.controls[next].focus(window, cx);
        }
    }

    fn enabled(&self, i: usize) -> bool {
        match i {
            0 => self.zoom != 100 || self.dragged,
            1 => self.zoom > 25,
            2 => self.zoom < 200,
            _ => true,
        }
    }
}

fn close(rt: &Mutex<LiveAiPanelRuntime>, w: &mut Window, cx: &mut App) {
    let preview = rt.lock().preview.take();
    w.release_pointer();
    if let Some(focus) = preview.and_then(|p| p.return_to) {
        focus.focus(w, cx);
    }
    cx.refresh_windows();
}

fn pan_surface(rt: Arc<Mutex<LiveAiPanelRuntime>>) -> impl IntoElement {
    canvas(
        |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, w, _| {
            let id = hitbox.id;
            let start = rt.clone();
            w.on_mouse_event(move |ev: &MouseDownEvent, phase, w, _| {
                if phase.bubble() && ev.button == MouseButton::Left && id.is_hovered(w) {
                    if let Some(p) = start.lock().preview.as_mut() {
                        p.drag = Some((ev.position, p.offset));
                        w.capture_pointer(id);
                    }
                }
            });
            let dragging = rt.clone();
            w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                if !phase.bubble() {
                    return;
                }
                let mut view = dragging.lock();
                let Some(p) = view.preview.as_mut() else {
                    return;
                };
                if let Some((origin, offset)) = p.drag {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        p.motion = None;
                        p.offset = offset + (ev.position - origin);
                    } else {
                        p.finish_drag();
                        w.release_pointer();
                    }
                    w.refresh();
                    cx.stop_propagation();
                }
            });
            w.on_mouse_event(move |ev: &MouseUpEvent, phase, w, _| {
                if !phase.bubble() || ev.button != MouseButton::Left {
                    return;
                }
                if let Some(p) = rt.lock().preview.as_mut().filter(|p| p.drag.is_some()) {
                    p.finish_drag();
                    w.release_pointer();
                    w.refresh();
                }
            });
        },
    )
    .absolute()
    .size_full()
}

pub(super) fn render(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    window: &Window,
    t: &UiTokens,
    cx: &App,
) -> Option<AnyElement> {
    let state = rt.lock().preview.clone()?;
    let labels = netcatty_ui::i18n::Messages::current(cx);
    let viewport = window.viewport_size();
    // A fixed, left-50% fit-content dialog has half the viewport available
    // for its image, while its unbroken title and toolbar set a minimum.
    let preferred = state
        .dimensions
        .map_or(state.width, |image| image.preferred_width())
        + 2.;
    let width = preferred
        .min(viewport.width.as_f32() * 0.5)
        .max(state.title_width + 187.)
        .min(800.)
        .min(viewport.width.as_f32() * 0.9)
        .max(280.);
    let height = (viewport.height.as_f32() * 0.9).min(700.).max(200.);
    let (transform, animating) = state.transform(cx.background_executor().now());
    if animating {
        window.on_next_frame(|w, _| w.refresh());
    }
    let inner_width = (width - 2.).max(0.);
    let inner_height = (height - 40.).max(0.);
    let (natural_width, natural_height) = if let Some(svg) = state.dimensions {
        svg.fit(inner_width, inner_height)
    } else {
        let fit = (inner_width / state.width)
            .min(inner_height / state.height)
            .min(1.);
        (state.width * fit, state.height * fit)
    };
    let iw = natural_width * transform.zoom / 100.;
    let ih = natural_height * transform.zoom / 100.;
    let button = |i: usize, id: &'static str, name: &'static str, icon: Icon| {
        let rt = rt.clone();
        let enabled = state.enabled(i);
        let button = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Button)
            .aria_label(labels.text(name))
            .track_focus(&state.controls[i])
            .when(enabled, |el| {
                el.tab_index(0).cursor_pointer().hover(|el| el.bg(t.muted))
            })
            .when(!enabled, |el| el.opacity(0.3))
            .size(px(22.))
            .flex_shrink_0()
            .rounded(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                if !enabled {
                    return;
                }
                if i == 3 {
                    close(&rt, w, cx);
                    return;
                }
                if let Some(s) = rt.lock().preview.as_mut() {
                    s.set_zoom(if i == 1 { -25 } else { 25 }, i == 0, true, cx);
                    if !s.enabled(i) {
                        s.move_focus(i, false, w, cx);
                    }
                }
                w.refresh();
            })
            .child(icon.size(px(14.)));
        button.a11y_disabled(!enabled).into_any_element()
    };
    let zoom_controls = div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.))
        .child(button(
            0,
            "ai-image-reset",
            "common.reset",
            Icon::new(IconName::RotateCcw),
        ))
        .child(
            div()
                .mx(px(2.))
                .w(px(1.))
                .h(px(14.))
                .bg(t.border.alpha(0.4)),
        )
        .child(button(
            1,
            "ai-image-out",
            "common.zoomOut",
            Icon::empty().path("icons/ai/zoom-out.svg"),
        ))
        .child(
            div()
                .debug_selector({
                    let zoom = state.zoom;
                    move || format!("ai-image-zoom-{zoom}")
                })
                .w(px(36.))
                .text_center()
                .text_size(px(12.))
                .font_features(netcatty_ui::tokens::tabular_numbers())
                .child(format!("{}%", state.zoom)),
        )
        .child(button(
            2,
            "ai-image-in",
            "common.zoomIn",
            Icon::empty().path("icons/ai/zoom-in.svg"),
        ));
    let header = div()
        .w_full()
        .h(px(40.))
        .flex_shrink_0()
        .px(px(12.))
        .border_b_1()
        .border_color(t.border.alpha(0.4))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(t.muted_foreground)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.foreground)
                .child(state.name.clone()),
        )
        .child(zoom_controls)
        .child(button(
            3,
            "ai-image-close",
            "common.close",
            Icon::new(IconName::X),
        ));
    let wheel = rt.clone();
    let area = div()
        .id("ai-image-area")
        .debug_selector(|| "ai-image-area".into())
        .cursor_grab()
        .relative()
        .w_full()
        .flex_1()
        .overflow_hidden()
        .on_scroll(move |ev, w, cx| {
            if let Some(p) = wheel.lock().preview.as_mut() {
                p.set_zoom(
                    if ev.delta.pixel_delta(px(10.)).y >= px(0.) {
                        10
                    } else {
                        -10
                    },
                    false,
                    false,
                    cx,
                );
            }
            cx.stop_propagation();
            w.refresh();
        })
        .child(
            div()
                .id("ai-preview-picture")
                .debug_selector(|| "ai-preview-picture".into())
                .absolute()
                .left(px((inner_width - iw) * 0.5) + transform.offset.x)
                .top(px((height - 40. - ih) * 0.5) + transform.offset.y)
                .w(px(iw))
                .h(px(ih))
                .map(|el| match state.image.clone() {
                    Some(image) => el.child(
                        netcatty_ui::preview::image_preview(image).size_full().object_fit(
                            state
                                .dimensions
                                .map_or(ObjectFit::Contain, |s| s.object_fit()),
                        ),
                    ),
                    None => el
                        .flex()
                        .items_start()
                        .debug_selector(|| "ai-preview-broken-image".into())
                        .text_size(px(16. * transform.zoom / 100.))
                        .line_height(px(24. * transform.zoom / 100.))
                        .child(
                            Icon::new(IconName::Image)
                                .size(px(16. * transform.zoom / 100.))
                                .flex_shrink_0(),
                        )
                        .child(div().min_w_0().child(state.name.clone())),
                }),
        )
        .child(pan_surface(rt.clone()));
    let cycle = |back: bool| {
        let rt = rt.clone();
        move |w: &mut Window, cx: &mut App| {
            if let Some(preview) = rt.lock().preview.as_ref() {
                preview.move_focus(preview.focused_control(w).unwrap_or(0), back, w, cx);
            }
            cx.stop_propagation();
        }
    };
    let next = cycle(false);
    let prev = cycle(true);
    let outside = rt.clone();
    let sheet = div()
        .id("ai-image-sheet")
        .debug_selector(|| "ai-image-preview".into())
        .role(Role::Dialog)
        .aria_label(state.name)
        .w(px(width))
        .h(px(height))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .shadow_2xl()
        .bg(t.background)
        .overflow_hidden()
        .flex()
        .flex_col()
        .on_mouse_down_out(move |ev, w, cx| {
            if ev.button == MouseButton::Left {
                close(&outside, w, cx);
            }
        })
        .key_context(PREVIEW_KEYS)
        .on_action(move |_: &NextControl, w, cx| next(w, cx))
        .on_action(move |_: &PreviousControl, w, cx| prev(w, cx))
        .on_action(move |_: &ClosePreview, w, cx| {
            close(&rt, w, cx);
            cx.stop_propagation();
        })
        .child(header)
        .child(area);
    let overlay = div()
        .id("ai-image-backdrop")
        .occlude()
        .w(viewport.width)
        .h(viewport.height)
        .bg(black().alpha(0.6))
        .flex()
        .items_center()
        .justify_center()
        .child(sheet);
    Some(
        deferred(anchored().position(point(px(0.), px(0.))).child(overlay))
            .with_priority(netcatty_ui::overlay::Z_DIALOG)
            .into_any_element(),
    )
}
