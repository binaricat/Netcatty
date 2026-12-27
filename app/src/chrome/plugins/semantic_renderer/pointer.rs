//! Pointer routing for semantic nodes. A capture belongs to a single mounted
//! node, never to a plugin worker, an application-wide selection, or a frame.
use super::*;
use std::sync::Arc;

#[cfg(test)]
mod tests;

mod rounded;
pub(super) use rounded::Rounded;

type Measured = Rc<Cell<Bounds<Pixels>>>;

#[derive(Default)]
pub(super) struct Tracking {
    parents: RefCell<HashMap<Arc<str>, Measured>>,
    handled: Rc<Cell<bool>>,
}

pub(super) fn hit_slop(node: &Node) -> Point<Pixels> {
    point(
        px(number(&node.props["layout"], "hitSlopX", 0.).clamp(0., 16.)),
        px(number(&node.props["layout"], "hitSlopY", 0.).clamp(0., 16.)),
    )
}

fn tracks(node: &Node) -> bool {
    // A control may become disabled while it still owns pointer capture.
    // Stop tracking it so the release observer can cancel that drag.
    if node.props["disabled"] == true || node.props["loading"] == true {
        return false;
    }
    node.events.iter().any(|s| {
        matches!(
            s.as_str(),
            "pointerdown"
                | "pointermove"
                | "pointerup"
                | "pointercancel"
                | "dblclick"
                | "contextmenu"
        )
    })
}

impl Tracking {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind(
        &self,
        mut el: Div,
        node: &Node,
        tree: &SemanticView,
        geometry: &Rc<Geometry>,
        key: &SharedString,
        send: impl FnOnce() -> SendEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        // Parents are visited before their children. Store only this frame's
        // direct relationships, and measure only parents with interested children.
        let mut measured: Option<Measured> = None;
        for child in &node.children {
            if tree.node(child).is_some_and(tracks) {
                self.parents.borrow_mut().insert(
                    child.clone(),
                    measured.get_or_insert_with(Default::default).clone(),
                );
            }
        }
        if let Some(measure) = measured {
            el = el.child(
                canvas(move |bounds, _, _| measure.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            );
        }
        if !tracks(node) {
            return el;
        }
        #[cfg(test)]
        if let Some(cursor) = node.props["layout"]["cursor"].as_str() {
            el = el.debug_selector(|| format!("plugin-pointer-{cursor}"));
        }
        let parent = self.parents.borrow_mut().remove(&node.id);
        let double_down = listens(node, "dblclick").then(|| {
            window
                .use_keyed_state(
                    SharedString::from(format!("{key}:double-down")),
                    cx,
                    |_, _| Rc::new(Cell::new(false)),
                )
                .read(cx)
                .clone()
        });
        let target = Target {
            double_down,
            drag_only: node.props["layout"]["dragOnly"] == true,
            preserve_focus: !node.props["layout"]["tabIndex"].is_number()
                && matches!(
                    node.props["layout"]["cursor"].as_str(),
                    Some("col-resize" | "row-resize")
                ),
            parent,
            handled: self.handled.clone(),
            geometry: geometry.clone(),
            send: send(),
            events: node.events.clone(),
            acknowledged: tree.acknowledged(),
            inset: hit_slop(node),
            radius: rounded::radius(node),
        };
        target.bind(el, key, window, cx)
    }
}

struct Target {
    preserve_focus: bool,
    drag_only: bool,
    double_down: Option<Rc<Cell<bool>>>,
    parent: Option<Measured>,
    handled: Rc<Cell<bool>>,
    geometry: Rc<Geometry>,
    send: SendEvent,
    events: Vec<String>,
    acknowledged: u64,
    inset: Point<Pixels>,
    radius: Option<Pixels>,
}

impl Target {
    // Only trim the transparent corners of rounded faces. Other controls
    // may deliberately extend their hit targets beyond their measured box.
    fn accepts(&self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
        self.radius
            .is_none_or(|r| rounded::contains(bounds, r, position))
    }

    fn listens(&self, name: &str) -> bool {
        self.events.iter().any(|e| e == name)
    }

