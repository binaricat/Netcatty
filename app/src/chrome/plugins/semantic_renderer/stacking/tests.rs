use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

#[derive(Default)]
struct Page {
    raised: bool,
    log: Rc<RefCell<Vec<(String, String)>>>,
}

impl Render for Page {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tree = SemanticView::new("layers".into());
        let order = interaction::Order::default();
        let layers = [
            ("pin", Some(7)),
            ("tile", Some(if self.raised { 11 } else { 3 })),
            ("later", Some(3)),
            ("flow", None),
            ("paper", Some(-4)),
        ];
        let ops = layers
            .iter()
            .enumerate()
            .map(|(index, (id, layer))| {
                let mut layout = json!({"tabIndex":0,"occlude":true});
                if let Some(value) = layer {
                    layout["absolute"] = json!(true);
                    layout["layer"] = json!(value);
                }
                json!({"op":"insert","parentId":"~","index":index,"node":{
                "id":id,"kind":"Stack","props":{"layout":layout},"events":["click","focusin"]}})
            })
            .collect::<Vec<_>>();
        let update =
            json!({"kind":"host-ui.v2.update","instanceId":"layers","sequence":1,"ops":ops});
        tree.apply(&serde_json::to_vec(&update).unwrap(), Instant::now(), 0)
            .unwrap();
        let elements = children(&tree, tree.roots(), |id| {
            let node = tree.node(id).unwrap();
            let width = match id {
                "pin" => 25.,
                "tile" | "later" => 50.,
                _ => 75.,
            };
            let mut face = div().w(px(width)).h(px(30.)).occlude();
            if node.props["layout"]["absolute"] == true {
                face = face.absolute().left_0().top_0();
            }
            let key = SharedString::from(format!("test-layer-{id}"));
            let send = || -> SendEvent {
                let log = self.log.clone();
                let name = id.to_owned();
                Rc::new(move |event, _| {
                    log.borrow_mut()
                        .push((name.clone(), string(&event, "type").to_owned()));
                    Some(1)
                })
            };
            order.bind(face, node, &key, send, w, cx).into_any_element()
        });
        let root = div().size_full().relative().id("layers").children(elements);
        order.attach(root, "layers", w, cx)
    }
}

#[test]
fn hit_testing_follows_paint_while_tab_stays_in_source_order() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let (page, ui) = app.add_window_view(|_, _| Page::default());
    ui.update(|w, _| w.activate_window());
    let draw = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    draw(ui);
    let log = ui.read(|cx| page.read(cx).log.clone());
    let verify = |kind: &str, expected: &str| {
        let events = log.take();
        let names = events
            .iter()
            .filter(|(_, k)| k == kind)
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, [expected], "{events:?}");
    };
    for (x, name) in [(60., "flow"), (40., "later"), (10., "pin")] {
        ui.simulate_click(point(px(x), px(10.)), Modifiers::default());
        draw(ui);
        verify("click", name);
    }
    for name in ["tile", "later", "flow", "paper", "pin"] {
        ui.simulate_keystrokes("tab");
        draw(ui);
        verify("focusin", name);
    }
    ui.update(|_, cx| {
        page.update(cx, |p, cx| {
            p.raised = true;
            cx.notify();
        })
    });
    draw(ui);
    ui.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    draw(ui);
    verify("click", "tile");
    ui.simulate_keystrokes("tab");
    draw(ui);
    verify("focusin", "later");
}
