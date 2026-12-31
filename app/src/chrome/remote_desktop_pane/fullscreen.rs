use super::*;

/// Track native fullscreen ownership separately from the immersive pane. A
/// window already in a macOS Space must stay there after closing the pane.
#[derive(Default)]
pub(crate) struct Fullscreen {
    session: Option<String>,
    owned: bool,
    observed: bool,
}
impl Fullscreen {
    pub(crate) fn sync(&mut self, active: &str, window: &mut Window, cx: &mut App) -> bool {
        let native = window.is_fullscreen();
        if let Some(id) = self.session.as_ref() {
            self.observed |= native;
            if let Some(s) = session(id, cx) {
                if id == active && s.is_fullscreen && (!self.observed || native) {
                    if !window.is_window_active() {
                        reset(s);
                    }
                    return true;
                }
                s.is_fullscreen = false;
                reset(s);
            }
            if self.owned && native {
                window.toggle_fullscreen();
            }
            *self = Self::default();
        }
        if session(active, cx).is_some_and(|s| s.is_fullscreen) {
            self.session = Some(active.into());
            self.owned = !native;
            self.observed = native;
            if self.owned {
                window.toggle_fullscreen();
            }
            return true;
        }
        false
    }
}

fn session<'a>(id: &str, cx: &'a mut App) -> Option<&'a mut RemoteDesktopSessionUi> {
    if !cx.has_global::<RemoteDesktopUiGlobal>() {
        return None;
    }
    cx.global_mut::<RemoteDesktopUiGlobal>()
        .sessions
        .get_mut(id)
}

#[derive(Default, Clone)]
pub(super) struct Reveal {
    entered: bool,
    over: bool,
    pending: Option<(bool, Rc<()>)>,
}

fn reset(s: &mut RemoteDesktopSessionUi) {
    s.reveal = Reveal::default();
    s.fullscreen_hover_reveal = false;
}

fn schedule(id: &str, show: bool, w: &mut Window, cx: &mut App) {
    let Some(s) = session(id, cx) else { return };
    if s.fullscreen_pinned || show == s.fullscreen_hover_reveal || s.open_popover.is_some() {
        s.reveal.pending = None;
        return;
    }
    if s.reveal
        .pending
        .as_ref()
        .is_some_and(|(target, _)| *target == show)
    {
        return;
    }
    let token = Rc::new(());
    s.reveal.pending = Some((show, token.clone()));
    let id = id.to_owned();
    let timer = cx
        .background_executor()
        .timer(Duration::from_millis(if show { 320 } else { 180 }));
    w.spawn(cx, async move |cx| {
        timer.await;
        let _ = cx.update(|w, cx| {
            let Some(s) = session(&id, cx) else { return };
            if !s
                .reveal
                .pending
                .as_ref()
                .is_some_and(|(_, key)| Rc::ptr_eq(key, &token))
            {
                return;
            }
            s.reveal.pending = None;
            if s.is_fullscreen
                && !s.fullscreen_pinned
                && s.open_popover.is_none()
                && w.is_window_active()
            {
                s.fullscreen_hover_reveal = show;
                s.reveal.entered = false;
                w.refresh();
            }
        });
    })
    .detach();
}

// Observe in capture phase without inserting a hitbox over remote title bars.
pub(super) fn observer(id: String) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let down = id.clone();
            w.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    if let Some(s) = session(&down, cx).filter(|s| !s.fullscreen_hover_reveal) {
                        s.reveal.pending = None;
                    }
                }
            });
            w.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                if !phase.capture() {
                    return;
                }
                let Some(s) = session(&id, cx) else { return };
                let y = (ev.position.y - bounds.origin.y).as_f32();
                let inside = bounds.contains(&ev.position);
                let edge = inside && y <= 4. && ev.pressed_button.is_none();
                let keep = s.fullscreen_hover_reveal
                    && (s.reveal.over || (!s.reveal.entered && inside && y <= 56.));
                schedule(&id, edge || keep, w, cx);
            });
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn floating(
    id: String,
    bar: impl IntoElement,
    s: &RemoteDesktopSessionUi,
) -> AnyElement {
    if !s.fullscreen_pinned && !s.fullscreen_hover_reveal && s.open_popover.is_none() {
        return div().absolute().into_any_element();
    }
    let pill = div()
        .id("rd-fullscreen-toolbar-wrapper")
        // Only the pill owns local input. Its full-width centering row must
        // leave the desktop interactive on both sides.
        .occlude()
        .on_hover(move |over, w, cx| {
            if let Some(s) = session(&id, cx) {
                s.reveal.over = *over;
                s.reveal.entered |= *over;
                schedule(&id, *over, w, cx);
            }
        })
        .child(bar);
    deferred(
        div()
            .absolute()
            .top(px(6.))
            .left_0()
            .w_full()
            .flex()
            .justify_center()
            .child(pill),
    )
    .with_priority(Z_POPOVER - 1)
    .into_any_element()
}