    fn bind(self, mut el: Div, key: &SharedString, window: &mut Window, cx: &mut App) -> Div {
        let state = (self.listens("pointerdown")
            && (self.listens("pointermove")
                || self.listens("pointerup")
                || self.listens("pointercancel")))
        .then(|| {
            window.use_keyed_state(SharedString::from(format!("{key}:capture")), cx, |_, _| {
                Capture::default()
            })
        });
        // A drag surface only needs movement from Capture::route. Avoid a
        // second, idle move stream and an extra keyed state per drag target.
        // Mouse enter/leave and ordinary chart hover are independent.
        let hover = (!self.drag_only && self.listens("pointermove")).then(|| {
            window
                .use_keyed_state(
                    SharedString::from(format!("{key}:hover-move")),
                    cx,
                    |_, _| Rc::new(RefCell::new(Hover::default())),
                )
                .read(cx)
                .clone()
        });
        let inset = self.inset;
        let cursor = el.style().mouse_cursor;
        el.child(
            canvas(
                move |bounds, window, _| {
                    // Expand only the hitbox. Keep layout, paint and reported
                    // client dimensions equal to the visible element's bounds.
                    let area = Bounds::new(
                        bounds.origin - inset,
                        size(
                            bounds.size.width + inset.x * 2.,
                            bounds.size.height + inset.y * 2.,
                        ),
                    );
                    window.insert_hitbox(area, HitboxBehavior::Normal)
                },
                move |bounds, hit, window, cx| {
                    if let Some(cursor) = cursor {
                        window.set_cursor_style(cursor, &hit);
                    }
                    let target = Rc::new(self);
                    if let Some(state) = &state {
                        Capture::route(state, hit.id, bounds, &target, window, cx);
                    }
                    if let Some(hover) = hover {
                        Hover::route(hover, hit.id, bounds, target.clone(), window, cx);
                    }
                    if let Some(pressed) = target.double_down.clone() {
                        let double = target.clone();
                        let area = hit.clone();
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                            if phase.capture() {
                                double.handled.set(false);
                                return;
                            }
                            if pressed.replace(false)
                                && !double.handled.get()
                                && e.button == MouseButton::Left
                                && e.click_count == 2
                                && area.is_hovered(w)
                                && area.bounds.contains(&e.position)
                                && double.accepts(bounds, e.position)
                            {
                                double.handled.set(true);
                                // This hitbox is a child of the clickable element.
                                // Let mouseup bubble to its click handler first,
                                // then finish the same dispatch, before another
                                // input or frame. Don't retain a discarded view.
                                let target = Rc::downgrade(&double);
                                let (position, modifiers) = (e.position, e.modifiers);
                                cx.defer(move |cx| {
                                    if let Some(target) = target.upgrade() {
                                        target.emit("dblclick", bounds, position, modifiers, cx);
                                    }
                                });
                            }
                        });
                    }
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                        if phase.capture() {
                            target.handled.set(false);
                            if let Some(pressed) = &target.double_down {
                                pressed.set(false);
                            }
                            return;
                        }
                        if target.handled.get()
                            || !hit.is_hovered(w)
                            || !target.accepts(bounds, e.position)
                        {
                            return;
                        }
                        if let Some(pressed) = &target.double_down {
                            pressed.set(e.button == MouseButton::Left && e.click_count == 2);
                        }
                        match e.button {
                            MouseButton::Right if target.listens("contextmenu") => {
                                target.emit("contextmenu", bounds, e.position, e.modifiers, cx);
                                cx.stop_propagation();
                            }
                            MouseButton::Left if target.listens("pointerdown") => {
                                let accepted = if let Some(state) = &state {
                                    state.update(cx, |s, cx| {
                                        s.start(target.clone(), hit.id, bounds, e, w, cx)
                                    })
                                } else {
                                    target
                                        .emit("pointerdown", bounds, e.position, e.modifiers, cx)
                                        .is_some()
                                };
                                if !accepted {
                                    if let Some(pressed) = &target.double_down {
                                        pressed.set(false);
                                    }
                                } else if target.preserve_focus {
                                    // A resize grip should not steal the field's focus.
                                    w.prevent_default();
                                }
                            }
                            _ => return,
                        }
                        // Suppress duplicate semantic ancestors without swallowing
                        // GPUI's own focus and click handlers on this same element.
                        target.handled.set(true);
                    });
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }

    fn emit(
        &self,
        name: &str,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        m: Modifiers,
        cx: &mut App,
    ) -> Option<u64> {
        self.emit_sample(name, bounds, position, m, true, cx)
    }

