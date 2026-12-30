use super::*;
use gpui_kit::test::TestWindowExt;
use std::{
    prelude::v1::test,
    time::{Duration, Instant},
};

struct Probe(Option<SemanticView>);

impl Render for Probe {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut page = div().size_full();
        if let Some(tree) = &self.0 {
            page = page.child(render("hover", tree, &UiTokens::light_snow(), w, cx));
        }
        page
    }
}

fn settle(ui: &mut VisualTestContext) {
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
    ui.cx
        .background_executor
        .advance_clock(Duration::from_secs(1));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn hover(ui: &mut VisualTestContext, at: Point<Pixels>) {
    ui.simulate_mouse_move(at, None, Modifiers::default());
    settle(ui);
}

// Native tooltips paint plain strings, which do not expose debug selectors.
// Only the popover can paint a separate surface in this unstyled fixture.
fn tooltip_visible(ui: &mut VisualTestContext) -> bool {
    ui.update(|w, _| {
        w.painted_quads().iter().any(|q| {
            let width = q.bounds.size.width.0 / w.scale_factor();
            let height = q.bounds.size.height.0 / w.scale_factor();
            width > 72.0 && (12.0..60.0).contains(&height)
        })
    })
}

#[test]
fn explicit_tooltips_are_native_transient_and_independent_of_button_labels() {
    let mut app = TestAppContext::single();
    app.update(gpui_kit::init);
    let mut tree = SemanticView::new("hover".into());
    let frame = json!({"kind":"host-ui.v2.update","instanceId":"hover","sequence":1,
    "ops":[{"op":"insert","parentId":"~","index":0,"node":{
        "id":"items","kind":"Stack","props":{"direction":"col"},"children":[
            {"id":"rotate","kind":"Button","events":["click"],"props":{
                "variant":"plain","title":"Rotate photo","layout":{
                    "width":72,"height":32,"tooltip":"Rotate clockwise (R)"}
            },"children":[{"id":"icon","kind":"text","text":"↻"}]},
            {"id":"plain","kind":"Button","props":{
                "variant":"plain","title":"Accessible name","layout":{"width":72,"height":32}
            },"children":[{"id":"more","kind":"text","text":"+"}]},
            {"id":"item","kind":"Text","props":{"truncate":true,"layout":{
                "width":72,"height":32,"tooltip":"Rice <5kg> & beans"
            }},"children":[{"id":"label","kind":"text","text":"Long shopping list item"}]}
        ]
    }}]});
    tree.apply(&serde_json::to_vec(&frame).unwrap(), Instant::now(), 0)
        .unwrap();
    let (view, ui) = app.add_window_view(|_, _| Probe(Some(tree)));
    ui.update(|w, _| w.activate_window());
    settle(ui);
    let icon = ui.debug_bounds("plugin-button-Rotate photo").unwrap();
    let plain = ui.debug_bounds("plugin-button-Accessible name").unwrap();
    let item = plain.center() + point(px(0.), plain.size.height);
    let away = point(px(400.), px(400.));
    hover(ui, away);
    assert!(!tooltip_visible(ui));
    hover(ui, icon.center());
    assert!(
        tooltip_visible(ui),
        "the icon should display its explicit title"
    );
    hover(ui, away);
    assert!(!tooltip_visible(ui));
    hover(ui, plain.center());
    assert!(!tooltip_visible(ui));
    hover(ui, item);
    assert!(tooltip_visible(ui));
    ui.update(|_, cx| {
        view.update(cx, |s, cx| {
            s.0 = None;
            cx.notify();
        });
    });
    settle(ui);
    assert!(!tooltip_visible(ui));
}
