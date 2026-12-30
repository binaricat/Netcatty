use super::*;
use gpui_kit::{base::TextSelection, test::TestWindowExt};
use std::{prelude::v1::test, time::Instant};

struct Document(Option<SemanticView>);

impl Render for Document {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().when_some(self.0.as_ref(), |el, tree| {
            el.child(render("copy", tree, &UiTokens::light_snow(), w, cx))
        })
    }
}

fn document(indexed: bool) -> SemanticView {
    let mut tree = SemanticView::new("copy".into());
    let row = |id: &str, selectable: bool, text: &str| {
        json!({"id":id, "kind":"Text", "props":{"selectable":selectable,"layout":{"height":30,"width":220}},
         "children":[{"id":format!("{id}-text"),"kind":"text","text":text}]})
    };
    let mut snippet = row("b", true, "alpha  文本 ");
    if indexed {
        snippet["props"]["layout"]["tabIndex"] = json!(0);
    }
    let frame = json!({"kind":"host-ui.v2.update","instanceId":"copy","sequence":1,
    "ops":[{"op":"insert","parentId":"~","index":0,"node":{
        "id":"page","kind":"Stack","props":{"direction":"col","layout":{"height":80,"width":220}},
        "children":[row("a",false,"LINK"),snippet]
    }}]});
    tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
        .unwrap();
    tree
}

fn settle(ui: &mut VisualTestContext) {
    for _ in 0..3 {
        ui.run_until_parked();
        ui.update(|window, cx| window.render_frame(cx));
    }
}

fn drag(ui: &mut VisualTestContext, y: f32) {
    ui.simulate_mouse_down(
        point(px(1.), px(y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    ui.simulate_mouse_move(
        point(px(185.), px(y)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    ui.simulate_mouse_up(
        point(px(185.), px(y)),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(ui);
}

#[test]
fn copy_only_selectable_text_and_release_on_unmount() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let page = app.update(|cx| cx.new(|_| Document(None)));
    let handle = app.add_window(|w, cx| gpui_kit::base::Root::new(page.clone(), w, cx));
    // add_window_view leaks its borrowed test context. Use an owned one
    // so that the allocation check includes the complete window teardown.
    let ui = &mut VisualTestContext::from_window(handle.into(), &app);
    for i in 0..100 {
        page.update(ui, |page, cx| {
            page.0 = Some(document(i % 2 == 1));
            cx.notify();
        });
        settle(ui);
        drag(ui, 10.);
        assert_eq!(ui.update(|w, cx| TextSelection::selected_text(w, cx)), "");
        drag(ui, 40.);
        assert_eq!(
            ui.update(|w, cx| TextSelection::selected_text(w, cx)),
            "alpha  文本 "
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
            Some("alpha  文本 ")
        );
        page.update(ui, |page, cx| {
            page.0 = None;
            cx.notify();
        });
        settle(ui);
        assert_eq!(ui.update(|w, cx| TextSelection::selected_text(w, cx)), "");
    }
}