    fn emit_sample(
        &self,
        name: &str,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        m: Modifiers,
        pressed: bool,
        cx: &mut App,
    ) -> Option<u64> {
        if !self.listens(name) {
            return None;
        }
        let viewport = self.geometry.bounds.get();
        let parent = self.parent.as_ref().map(|p| p.get()).unwrap_or(viewport);
        let (button, buttons) = match name {
            "pointerdown" => (0, 1),
            "pointermove" => (-1, i32::from(pressed)),
            "pointercancel" => (-1, 0),
            "contextmenu" => (2, 2),
            _ => (0, 0),
        };
        (self.send)(
            json!({
                "type":name,"pointerId":1,"pointerType":"mouse","button":button,"buttons":buttons,
                "x":(position.x-viewport.origin.x).as_f32(),"y":(position.y-viewport.origin.y).as_f32(),
                "parentX":(position.x-parent.origin.x).as_f32(),"parentY":(position.y-parent.origin.y).as_f32(),
                "parentWidth":parent.size.width.as_f32(),"parentHeight":parent.size.height.as_f32(),
                "clientWidth":bounds.size.width.as_f32(),"clientHeight":bounds.size.height.as_f32(),
                "ctrlKey":m.control,"altKey":m.alt,"metaKey":m.platform,"shiftKey":m.shift,
            }),
            cx,
        )
    }
}

#[derive(Default)]
struct Capture(Option<Drag>);

struct Drag {
    hit: HitboxId,
    target: Rc<Target>,
    bounds: Bounds<Pixels>,
    last: Point<Pixels>,
    modifiers: Modifiers,
    sent: Option<u64>,
    pending: bool,
    _listeners: [Subscription; 3],
}

impl Drag {
    // Unbounded native mouse rates must never fill the worker's bounded mailbox.
    // Retain only the newest sample until React acknowledges the preceding move.
    // Always deliver the final sample before pointerup, even for a slow view.
    fn flush(&mut self, ending: bool, cx: &mut App) -> bool {
        if self.pending && (ending || self.sent.is_none_or(|id| id <= self.target.acknowledged)) {
            self.pending = false;
            if self.target.listens("pointermove") {
                self.sent =
                    self.target
                        .emit("pointermove", self.bounds, self.last, self.modifiers, cx);
                return self.sent.is_some();
            }
        }
        true
    }

    fn sample(&mut self, position: Point<Pixels>, modifiers: Modifiers) {
        self.pending |= self.last != position || self.modifiers != modifiers;
        self.last = position;
        self.modifiers = modifiers;
    }
}

