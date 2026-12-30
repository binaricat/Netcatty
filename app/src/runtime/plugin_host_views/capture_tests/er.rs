// V1 sample only, backed by an isolated profile and its seeded SQLite file.
use super::*;

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    locale: &str,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let click = |app: &mut HeadlessAppContext, title: &str| {
        let id = settle(app, window, view, "title", title);
        app.update(|cx| {
            send_semantic(
                view,
                &mount(view, cx),
                json!({"type":"click","nodeId":id}),
                cx,
            )
        })
        .expect("send click");
    };
    let (tools, diagram) = if locale == "en" {
        ("Workbench Tools", "ER Diagram")
    } else {
        ("工作台工具", "ER 关系图")
    };
    click(app, tools);
    click(app, diagram);
    for text in [
        "main.customers",
        "main.orders",
        "main.products",
        "PK",
        "FK",
        "customer_id",
    ] {
        settle(app, window, view, "text", text);
    }
    settle(app, window, view, "title", "Export SVG");
    snapshot(app, "er");
}
