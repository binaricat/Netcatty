use super::*;

// Keep the control's existing layout slot. The native select chevron is
// eight logical pixels wide with a one-pixel stroke in the label's color.
pub(super) fn chevron(ink: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(center + point(px(-4.), px(-2.)));
            path.line_to(center + point(px(0.), px(2.)));
            path.line_to(center + point(px(4.), px(-2.)));
            if let Ok(path) = path.build() {
                w.paint_path(path, ink);
            }
        },
    )
    .size(px(13.))
    .flex_shrink_0()
    .into_any_element()
}

pub(super) struct Menu {
    focus: FocusHandle,
    prior: Option<WeakFocusHandle>,
    active: Option<usize>,
    scroll: ScrollHandle,
    _deactivate: Subscription,
}

type State = Entity<Option<Menu>>;

pub(super) fn state(key: &SharedString, w: &mut Window, cx: &mut App) -> State {
    w.use_keyed_state(key.clone(), cx, |_, _| None::<Menu>)
}

pub(super) fn close(state: &State, w: &mut Window, cx: &mut App) {
    state.update(cx, |slot, cx| {
        if let Some(menu) = slot.take() {
            if menu.focus.is_focused(w) {
                if let Some(focus) = menu.prior.and_then(|handle| handle.upgrade()) {
                    focus.focus(w, cx);
                } else {
                    w.blur(cx);
                }
            }
            cx.notify();
        }
    });
}

pub(super) fn toggle(state: &State, w: &mut Window, cx: &mut App) {
    if state.read(cx).is_some() {
        close(state, w, cx);
        return;
    }
    state.update(cx, |slot, cx| {
        let focus = cx.focus_handle();
        let prior = w.focused(cx).map(|handle| handle.downgrade());
        focus.focus(w, cx);
        *slot = Some(Menu {
            focus,
            prior,
            active: None,
            scroll: ScrollHandle::new(),
            _deactivate: cx.observe_window_activation(w, |slot, w, cx| {
                if !w.is_window_active() {
                    slot.take();
                    cx.notify();
                }
            }),
        });
        cx.notify();
    });
}

pub(super) fn panel(
    state: &State,
    id: SharedString,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    viewport: Size<Pixels>,
    options: Vec<NcSelectOption>,
    selected: &str,
    t: &UiTokens,
    send: SendEvent,
    cx: &mut App,
) -> impl IntoElement {
    let menu = state.read(cx).as_ref().unwrap();
    let active = menu
        .active
        .filter(|&i| options.get(i).is_some_and(|o| !o.disabled))
        .or_else(|| {
            options
                .iter()
                .position(|o| !o.disabled && o.value.as_ref() == selected)
        })
        .or_else(|| options.iter().position(|o| !o.disabled));
    // Only reveal the selection on first layout. Repeating on every paint
    // would undo wheel scrolling while the selection is unchanged.
    if menu.scroll.bounds().is_empty() {
        if let Some(index) = active {
            menu.scroll.scroll_to_item(index);
        }
    }
    let enabled: Vec<_> = options.iter().map(|o| !o.disabled).collect();
    let nav = state.clone();
    let choose = state.clone();
    let dismiss = state.clone();
    let initial = selected.to_owned();
    // Constrain a long list to the larger side of the trigger before
    // letting the anchor flip. Snapping alone can cover the trigger.
    let b = bounds.get();
    let gap = px(4.);
    let margin = px(8.);
    let above = b.top() - gap - margin;
    let below = viewport.height - b.bottom() - gap - margin;
    let panel = NcSelectPopover::new(id, options, t)
        .min_w(b.size.width.as_f32().max(132.))
        .max_h(above.max(below).as_f32().clamp(40., 384.))
        .inside_popover(menu.focus.clone())
        .trigger_bounds(bounds)
        // The list keeps focus while the active row changes. No per-row
        // focus handles survive a frame or need to be created for long lists.
        .option_focus(Vec::new(), menu.scroll.clone())
        .active_index(active)
        .on_active_change(move |index, _, cx| {
            let Some(current) = active else { return };
            // Home and End can point at disabled boundary rows. Search
            // inward there, otherwise keep following the arrow direction.
            let next = if index == 0 {
                enabled.iter().position(|&ok| ok)
            } else if index + 1 == enabled.len() {
                enabled.iter().rposition(|&ok| ok)
            } else if index >= current {
                (index..enabled.len()).find(|&i| enabled[i])
            } else {
                (0..=index).rev().find(|&i| enabled[i])
            };
            if let Some(next) = next {
                nav.update(cx, |slot, cx| {
                    if let Some(menu) = slot {
                        menu.active = Some(next);
                        menu.scroll.scroll_to_item(next);
                        cx.notify();
                    }
                });
            }
        })
        .selected(selected.to_owned())
        .on_select(move |value, w, cx| {
            close(&choose, w, cx);
            if value.as_ref() != initial {
                send(json!({"type":"change","value":value.to_string()}), cx);
            }
        })
        .on_close(move |w, cx| close(&dismiss, w, cx));
    deferred(
        anchored()
            .attach(b, Anchor::BottomLeft)
            .offset(point(px(0.), gap))
            .snap_to_window_with_margin(margin)
            .child(panel),
    )
    .with_priority(Z_PLUGIN_POPOVER)
}
