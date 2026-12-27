//! Rectangle selection on empty space in the Vault grid/list.
mod rules;

use super::VaultAction;
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone, Default)]
pub struct Marquee(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    visible: Vec<(Option<String>, Bounds<Pixels>)>,
    gesture: Option<Gesture>,
    suppress_click: bool,
}
struct Gesture {
    start: Point<Pixels>,
    cursor: Point<Pixels>,
    rect: Option<Bounds<Pixels>>,
    seen: HashMap<String, Bounds<Pixels>>,
    baseline: HashSet<String>,
    was_multi: bool,
    modifiers: Modifiers,
    frame_pending: bool,
    last_offset: Point<Pixels>,
}
type Selection = (HashSet<String>, bool);

fn in_content(p: Point<Pixels>, scroll: &ScrollHandle) -> Point<Pixels> {
    p - scroll.bounds().origin - scroll.offset()
}

impl Marquee {
    pub fn clear_visible(&self) {
        self.0.borrow_mut().visible.clear();
    }

    pub fn marker(&self, id: Option<String>, scroll: &ScrollHandle) -> impl IntoElement {
        let state = self.clone();
        let scroll = scroll.clone();
        canvas(
            move |bounds, _, _| {
                let bounds = Bounds::new(in_content(bounds.origin, &scroll), bounds.size);
                state.0.borrow_mut().visible.push((id, bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub fn consume_click(&self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().suppress_click)
    }

    fn begin(
        &self,
        ev: &MouseDownEvent,
        scroll: &ScrollHandle,
        selected: &HashSet<String>,
        multi: bool,
    ) -> bool {
        let mut state = self.0.borrow_mut();
        state.suppress_click = false;
        let start = in_content(ev.position, scroll);
        if !scroll.bounds().contains(&ev.position)
            || state.visible.iter().any(|(_, r)| r.contains(&start))
        {
            return false;
        }
        state.gesture = Some(Gesture {
            start,
            cursor: ev.position,
            rect: None,
            seen: HashMap::new(),
            baseline: selected.clone(),
            was_multi: multi,
            modifiers: ev.modifiers,
            frame_pending: false,
            last_offset: scroll.offset(),
        });
        true
    }
    fn update(&self, scroll: &ScrollHandle) -> Option<Selection> {
        let mut state = self.0.borrow_mut();
        let State {
            visible, gesture, ..
        } = &mut *state;
        let g = gesture.as_mut()?;
        let cursor = in_content(g.cursor, scroll);
        g.last_offset = scroll.offset();
        let delta = cursor - g.start;
        if g.rect.is_none() && !rules::exceeds_threshold(delta.x.into(), delta.y.into()) {
            return None;
        }
        let rect = Bounds::new(
            point(cursor.x.min(g.start.x), cursor.y.min(g.start.y)),
            size(delta.x.abs(), delta.y.abs()),
        );
        g.rect = Some(rect);
        for (id, bounds) in visible {
            if let Some(id) = id {
                g.seen.insert(id.clone(), *bounds);
            }
        }
        let edges = |b: Bounds<Pixels>| rules::Rect {
            left: b.left().into(),
            top: b.top().into(),
            right: b.right().into(),
            bottom: b.bottom().into(),
        };
        let area = edges(rect);
        let mut hits = HashSet::new();
        for (id, b) in &g.seen {
            if area.intersects(edges(*b)) {
                hits.insert(id.clone());
            }
        }
        let ids = rules::selection(
            &g.baseline,
            hits,
            g.modifiers.shift,
            g.modifiers.platform || g.modifiers.control,
        );
        let multi = g.was_multi || !ids.is_empty();
        Some((ids, multi))
    }
    fn finish(&self, cancel: bool) -> Option<Selection> {
        let mut s = self.0.borrow_mut();
        let g = s.gesture.take()?;
        if g.rect.is_none() {
            return None;
        }
        s.suppress_click = true;
        cancel.then_some((g.baseline, g.was_multi))
    }

    pub fn stop(&self) {
        self.0.borrow_mut().gesture = None;
    }

    pub fn cancel(&self) -> Option<Selection> {
        self.finish(true)
    }

    fn auto_scroll<V: 'static>(
        &self,
        scroll: &ScrollHandle,
        owner: &WeakEntity<V>,
        dispatch: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let viewport = scroll.bounds();
        let next = {
            let mut state = self.0.borrow_mut();
            let Some(g) = state.gesture.as_mut() else {
                return;
            };
            if g.rect.is_none() || g.frame_pending {
                return;
            }
            let dy = if g.cursor.y < viewport.top() + px(28.) {
                px(16.)
            } else if g.cursor.y > viewport.bottom() - px(28.) {
                px(-16.)
            } else {
                px(0.)
            };
            let offset = scroll.offset();
            let y = (offset.y + dy).clamp(-scroll.max_offset().y, px(0.));
            if y == offset.y && g.last_offset == offset {
                return;
            }
            g.frame_pending = true;
            point(offset.x, y)
        };
        let state = self.clone();
        let scroll = scroll.clone();
        let owner = owner.clone();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |v, cx| {
                if let Some(g) = state.0.borrow_mut().gesture.as_mut() {
                    g.frame_pending = false;
                } else {
                    return;
                }
                scroll.set_offset(next);
                if let Some((ids, multi)) = state.update(&scroll) {
                    dispatch(v, VaultAction::MarqueeSelection(ids, multi), window, cx);
                }

                cx.notify();
            });
        });
    }