impl Capture {
    fn start(
        &mut self,
        target: Rc<Target>,
        hit: HitboxId,
        bounds: Bounds<Pixels>,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.cancel(w, cx);
        // A parked or closed view can still have a hitbox in the last painted
        // frame. Never capture its mouse or keyboard after input was rejected.
        if target
            .emit("pointerdown", bounds, e.position, e.modifiers, cx)
            .is_none()
        {
            return false;
        }
        let owner = cx.weak_entity();
        let window = w.window_handle();
        let escape = cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle() == window && event.keystroke.key == "escape" {
                if let Some(owner) = owner.upgrade() {
                    let owns_pointer = owner
                        .read(cx)
                        .0
                        .as_ref()
                        .is_some_and(|drag| w.captured_hitbox() == Some(drag.hit));
                    owner.update(cx, |s, cx| s.cancel(w, cx));
                    if owns_pointer {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }
            }
        });
        let deactivate = cx.observe_window_activation(w, |s, w, cx| {
            if !w.is_window_active() {
                s.cancel(w, cx);
            }
        });
        let release = w.observe_release(&cx.entity(), cx, |s, w, cx| s.cancel(w, cx));
        w.capture_pointer(hit);
        self.0 = Some(Drag {
            hit,
            target,
            bounds,
            last: e.position,
            modifiers: e.modifiers,
            sent: None,
            pending: false,
            _listeners: [escape, deactivate, release],
        });
        true
    }

    fn cancel(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(drag) = self.0.take() {
            if w.captured_hitbox() == Some(drag.hit) {
                w.release_pointer();
            }
            if let Some(pressed) = &drag.target.double_down {
                pressed.set(false);
            }
            drag.target
                .emit("pointercancel", drag.bounds, drag.last, drag.modifiers, cx);
        }
    }

    fn route(
        state: &Entity<Self>,
        hit: HitboxId,
        bounds: Bounds<Pixels>,
        target: &Rc<Target>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Hitbox IDs are frame-local. A re-render during a drag must keep
        // ownership, but never reclaim it from another control.
        if state.read(cx).0.is_some() {
            state.update(cx, |s, cx| {
                if let Some(drag) = s.0.as_mut() {
                    if window.captured_hitbox() == Some(drag.hit) {
                        window.capture_pointer(hit);
                        drag.hit = hit;
                        drag.bounds = bounds;
                        drag.target = target.clone();
                        if !drag.flush(false, cx) {
                            s.cancel(window, cx);
                        }
                    } else {
                        s.cancel(window, cx);
                    }
                }
            });
        }
        let active = state.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
            if !phase.capture() || active.read(cx).0.is_none() {
                return;
            }
            active.update(cx, |s, cx| {
                let Some(drag) = s.0.as_mut() else { return };
                if !e.dragging() || w.captured_hitbox() != Some(drag.hit) {
                    // The first unpressed sample after a missed release
                    // cancels this drag. Do not also turn it into a hover.
                    if w.captured_hitbox() == Some(drag.hit) {
                        cx.stop_propagation();
                    }
                    s.cancel(w, cx);
                    return;
                }
                drag.sample(e.position, e.modifiers);
                if !drag.flush(false, cx) {
                    s.cancel(w, cx);
                }
            });
        });
        let active = state.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
            if !phase.capture() || active.read(cx).0.is_none() {
                return;
            }
            active.update(cx, |s, cx| {
                if s.0.as_ref().map(|d| d.hit) != w.captured_hitbox() {
                    s.cancel(w, cx);
                    return;
                }
                if e.button != MouseButton::Left {
                    // GPUI clears capture at the end of *any* mouseup. A
                    // secondary release does not end the primary drag. Restore
                    // only this still-mounted owner's capture after dispatch.
                    let owner = cx.weak_entity();
                    w.defer(cx, move |w, cx| {
                        if w.captured_hitbox().is_none()
                            && owner.upgrade().is_some_and(|state| {
                                state.read(cx).0.as_ref().is_some_and(|d| d.hit == hit)
                            })
                        {
                            w.capture_pointer(hit);
                        }
                    });
                    return;
                }
                if let Some(drag) = s.0.as_mut() {
                    // The OS may coalesce motion into the release. Deliver that
                    // position even when the previous move is still in flight.
                    drag.sample(e.position, e.modifiers);
                    if !drag.flush(true, cx)
                        || (drag.target.listens("pointerup")
                            && drag
                                .target
                                .emit("pointerup", drag.bounds, e.position, e.modifiers, cx)
                                .is_none())
                    {
                        // A parked view rejects ordinary events but still
                        // accepts pointercancel to release its own drag state.
                        s.cancel(w, cx);
                        return;
                    }
                    s.0.take();
                    w.release_pointer();
                }
            });
        });
    }
}

// Do not keep an old frame's event handlers alive while a worker is busy.
// Mouse positions supersede one another, including synthetic frame repeats.
#[derive(Default)]
struct Hover {
    last: Option<(Point<Pixels>, Modifiers)>,
    pending: bool,
    sent: Option<u64>,
}

impl Hover {
    fn flush(&mut self, target: &Target, bounds: Bounds<Pixels>, cx: &mut App) {
        if self.pending && self.sent.is_none_or(|id| id <= target.acknowledged) {
            self.pending = false;
            if let Some((pos, modifiers)) = self.last {
                self.sent = target.emit_sample("pointermove", bounds, pos, modifiers, false, cx);
            }
        }
    }

    fn route(
        state: Rc<RefCell<Self>>,
        hit: HitboxId,
        bounds: Bounds<Pixels>,
        target: Rc<Target>,
        w: &mut Window,
        cx: &mut App,
    ) {
        {
            let mut s = state.borrow_mut();
            if bounds.contains(&w.mouse_position())
                && target.accepts(bounds, w.mouse_position())
                && w.captured_hitbox().is_none()
            {
                s.flush(&target, bounds, cx);
            } else {
                s.last = None;
                s.pending = false;
            }
        }
        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
            if phase.capture() {
                target.handled.set(false);
                return;
            }
            let mut s = state.borrow_mut();
            if e.pressed_button.is_some()
                || w.captured_hitbox().is_some()
                || target.handled.get()
                || !hit.is_hovered(w)
                || !target.accepts(bounds, e.position)
            {
                s.last = None;
                s.pending = false;
                return;
            }
            target.handled.set(true);
            let sample = (e.position, e.modifiers);
            if s.last != Some(sample) {
                s.last = Some(sample);
                s.pending = true;
                s.flush(&target, bounds, cx);
            }
        });
    }
}
