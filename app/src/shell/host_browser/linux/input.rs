use super::{gtk, HostBrowserPanelState, Page, PAGES};
use crate::chrome::desktop_frame::DesktopFrame;
use gpui_kit::*;
use std::{ffi::CString, rc::Weak, sync::Arc};

fn modifiers(m: Modifiers) -> u32 {
    m.shift as u32 | (m.control as u32) << 2 | (m.alt as u32) << 3 | (m.platform as u32) << 26
}

fn button(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 3,
        _ => 0,
    }
}

impl Page {
    fn event(&self, kind: i32, fill: impl FnOnce(gtk::Ptr)) {
        if self.hidden.get() {
            return;
        }
        let g = self.site.gtk;
        unsafe {
            let window = (g.gtk_widget_get_window)(self.view);
            let seat = (g.gdk_display_get_default_seat)((g.gdk_display_get_default)());
            if window.is_null() || seat.is_null() {
                return;
            }
            let device = if matches!(kind, 8 | 9) {
                (g.gdk_seat_get_keyboard)(seat)
            } else {
                (g.gdk_seat_get_pointer)(seat)
            };
            let event = (g.gdk_event_new)(kind);
            let header = &mut *event.cast::<gtk::Header>();
            header.window = (g.g_object_ref)(window);
            header.sent = 1;
            header.time = (g.g_get_monotonic_time)().div_euclid(1000) as u32;
            (g.gdk_event_set_device)(event, device);
            fill(event);
            (g.gtk_widget_event)(self.view, event);
            (g.gdk_event_free)(event);
        }
    }
    fn pointer(&self, kind: i32, pos: Point<Pixels>, mods: Modifiers, b: u32) {
        self.event(kind, |ptr| unsafe {
            let e = &mut *ptr.cast::<gtk::Button>();
            e.x = f32::from(pos.x) as f64 * self.zoom.get();
            e.y = f32::from(pos.y) as f64 * self.zoom.get();
            e.state = modifiers(mods);
            if b > 0 && matches!(kind, 3 | 7) {
                e.state |= 1 << (7 + b);
            }
            if kind != 3 {
                e.button = b;
            }
        });
    }
    fn key(&self, kind: i32, k: &Keystroke) {
        let g = self.site.gtk;
        let name = match k.key.as_str() {
            "enter" => "Return",
            "backspace" => "BackSpace",
            "escape" => "Escape",
            "tab" => "Tab",
            "delete" => "Delete",
            "space" => "space",
            "left" => "Left",
            "right" => "Right",
            "up" => "Up",
            "down" => "Down",
            "home" => "Home",
            "end" => "End",
            "pageup" => "Page_Up",
            "pagedown" => "Page_Down",
            s => s,
        };
        let value = k
            .key_char
            .as_deref()
            .filter(|s| !s.is_empty() && !s.starts_with(char::is_control))
            .unwrap_or(name);
        let keyval = unsafe {
            if value.chars().count() == 1 {
                (g.gdk_unicode_to_keyval)(value.chars().next().unwrap() as u32)
            } else if let Ok(s) = CString::new(value) {
                (g.gdk_keyval_from_name)(s.as_ptr())
            } else {
                return;
            }
        };
        self.event(kind, |ptr| unsafe {
            let e = &mut *ptr.cast::<gtk::Key>();
            e.state = modifiers(k.modifiers);
            e.keyval = keyval;
        });
    }
}

pub(crate) fn viewport(
    panel: &HostBrowserPanelState,
    w: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let slot = Arc::as_ptr(&panel.viewport_bounds) as usize;
    let page = PAGES.with_borrow(|pages| {
        pages.iter().filter_map(Weak::upgrade).find(|p| {
            p.slot.get() == slot && *p.tab.borrow() == panel.active_tab_id && !p.hidden.get()
        })
    })?;
    // The layout pass clears viewport_bounds before render. Use the frame
    // committed by set_frame after prepaint, at the time of the input event.
    let focus = page
        .focus
        .borrow_mut()
        .get_or_insert_with(|| cx.focus_handle())
        .clone();
    if page.want_focus.replace(false) {
        focus.focus(w, cx);
    }
    let frame = page.frame.borrow().clone().map(|f| {
        DesktopFrame::new("host-webkit", f, |img| {
            img.size_full().object_fit(ObjectFit::Fill)
        })
    });
    let down = page.clone();
    let motion = page.clone();
    let scroll = page.clone();
    let key = page.clone();
    let input = super::ime::Handler(std::rc::Rc::downgrade(&page));
    let ime_focus = focus.clone();
    let mut el = div()
        .id("host-webkit-input")
        .absolute()
        .inset_0()
        .size_full()
        .overflow_hidden()
        // Keep the terminal interceptor from consuming browser shortcuts before capture.
        .key_context("Input")
        .track_focus(&focus)
        .children(frame)
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, w, cx| {
                    w.handle_input(&ime_focus, input, cx);
                },
            )
            .absolute()
            .size_full(),
        )
        .on_any_mouse_down(move |e, w, cx| {
            focus.focus(w, cx);
            unsafe {
                (down.site.gtk.gtk_widget_grab_focus)(down.view);
            }
            down.pointer(
                4,
                e.position - down.origin.get(),
                e.modifiers,
                button(e.button),
            );
            if matches!(e.click_count, 2 | 3) {
                down.pointer(
                    3 + e.click_count as i32,
                    e.position - down.origin.get(),
                    e.modifiers,
                    button(e.button),
                );
            }
            cx.stop_propagation();
        })
        .on_mouse_move(move |e, _, _| {
            motion.pointer(
                3,
                e.position - motion.origin.get(),
                e.modifiers,
                e.pressed_button.map(button).unwrap_or(0),
            )
        })
        .on_scroll(move |e, _, cx| {
            let pos = e.position - scroll.origin.get();
            let delta = e.delta.pixel_delta(px(40.));
            scroll.event(31, |ptr| unsafe {
                let s = &mut *ptr.cast::<gtk::Scroll>();
                s.x = f32::from(pos.x) as f64 * scroll.zoom.get();
                s.y = f32::from(pos.y) as f64 * scroll.zoom.get();
                s.state = modifiers(e.modifiers);
                s.direction = 4;
                s.dx = -f32::from(delta.x) as f64 / 40.;
                s.dy = -f32::from(delta.y) as f64 / 40.;
            });
            cx.stop_propagation();
        })
        .on_key_down(move |e, w, cx| {
            key.key(8, &e.keystroke);
            w.prevent_default();
            cx.stop_propagation();
        });
    for b in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
        let up = page.clone();
        el = el.on_mouse_up(b, move |e, _, cx| {
            up.pointer(7, e.position - up.origin.get(), e.modifiers, button(b));
            cx.stop_propagation();
        });
    }
    Some(
        el.on_key_up(move |e, _, cx| {
            page.key(9, &e.keystroke);
            cx.stop_propagation();
        })
        .into_any_element(),
    )
}