    pub fn attach<V: 'static>(
        &self,
        row: Stateful<Div>,
        scroll: &ScrollHandle,
        focus: &FocusHandle,
        selected: &HashSet<String>,
        multi: bool,
        color: Hsla,
        dispatch: impl Fn(&mut V, VaultAction, &mut Window, &mut Context<V>) + Clone + 'static,
        cx: &Context<V>,
    ) -> Stateful<Div> {
        let down = self.clone();
        let down_scroll = scroll.clone();
        let focus = focus.clone();
        let selected = selected.clone();
        let track = self.clone();
        let scroll = scroll.clone();
        let owner = cx.weak_entity();
        row.on_mouse_down(MouseButton::Left, move |ev, w, cx| {
            if down.begin(ev, &down_scroll, &selected, multi) {
                focus.focus(w, cx);
            }
        })
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    track.auto_scroll(&scroll, &owner, dispatch.clone(), window, cx);
                    let state = track.clone();
                    let handle = scroll.clone();
                    let weak = owner.clone();
                    let action = dispatch.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                        if !phase.capture() {
                            return;
                        }
                        let selection = if e.pressed_button == Some(MouseButton::Left) {
                            {
                                let mut state = state.0.borrow_mut();
                                let Some(g) = state.gesture.as_mut() else {
                                    return;
                                };
                                g.cursor = e.position;
                            }
                            state.update(&handle)
                        } else {
                            // Capture can end outside the window without a MouseUpEvent.
                            // Stop edge scrolling and restore the selection from pointer down.
                            state.cancel()
                        };
                        if let Some((ids, multi)) = selection {
                            let _ = weak.update(cx, |v, cx| {
                                action(v, VaultAction::MarqueeSelection(ids, multi), w, cx)
                            });
                        }
                    });
                    let state = track.clone();
                    let weak = owner.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                        if phase.capture()
                            && e.button == MouseButton::Left
                            && state.0.borrow().gesture.is_some()
                        {
                            state.finish(false);
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        }
                    });
                    if let Some(rect) = track.0.borrow().gesture.as_ref().and_then(|g| g.rect) {
                        let screen = Bounds::new(
                            rect.origin + scroll.bounds().origin + scroll.offset(),
                            rect.size,
                        );
                        window.paint_quad(quad(
                            screen,
                            px(0.),
                            color.alpha(0.15),
                            px(1.),
                            color.alpha(0.8),
                            BorderStyle::Solid,
                        ));
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}
