use super::*;
use gpui_kit::{base::TextSelection, test::TestWindowExt};

struct Warnings(FocusHandle);

const MESSAGE: &str = "Inspect /远程/archive-backup";

impl Render for Warnings {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .child(warning("parent", MESSAGE, false, rgb(0xd97706).into()))
            .child(div().h(px(100.)).id("before").track_focus(&self.0).tab_index(0))
            .child(
                div()
                    .w(px(90.))
                    .child(warning("child", MESSAGE, true, rgb(0xd97706).into())),
            )
            .child(div().id("after").focusable().tab_index(0))
    }
}

fn settle(ui: &mut VisualTestContext) {
    for _ in 0..3 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
}

#[::core::prelude::v1::test]
fn transfer_warning_copy_and_keyboard_tooltip() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (handle, page) = app.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| Warnings(cx.focus_handle()))
        }).unwrap()
    });
    let ui = &mut VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(500.), px(320.)));
    settle(ui);
    let row = ui.debug_bounds("tc-warning-parent-text").unwrap();
    let start = point(row.left() + px(1.), row.center().y);
    let end = point(row.right() - px(2.), start.y);
    ui.simulate_mouse_move(start, None, Modifiers::default());
    ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    settle(ui);
    assert_eq!(
        ui.update(|w, cx| TextSelection::selected_text(w, cx)),
        MESSAGE, "drag from {start:?} to {end:?} in {row:?}"
    );
    ui.update(|w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            cx,
        )
    });
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some(MESSAGE)
    );
    ui.update(|w, cx| page.read(cx).0.clone().focus(w, cx));
    settle(ui);
    tab(ui);
    settle(ui);
    let tip = ui
        .debug_bounds("tc-warning-full-text")
        .expect("Tab reveals the child warning");
    assert!(tip.size.width > ui.debug_bounds("tc-warning-child").unwrap().size.width);
    tab(ui);
    settle(ui);
    assert!(ui.debug_bounds("tc-warning-full-text").is_none());
}

fn tab(ui: &mut VisualTestContext) {
    let keystroke = Keystroke::parse("tab").unwrap();
    ui.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(KeyUpEvent { keystroke });
}
