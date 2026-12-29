use super::*;
use gpui_kit::base::{
    animation::cubic_bezier,
    motion::{transition, Transition},
    ElementExt as _,
};
use std::{cell::Cell, collections::HashMap, time::Duration};

const HINT_DELAY: Duration = Duration::from_millis(300);
const HINT_WIDTH: f32 = 260.;
const TRIGGER_SIZE: f32 = 20.;

/// A window's open hint shares its delay with neighboring triggers.
#[derive(Default)]
struct RecentHints(HashMap<WindowId, WeakEntity<HelpState>>);
impl Global for RecentHints {}

impl RecentHints {
    fn forget(window: WindowId, owner: &WeakEntity<HelpState>, cx: &mut App) {
        let Some(hints) = cx.try_global::<Self>() else {
            return;
        };
        if hints.0.get(&window) == Some(owner) {
            cx.global_mut::<Self>().0.remove(&window);
        }
    }
}

/// The focus target is kept for the lifetime of this particular form control.
struct HelpState {
    focus: FocusHandle,
    window: WindowId,
    bounds: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    open: bool,
    hovered: bool,
    popup: Cell<Bounds<Pixels>>,
    delay: Option<Task<()>>,
    cooldown: Option<Task<()>>,
    escape: Option<Subscription>,
}

impl HelpState {
    fn show(&mut self, cx: &mut Context<Self>) {
        if self.open {
            return;
        }
        self.open = true;
        self.cooldown = None;
        let window = self.window;
        let trigger = cx.weak_entity();
        let previous = cx
            .default_global::<RecentHints>()
            .0
            .insert(window, trigger.clone());
        if let Some(previous) = previous.filter(|other| *other != trigger) {
            let _ = previous.update(cx, |s, cx| s.hide(cx));
        }
        self.escape = Some(cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle().window_id() == window && event.keystroke.key == "escape" {
                let _ = trigger.update(cx, |s, cx| s.hide(cx));
                cx.stop_propagation();
            }
        }));
        cx.notify();
    }

    fn under_pointer(&self, pointer: Point<Pixels>) -> bool {
        let popup = self.popup.get();
        // Permit travel across the label and the gap to a side hint.
        if popup.right() <= self.bounds.left() {
            return popup.contains(&pointer)
                || Bounds::from_corners(
                    point(popup.right(), self.bounds.top()),
                    self.bounds.bottom_right(),
                )
                .contains(&pointer);
        }
        let gap = Bounds::from_corners(
            point(self.bounds.left(), popup.bottom().min(self.bounds.bottom())),
            point(self.bounds.right(), popup.top().max(self.bounds.top())),
        );
        self.bounds.contains(&pointer) || popup.contains(&pointer) || gap.contains(&pointer)
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.delay = None;
        self.escape = None;
        if self.open {
            self.open = false;
            let window = self.window;
            self.cooldown = Some(cx.spawn(async move |owner, cx| {
                cx.background_executor().timer(HINT_DELAY).await;
                cx.update(|cx| RecentHints::forget(window, &owner, cx));
            }));
            cx.notify();
        }
    }
}

#[derive(IntoElement)]
pub(super) struct Help {
    pub label: SharedString,
    pub text: SharedString,
    pub tokens: UiTokens,
    pub row_left: Option<std::rc::Rc<Cell<Pixels>>>,
}

