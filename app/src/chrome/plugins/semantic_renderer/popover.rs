//! Bound a floating surface to its owning plugin. Coordinates from the worker
//! are relative to the plugin, while measured anchors are in window space.
use super::*;

struct Placement {
    corner: Anchor,
    pos: Point<Pixels>,
    width: f32,
    height: f32,
}

fn place(
    p: &Value,
    viewport: Bounds<Pixels>,
    window: Size<Pixels>,
    anchor: Option<Bounds<Pixels>>,
    measured: Option<f32>,
) -> Option<Placement> {
    let left = (viewport.left().as_f32() + 4.).max(8.);
    let top = (viewport.top().as_f32() + 4.).max(8.);
    let right = (viewport.right().as_f32() - 4.).min(window.width.as_f32() - 8.);
    let bottom = (viewport.bottom().as_f32() - 4.).min(window.height.as_f32() - 8.);
    if right <= left || bottom <= top {
        return None;
    }
    let (x, below, above, default_width) = match (p["anchorX"].as_f64(), p["anchorY"].as_f64()) {
        (Some(x), Some(y)) => {
            let x = viewport.left().as_f32() + x as f32;
            let y = viewport.top().as_f32() + y as f32;
            (x, y + 2., y - 4., 240.)
        }
        _ => {
            let a = anchor.filter(visible_anchor)?;
            (
                a.left().as_f32(),
                a.bottom().as_f32() + 4.,
                a.top().as_f32() - 4.,
                a.size.width.as_f32().clamp(220., 360.),
            )
        }
    };
    let width = number(p, "width", default_width)
        .round()
        .clamp(160., 480.)
        .min(right - left);
    let max_h = number(p, "maxHeight", 420.)
        .round()
        .clamp(80., 420.)
        .min(bottom - top);
    let x = x.clamp(left, (right - width).max(left));
    // Match the host portal: estimate on first open, then use the actual
    // height when scrolling, resizing or moving a short menu's trigger.
    let estimate = measured.unwrap_or(240.).min(max_h);
    let flip = bottom - below < estimate && above - top > bottom - below;
    let (corner, y, space) = if flip {
        (Anchor::BottomLeft, above.clamp(top, bottom), above - top)
    } else {
        (Anchor::TopLeft, below.clamp(top, bottom), bottom - below)
    };
    let height = max_h.min(space.floor().max(80.));
    let visible = estimate.min(height);
    let y = if flip {
        y.max(top + visible).min(bottom)
    } else {
        y.min(bottom - visible).max(top)
    };
    Some(Placement {
        corner,
        pos: point(px(x.round()), px(y.round())),
        width,
        height,
    })
}

fn visible_anchor(rect: &Bounds<Pixels>) -> bool {
    rect.size.width > px(0.) && rect.size.height > px(0.)
}

#[derive(Default)]
struct PopupState {
    measured: Cell<Option<f32>>,
    closing: Cell<Option<u64>>,
    blocked: Cell<bool>,
}

impl PopupState {
    fn dismiss(self: &Rc<Self>, send: SendEvent) -> SendEvent {
        let state = self.clone();
        Rc::new(move |event, cx| {
            if state.closing.get().is_some() {
                return None;
            }
            let id = send(event, cx)?;
            state.closing.set(Some(id));
            Some(id)
        })
    }
}

