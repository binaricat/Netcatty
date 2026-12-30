//! Shared disclosure, label and three-row environment editor for managed CLIs.
use super::*;
use crate::chrome::settings::ai_prompt_input;
use gpui_kit::component::input::TextareaState;

pub(super) fn disclosure(
    id: &'static str,
    label: &'static str,
    open: bool,
    muted: Hsla,
    set: impl Fn(&mut SettingsWindowView, bool) + Copy + 'static,
    cx: &Context<SettingsWindowView>,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .focusable()
        .tab_index(0)
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .aria_expanded(open)
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(muted)
        .child(label)
        .child(
            Icon::new(if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            })
            .size(px(14.)),
        )
        .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held {
                set(this, !open);
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, _, cx| {
            set(this, !open);
            cx.notify();
        }))
}

pub(super) fn label(key: &'static str, title: &'static str, muted: Hsla) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("{key}-label")))
        .debug_selector(move || format!("{key}-label"))
        .text_size(px(12.))
        .line_height(px(18.))
        .relative()
        .top(px(3.))
        .text_color(muted)
        .on_click(move |_, w, cx| UiInputRegistry::focus(key, w, cx))
        .child(title)
}

struct SizeState {
    height: f32,
    start: (f32, f32),
}
struct Resize(Entity<SizeState>);

pub(super) fn environment(
    key: &'static str,
    field: &Entity<TextareaState>,
    title: &'static str,
    ui: &UiTokens,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> AnyElement {
    let size = window.use_keyed_state(("agent-env-size", field.entity_id()), cx, |_, _| {
        SizeState {
            height: 78.,
            start: (0., 78.),
        }
    });
    let down = size.clone();
    let moved = size.clone();
    let grip = div()
        .id(SharedString::from(format!("{key}-resize")))
        .debug_selector(move || format!("{key}-resize"))
        .absolute()
        .bottom_0()
        .right_0()
        .size(px(12.))
        .cursor_row_resize()
        .child(ai_prompt_input::grip(ui.muted_foreground))
        .on_mouse_down(MouseButton::Left, move |e, _, cx| {
            down.update(cx, |s, _| s.start = (e.position.y.as_f32(), s.height));
            cx.stop_propagation();
        })
        .on_drag(Resize(size.clone()), |_, _, _, cx| cx.new(|_| EmptyView))
        .on_drag_move(cx.listener(move |_, e: &DragMoveEvent<Resize>, _, cx| {
            if e.drag(cx).0 == moved {
                moved.update(cx, |s, _| {
                    s.height = (s.start.1 + e.event.position.y.as_f32() - s.start.0).max(40.)
                });
                cx.notify();
            }
        }));
    div()
        .relative()
        .w_full()
        .h(px(size.read(cx).height))
        .flex_shrink_0()
        .child(ai_prompt_input::textarea(field, title, true, ui))
        .child(grip)
        .into_any_element()
}
