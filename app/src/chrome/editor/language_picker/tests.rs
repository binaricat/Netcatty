use super::*;
use gpui_kit::test::TestWindowExt;

struct Toolbar(CodeEditorState);

impl Render for Toolbar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.0.modal.as_ref().unwrap().as_tab_projection();
        div().size_full().child(render_editor_toolbar(
            &NetcattyTokens::snow(),
            &self.0,
            &tab,
            EditorChromeMode::Modal,
            |s: &mut Self, action, _, cx| {
                s.0.apply(action);
                cx.notify();
            },
            cx,
        ))
    }
}

fn draw(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
}

fn click(ui: &mut VisualTestContext, label: &'static str) {
    let point = ui.debug_bounds(label).expect(label).center();
    ui.simulate_click(point, Default::default());
    draw(ui);
}

#[::core::prelude::v1::test]
fn language_picker_uses_labels_and_ids_resets_scroll_and_selects_hovered_row() {
    let mut app = TestAppContext::single();
    let (handle, toolbar) = app.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            let mut state = CodeEditorState::default();
            state
                .open_modal(
                    "local", "owner", "host", "Local", "a.json", "/a.json", "original", None,
                )
                .unwrap();
            cx.new(|_| Toolbar(state))
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(size(px(960.), px(560.)));
    ui.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    click(&mut ui, "editor-btn-language");
    let trigger = ui.debug_bounds("editor-btn-language").unwrap();
    let layer = ui.debug_bounds("editor-language-layer").unwrap();
    let list = ui.debug_bounds("editor-lang-popover-list").unwrap();
    assert_eq!(trigger.size, size(px(170.), px(24.)));
    assert_eq!(trigger.size.width, layer.size.width);
    let input = ui.debug_bounds("editor-language-field").unwrap();
    let clear = ui.debug_bounds("editor-clear-language-open").unwrap();
    let arrow = ui.debug_bounds("editor-collapse-language").unwrap();
    assert_eq!(input.size, size(px(122.), px(22.)));
    assert_eq!(clear.size, size(px(18.), px(14.)));
    assert_eq!(arrow.size, size(px(28.), px(16.)));
    assert_eq!(input.right(), clear.left());
    assert_eq!(clear.right(), arrow.left());
    assert_eq!(arrow.right(), trigger.right() - px(1.));
    assert_eq!(list.size.height, px(280.));
    assert_eq!(list.top() - trigger.bottom(), px(5.));
    ui.simulate_keystrokes("up");
    draw(&mut ui);
    assert!(ui.debug_bounds("editor-lang-yaml").unwrap().bottom() <= list.bottom());
    ui.simulate_input("CONF");
    draw(&mut ui);
    assert!(
        ui.debug_bounds("editor-lang-empty").is_some(),
        "Nginx's file badge is not an option label"
    );
    ui.simulate_keystrokes("enter");
    draw(&mut ui);
    assert!(ui.debug_bounds("editor-language-layer").is_some());
    click(&mut ui, "editor-clear-language-open");
    assert!(ui.debug_bounds("editor-lang-batch").unwrap().top() >= list.top());
    ui.read(|cx| {
        assert_eq!(
            toolbar.read(cx).0.modal.as_ref().unwrap().language_id,
            "plaintext"
        )
    });
    ui.simulate_input(" jSoN ");
    draw(&mut ui);
    let hover = ui.debug_bounds("editor-lang-jsonc").unwrap().center();
    ui.simulate_mouse_move(hover, None, Default::default());
    draw(&mut ui);
    ui.simulate_keystrokes("enter");
    draw(&mut ui);
    assert!(ui.debug_bounds("editor-language-layer").is_none());
    ui.read(|cx| {
        let modal = toolbar.read(cx).0.modal.as_ref().unwrap();
        assert_eq!(modal.language_id, "jsonc");
        assert_eq!(modal.content, "original");
    });
    click(&mut ui, "editor-btn-language");
    let batch = ui.debug_bounds("editor-lang-batch").unwrap();
    ui.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Lines(point(0., -1.)),
        ..Default::default()
    });
    draw(&mut ui);
    let moved = ui.debug_bounds("editor-lang-batch").unwrap();
    assert_eq!(batch.top() - moved.top(), px(16.));
    click(&mut ui, "editor-collapse-language");
    assert!(ui.debug_bounds("editor-language-layer").is_none());
    click(&mut ui, "editor-btn-language");
    assert_eq!(ui.debug_bounds("editor-lang-batch").unwrap().top(), batch.top());
    ui.simulate_click(point(px(20.), px(450.)), Default::default());
    draw(&mut ui);
    assert!(ui.debug_bounds("editor-language-layer").is_none());
}