impl Surface<'_> {
    pub(super) fn popover(
        &self,
        el: Div,
        node: &Node,
        key: SharedString,
        sharp: bool,
        send: SendEvent,
        children: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = node.props.as_ref();
        if p["open"] != true {
            return div().absolute().into_any_element();
        }
        let state = window
            .use_keyed_state(SharedString::from(format!("{key}:popover")), cx, |_, _| {
                Rc::new(PopupState::default())
            })
            .read(cx)
            .clone();
        // Hide immediately and ignore repeated clicks/Escape while the worker
        // processes the single dismissal. A new acknowledged open is allowed.
        if state
            .closing
            .get()
            .is_some_and(|id| id > self.tree.acknowledged())
        {
            return div().absolute().into_any_element();
        }
        state.closing.set(None);
        let send = state.dismiss(send);
        let name = string(p, "anchor");
        let anchor = self.geometry.anchors.borrow().get(name).copied();
        // Host dialogs can mount after the plugin has rendered. Check after
        // prepaint, including for cursor menus with no associated button.
        {
            let geometry = Rc::downgrade(&self.geometry);
            let state = state.clone();
            let send = send.clone();
            let check_anchor =
                anchor.is_some() && !(p["anchorX"].is_number() && p["anchorY"].is_number());
            let name = name.to_owned();
            window.defer(cx, move |w, cx| {
                let Some(geometry) = geometry.upgrade() else {
                    return;
                };
                let lost = check_anchor
                    && !geometry
                        .anchors
                        .borrow()
                        .get(&name)
                        .is_some_and(visible_anchor);
                let blocked = lost || netcatty_ui::overlay::has_window_dialog(w, cx);
                if !state.blocked.replace(blocked) && blocked {
                    send(json!({"type":"dismiss"}), cx);
                    w.refresh();
                }
            });
        }
        let Some(position) = place(
            p,
            self.geometry.bounds.get(),
            window.viewport_size(),
            anchor,
            state.measured.get(),
        ) else {
            return div().absolute().into_any_element();
        };
        let t = self.t;
        let radius = layout::effective_radius(p, sharp, t.radius_lg().as_f32());
        self.order.popup(name, send.clone());
        // A portal provides the frame. The authored content owns its padding.
        let mut body = el
            .id(SharedString::from(format!("{key}:body")))
            .max_h(px((position.height - 2.).max(0.)))
            .overflow_y_scroll()
            .children(children(window, cx));
        if accessibility::named(&p["layout"]) {
            body = accessibility::describe(body, &p["layout"], Role::Group);
        }
        let menu = div()
            .id(key)
            .debug_selector(|| "plugin-popover".into())
            .w(px(position.width))
            .max_h(px(position.height))
            .overflow_hidden()
            .rounded(px(radius))
            .border_1()
            .border_color(t.border)
            .bg(t.popover)
            .text_color(t.popover_foreground)
            // Same two shadow layers as the host portal (shadow-xl).
            // GPUI takes the Gaussian sigma, half the CSS blur radius.
            .shadow(
                [(20., 12.5, -5.), (8., 5., -6.)]
                    .map(|(y, blur, spread)| BoxShadow {
                        offset: point(px(0.), px(y)),
                        blur_radius: px(blur),
                        spread_radius: px(spread),
                        color: Hsla::from(rgb(0)).alpha(0.10),
                        inset: false,
                    })
                    .into(),
            )
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(move |ev, w, cx| {
                // The button owns its whole click. Dismissing it on down
                // would toggle it back open on release.
                if !anchor.is_some_and(|a| a.contains(&ev.position))
                    && send(json!({"type":"dismiss"}), cx).is_some()
                {
                    w.refresh();
                }
            })
            .child(body);
        // A portal has a window-space origin. Laying out the popup as an
        // absolute flex child of the toolbar can shrink its rows, and rounding
        // an offset relative to a half-pixel parent shifts the whole panel.
        canvas(
            move |_, w, cx| {
                let mut panel = menu.into_any_element();
                let size = panel.layout_as_root(
                    size(
                        AvailableSpace::Definite(px(position.width)),
                        AvailableSpace::MaxContent,
                    ),
                    w,
                    cx,
                );
                state.measured.set(Some(size.height.as_f32()));
                let mut origin = position.pos;
                if matches!(position.corner, Anchor::BottomLeft) {
                    origin.y = (origin.y - size.height).round().max(px(8.));
                }
                w.defer_draw(panel, origin, Z_PLUGIN_POPOVER, None);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests;