impl RenderOnce for Help {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("host-setting-hint-{}", self.label));
        let state = window.use_keyed_state(id.clone(), cx, |w, cx: &mut Context<HelpState>| {
            let window = w.window_handle().window_id();
            let owner = cx.weak_entity();
            cx.on_release(move |_, cx| RecentHints::forget(window, &owner, cx))
                .detach();
            let focus = cx.focus_handle().tab_stop(true).tab_index(0);
            cx.on_focus(&focus, w, |s, w, cx| {
                if w.last_input_was_keyboard() {
                    s.show(cx);
                }
            })
            .detach();
            cx.on_blur(&focus, w, |s, _, cx| s.hide(cx)).detach();
            HelpState {
                focus,
                window,
                bounds: Bounds::default(),
                scroll_offset: Point::default(),
                open: false,
                hovered: false,
                popup: Cell::default(),
                delay: None,
                cooldown: None,
                escape: None,
            }
        });
        let focus = state.read(cx).focus.clone();
        let target = state.read(cx).bounds;
        let open = state.read(cx).open;
        let measure = state.clone();
        let popup_owner = state.clone();
        let hover = state.clone();
        let t = self.tokens;
        let selector = id.clone();
        let progress = transition(
            ElementId::from((ElementId::from(id.clone()), "hover-color")),
            if state.read(cx).hovered { 1_f32 } else { 0_f32 },
            Transition::new(Duration::from_millis(150)).ease(cubic_bezier(0.4, 0., 0.2, 1.)),
            window,
            cx,
        );
        div()
            .id(id.clone())
            .debug_selector(move || selector.to_string())
            .role(Role::Button)
            .aria_label(self.text.clone())
            .track_focus(&focus)
            .tab_index(0)
            .relative()
            .top(px(-1.))
            .size(px(TRIGGER_SIZE))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.muted_foreground.blend(t.foreground.alpha(progress)))
            .bg(t.secondary.alpha(progress))
            .on_hover(move |entered, w, cx| {
                let window = w.window_handle().window_id();
                hover.update(cx, |s, cx| {
                    s.hovered = *entered;
                    cx.notify();
                    if *entered {
                        if cx
                            .try_global::<RecentHints>()
                            .is_some_and(|hints| hints.0.contains_key(&window))
                        {
                            s.show(cx);
                        } else if !s.open {
                            s.delay = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(HINT_DELAY).await;
                                let _ = this.update(cx, |s, cx| s.show(cx));
                            }));
                        }
                    } else if !s.open {
                        s.delay = None;
                    }
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                state.update(cx, |s, cx| s.hide(cx))
            })
            .child(Icon::new(IconName::CircleQuestionMark).size(px(13.)))
            .on_prepaint(move |mut bounds, w, cx| {
                if let Some(left) = self
                    .row_left
                    .map(|x| x.get())
                    .filter(|x| *x >= px(HINT_WIDTH + 8.))
                {
                    bounds = Bounds::from_corners(point(left, bounds.top()), bounds.bottom_right());
                }
                let offset = w.element_offset();
                let old = measure.read(cx);
                if old.bounds != bounds || old.scroll_offset != offset {
                    measure.update(cx, |s, cx| {
                        s.bounds = bounds;
                        if s.scroll_offset != offset {
                            s.scroll_offset = offset;
                            s.hide(cx);
                        } else if s.open {
                            cx.notify();
                        }
                    });
                }
            })
            .when(open, |el| {
                el.child(help_popup(self.text, t, id, popup_owner, target))
            })
    }
}

fn help_popup(
    text: SharedString,
    tokens: UiTokens,
    id: SharedString,
    state: Entity<HelpState>,
    target: Bounds<Pixels>,
) -> impl IntoElement {
    let content = div()
        .id("hint")
        .role(Role::Tooltip)
        .aria_label(text.clone())
        .debug_selector(move || format!("{id}-text"))
        .max_w(px(HINT_WIDTH))
        .whitespace_normal()
        .line_height(px(19.5))
        .relative()
        .occlude()
        .child(crate::controls::NcTooltip::new(text, &tokens))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, w, cx| {
                    state.read(cx).popup.set(bounds);
                    w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                        if phase.capture()
                            && !w.last_input_was_keyboard()
                            && !state.read(cx).under_pointer(ev.position)
                        {
                            state.update(cx, |s, cx| s.hide(cx));
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
    // Stay clear of adjacent controls and their help triggers when the row has room.
    let placement = if target.size.width > px(TRIGGER_SIZE) {
        anchored()
            .anchor(Anchor::RightCenter)
            .attach(target, Anchor::LeftCenter)
            .offset(point(px(-4.), px(0.)))
    } else {
        anchored()
            .anchor(Anchor::BottomCenter)
            .attach(target, Anchor::TopCenter)
            .offset(point(px(0.), px(-4.)))
    };
    deferred(placement.snap_to_window_with_margin(px(4.)).child(content))
        .with_priority(crate::overlay::Z_CONTEXT_MENU)
}
