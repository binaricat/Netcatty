use super::*;
use gpui_kit::test::TestWindowExt;
use std::{prelude::v1::test, time::Instant};

struct Page(SemanticView);

impl Render for Page {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        render("keyboard-scroll", &self.0, &UiTokens::light_snow(), w, cx)
    }
}

fn settle(ui: &mut VisualTestContext) {
    for _ in 0..4 {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
}

#[test]
fn tab_reveals_nested_controls_and_reverse_tab_restores_the_start() {
    follow(
        "ScrollArea",
        json!({"axis":"both","layout":{"width":170,"height":100}}),
    );
}

#[test]
fn hidden_overflow_reveals_the_nested_control_without_a_scrollbar() {
    follow(
        "Stack",
        json!({"layout":{"width":170,"height":100,"clip":true,"focusScroll":true}}),
    );
}

fn follow(kind: &str, props: Value) {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let mut tree = SemanticView::new("keyboard-scroll".into());
    let button = |id: &str| {
        json!({"id":id,"kind":"Button","events":["click"],"props":{
        "variant":"plain","title":id,"layout":{"width":80,"height":30,"tabIndex":0,"flexShrink":0}
    },"children":[{"id":format!("{id}-title"),"kind":"text","text":id}]})
    };
    let frame = json!({"kind":"host-ui.v2.update","instanceId":"keyboard-scroll","sequence":1,
    "ops":[{"op":"insert","parentId":"~","index":0,"node":{
        "id":"page","kind":kind,"props":props,
        "children":[{"id":"body","kind":"Stack","props":{"direction":"col","layout":{"width":350,"height":250,"flexShrink":0}},
        "children":[button("First"),{"id":"space","kind":"Stack","props":{"layout":{"height":190}}},
        {"id":"line","kind":"Stack","props":{"direction":"row","justify":"end","layout":{"width":350}},
        "children":[button("Last")]}]}]
    }}]});
    tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
        .unwrap();
    let (page, ui) = app.add_window_view(|_, _| Page(tree));
    ui.update(|w, _| w.activate_window());
    settle(ui);
    let clip = ui
        .debug_bounds("plugin-scroll")
        .unwrap_or_else(|| Bounds::new(Point::default(), gpui_kit::size(px(170.), px(100.))));
    let first = ui.debug_bounds("plugin-button-First").unwrap();
    let end = ui.debug_bounds("plugin-button-Last").unwrap();
    assert!(
        end.top() > clip.bottom() && end.left() > clip.right(),
        "{clip:?} {end:?}"
    );
    ui.simulate_click(first.center(), Modifiers::default());
    settle(ui);
    let before = ui.update(|w, cx| w.focused(cx)).unwrap();
    for _ in 0..100 {
        ui.simulate_keystrokes("tab");
        settle(ui);
        assert!(!ui.update(|w, _| before.is_focused(w)));
        let end = ui.debug_bounds("plugin-button-Last").unwrap();
        assert!(
            end.right() <= clip.right() && end.bottom() <= clip.bottom(),
            "{clip:?} {end:?}"
        );
        ui.simulate_keystrokes("shift-tab");
        settle(ui);
        assert!(ui.update(|w, _| before.is_focused(w)));
        assert_eq!(ui.debug_bounds("plugin-button-First").unwrap(), first);
    }
    if kind == "Stack" {
        // The container survives a view change, but the control that
        // moved its contents disappeared. Do not retain its displacement.
        ui.simulate_keystrokes("tab");
        settle(ui);
        assert_ne!(ui.debug_bounds("plugin-button-First").unwrap(), first);
        ui.update(|_, cx| {
            page.update(cx, |s, cx| {
                let remove = json!({"kind":"host-ui.v2.update","instanceId":"keyboard-scroll","sequence":2,
                    "ops":[{"op":"remove","parentId":"body","index":2}]});
                s.0.apply(&serde_json::to_vec(&remove).unwrap(), Instant::now(), 0).unwrap();
                cx.notify();
            });
        });
        settle(ui);
        assert_eq!(ui.debug_bounds("plugin-button-First").unwrap(), first);
    }
}
