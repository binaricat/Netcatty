use super::*;

#[derive(IntoElement)]
pub(super) struct Divider {
    pub drag: Entity<Option<Drag>>,
    pub id: String,
    pub node: DomainSidePanelNode,
    pub sizes: Vec<f32>,
    pub index: usize,
    pub vertical: bool,
    pub axis: Box<dyn Fn() -> Option<Pixels>>,
    pub color: Hsla,
    pub accent: Hsla,
    pub dispatch: SidePanelDispatcher,
}

pub(super) struct Drag {
    index: usize,
    start: Pixels,
    axis: f32,
    limits: (f32, f32),
    sizes: Vec<f32>,
    latest: Option<Pixels>,
    _deactivate: Subscription,
}

impl Drag {
    fn resized(&self) -> Vec<f32> {
        let mut sizes = self.sizes.clone();
        if let Some(position) = self.latest {
            let index = self.index;
            let pair = sizes[index] + sizes[index + 1];
            let delta = (position - self.start).as_f32() / self.axis;
            sizes[index] = (sizes[index] + delta).clamp(self.limits.0, self.limits.1);
            sizes[index + 1] = pair - sizes[index];
        }
        sizes
    }
}

pub(super) fn preview(drag: &Entity<Option<Drag>>, sizes: Vec<f32>, cx: &mut App) -> Vec<f32> {
    if let Some(active) = drag.read(cx) {
        if active.sizes == sizes {
            return active.resized();
        }
        // The underlying layout changed during capture.
        drag.update(cx, |slot, _| *slot = None);
    }
    sizes
}

fn finish(
    drag: Option<Drag>,
    id: &str,
    dispatch: &SidePanelDispatcher,
    w: &mut Window,
    cx: &mut App,
) {
    if let Some(active) = drag {
        let sizes = active.resized();
        if sizes != active.sizes {
            dispatch(
                SidePanelAction::ResizeSplit {
                    split_id: id.to_owned(),
                    sizes,
                },
                w,
                cx,
            );
        }
    }
}

impl RenderOnce for Divider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            drag,
            id,
            node,
            sizes,
            index,
            vertical,
            axis,
            color,
            accent,
            dispatch,
        } = self;
        let name = format!("sp-split-resizer-{id}-{index}");
        let focus = window
            .use_keyed_state(SharedString::from(format!("{name}-focus")), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let pressed = drag.clone();
        let key_id = id.clone();
        let keyboard = dispatch.clone();
        let pair = sizes[index] + sizes[index + 1];
        let coordinate = move |p: Point<Pixels>| if vertical { p.x } else { p.y };

        // A frame consumes the latest pointer sample. Only commit to the
        // tab layout once, on release or window deactivation.
        let blur_dispatch = dispatch.clone();
        let blur_id = id.clone();
        let capture = canvas(
            |_, _, _| {},
            move |_, _, w, _| {
                let moved = drag.clone();
                let update = dispatch.clone();
                let move_id = id.clone();
                w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                    if !phase.capture() || moved.read(cx).as_ref().map(|d| d.index) != Some(index) {
                        return;
                    }
                    if ev.pressed_button != Some(MouseButton::Left) {
                        let active = moved.update(cx, |slot, _| slot.take());
                        finish(active, &move_id, &update, w, cx);
                        return;
                    }
                    cx.stop_propagation();
                    moved.update(cx, |slot, _| {
                        if let Some(d) = slot {
                            d.latest = Some(coordinate(ev.position));
                        }
                    });
                    w.refresh();
                });
                w.on_mouse_event(move |ev: &MouseUpEvent, phase, w, cx| {
                    if phase.capture()
                        && ev.button == MouseButton::Left
                        && drag.read(cx).as_ref().map(|d| d.index) == Some(index)
                    {
                        let active = drag.update(cx, |slot, _| slot.take());
                        cx.stop_propagation();
                        finish(active, &id, &dispatch, w, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let label = netcatty_ui::i18n::Messages::current(cx).text("terminal.layer.resizeSplit");
        let handle = div()
            .id(SharedString::from(name.clone()))
            .debug_selector(move || name.clone())
            .role(Role::Splitter)
            .aria_label(label)
            .aria_orientation(if vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            })
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value(f64::from((sizes[index] / pair * 100.).round()))
            .track_focus(&focus)
            .tab_stop(true)
            .absolute()
            .occlude()
            .when(vertical, |el| {
                el.left(px(-3.5)).w(px(8.)).h_full().cursor_col_resize()
            })
            .when(!vertical, |el| {
                el.top(px(-3.5)).h(px(8.)).w_full().cursor_row_resize()
            })
            .flex()
            .items_center()
            .justify_center()
            .group(SharedString::from(format!(
                "sp-divider-hover-{key_id}-{index}"
            )))
            .child(
                div()
                    .bg(color)
                    .when(vertical, |el| el.w(px(1.)).h_full())
                    .when(!vertical, |el| el.h(px(1.)).w_full())
                    .group_hover(
                        SharedString::from(format!("sp-divider-hover-{key_id}-{index}")),
                        move |el| {
                            if vertical { el.w(px(2.)) } else { el.h(px(2.)) }
                        },
                    ),
            )
            .focus_visible(move |el| el.bg(accent.alpha(0.25)))
            .on_mouse_down(MouseButton::Left, move |event, w, cx| {
                cx.stop_propagation();
                w.focus(&focus, cx);
                let Some(total) = axis() else { return };
                let axis =
                    total.as_f32() - (sizes.len() - 1) as f32 * SIDE_PANEL_SPLIT_DIVIDER_PIXELS;
                if axis <= 0. {
                    return;
                }
                let Some(limits) = get_side_panel_split_resize_bounds(&node, index, pair, axis)
                else {
                    return;
                };
                let dispatch = blur_dispatch.clone();
                let id = blur_id.clone();
                pressed.update(cx, |slot, cx| {
                    *slot = Some(Drag {
                        index,
                        _deactivate: cx.observe_window_activation(w, move |slot, w, cx| {
                            if !w.is_window_active() {
                                finish(slot.take(), &id, &dispatch, w, cx);
                            }
                        }),
                        start: coordinate(event.position),
                        axis,
                        limits,
                        sizes: sizes.clone(),
                        latest: None,
                    })
                });
                w.refresh();
            })
            .on_key_down(move |ev, w, cx| {
                let delta = match (vertical, ev.keystroke.key.as_str()) {
                    (true, "left") | (false, "up") => -0.04,
                    (true, "right") | (false, "down") => 0.04,
                    _ => return,
                };
                cx.stop_propagation();
                w.prevent_default();
                keyboard(
                    SidePanelAction::StepResizeSplit {
                        split_id: key_id.clone(),
                        divider_index: index,
                        delta,
                    },
                    w,
                    cx,
                );
            })
            .child(capture);
        div()
            .relative()
            .flex_shrink_0()
            .when(vertical, |el| {
                el.w(px(SIDE_PANEL_SPLIT_DIVIDER_PIXELS)).h_full()
            })
            .when(!vertical, |el| {
                el.h(px(SIDE_PANEL_SPLIT_DIVIDER_PIXELS)).w_full()
            })
            .child(handle)
    }
}
