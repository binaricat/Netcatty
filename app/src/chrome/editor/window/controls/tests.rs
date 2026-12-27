use super::*;
use gpui_kit::test::TestWindowExt;

#[derive(Default)]
struct Frame {
    mac: bool,
    maximized: bool,
    events: Vec<EditorWindowControlAction>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = render_editor_window_controls(
            &NetcattyTokens::snow(),
            self.mac,
            self.maximized,
            |frame: &mut Self, action, _, cx| {
                frame.events.push(action);
                if action == EditorWindowControlAction::ToggleMaximize {
                    frame.maximized = !frame.maximized;
                }
                cx.notify();
            },
            cx,
        );
        div().size_full().flex().child(controls)
    }
}

#[::core::prelude::v1::test]
fn detached_window_controls_switch_icons_and_dispatch_without_duplicates() {
    use EditorWindowControlAction::*;
    let mut app = TestAppContext::single();
    let (handle, panel) = app.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Frame::default())
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(640.), px(420.)));
    ui.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });
    for (button, label, x, side) in [
        ("editor-win-btn-minimize", "Minimize", 508., 15.),
        ("editor-win-btn-maximize", "Maximize", 552., 13.),
        ("editor-win-btn-maximize", "Restore", 552., 14.),
        ("editor-win-btn-close", "Close", 596., 16.),
    ] {
        let bounds = ui.debug_bounds(button).unwrap();
        assert_eq!(bounds.left(), px(x));
        assert_eq!(bounds.size, size(px(44.), px(40.)));
        let icon = ui.debug_bounds(label).unwrap();
        assert_eq!(icon.size, size(px(side), px(side)));
        assert_eq!(icon.center(), bounds.center());
        ui.simulate_click(bounds.center(), Default::default());
        ui.update(|window, cx| window.render_frame(cx));
    }
    ui.read(|cx| {
        assert_eq!(
            panel.read(cx).events,
            [Minimize, ToggleMaximize, ToggleMaximize, CloseWindow]
        );
    });
    assert!(ui.debug_bounds("Maximize").is_some());
    assert!(ui.debug_bounds("Restore").is_none());
    ui.update(|window, cx| {
        panel.update(cx, |frame, cx| {
            frame.mac = true;
            cx.notify();
        });
        window.render_frame(cx);
    });
    for button in [
        "editor-win-btn-minimize",
        "editor-win-btn-maximize",
        "editor-win-btn-close",
    ] {
        assert!(ui.debug_bounds(button).is_none());
    }
}

#[derive(Default)]
struct EmptyPage(Vec<EditorWindowControlAction>);

impl Render for EmptyPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render_editor_window_page(
            &NetcattyTokens::snow(),
            &CodeEditorState::default(),
            false,
            window,
            |_, _, _, _| unreachable!(),
            |page: &mut Self, action, _, _| page.0.push(action),
            cx,
        )
        .into_any_element()
    }
}

#[::core::prelude::v1::test]
fn detached_window_controls_accept_keyboard_and_only_empty_header_double_clicks() {
    use EditorWindowControlAction::*;
    let app = TestAppContext::single();
    let (handle, page) = app.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| EmptyPage::default())
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(640.), px(420.)));
    ui.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });
    for key in ["enter", "space", "enter"] {
        ui.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
        });
        let keystroke = Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
    }
    ui.read(|cx| assert_eq!(page.read(cx).0, [Minimize, ToggleMaximize, CloseWindow]));
    let title = ui.debug_bounds("editor-window-title").unwrap();
    assert_eq!(title.size.height, px(16.));
    for selector in ["editor-window-title", "editor-window-tab-bar", "editor-win-btn-close"] {
        let position = ui.debug_bounds(selector).unwrap().center();
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent {
            position, button: MouseButton::Left, click_count: 2, ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position, button: MouseButton::Left, click_count: 2, ..Default::default()
        });
    }
    ui.read(|cx| {
        assert_eq!(page.read(cx).0, [Minimize, ToggleMaximize, CloseWindow, ToggleMaximize, CloseWindow]);
    });
}
