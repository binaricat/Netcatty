//! The original picker pages contain 24, 24, 24 and 4 engines. Log declared
//! image paths independently of the screenshots to detect substitutions.
mod swatch_focus;
use super::*;
use gpui_kit::{point, InputEvent, ScrollDelta, ScrollEvent};

fn describe(tree: &SemanticView, id: &str, result: &mut Vec<serde_json::Value>) {
    let node = tree.node(id).unwrap();
    if node.kind == "Button" {
        let mut queue = node.children.clone();
        let mut sources = Vec::new();
        while let Some(id) = queue.pop() {
            let child = tree.node(&id).unwrap();
            if child.kind == "Image" {
                sources.push(&child.props["src"]);
            }
            queue.extend_from_slice(&child.children);
        }
        result.push(json!({"label":node.props["title"],"sources":sources}));
    } else {
        for id in &node.children {
            describe(tree, id, result);
        }
    }
}

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    width: u32,
    next: &str,
    evidence: PathBuf,
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    if std::env::var("NETCATTY_BASELINE_SWATCH_FOCUS").as_deref() == Ok("1") {
        swatch_focus::replay(app, window, view, next == "Next", snapshot);
        return;
    }
    let mut pages = Vec::new();
    for page in 1..=4 {
        let counter = format!("{page} / 4");
        let label = format!("picker-{page}");
        settle(app, window, view, "text", &counter);
        pages.push(app.update(|cx| {
            let state = &cx.global::<HostViewRegistry>().views[view];
            eprintln!(
                "picker page={page} images={} bytes={}",
                state.images.len(),
                state.image_bytes
            );
            let tree = semantic_state(view, cx).unwrap();
            let mut buttons = Vec::new();
            for id in tree.roots() {
                describe(&tree, id, &mut buttons);
            }
            buttons
        }));
        // Restore the top even if advancing the page retained the old offset.
        for (stage, delta) in [("top", 2400.), ("bottom", -2400.)] {
            let event = ScrollEvent {
                position: point(px(width as f32 - 180.), px(390.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            };
            app.update_window(window, |_, w, cx| {
                w.dispatch_event(event.to_platform_input(), cx)
            })
            .unwrap();
            settle(app, window, view, "text", &counter);
            snapshot(app, &format!("{label}-{stage}"));
        }
        if page < 4 {
            let id = settle(app, window, view, "title", next);
            app.update(|cx| {
                let generation = mount(view, cx);
                send_semantic(view, &generation, json!({"type":"click","nodeId":id}), cx)
            })
            .expect("advance to the next page");
        }
    }
    std::fs::write(evidence, serde_json::to_vec_pretty(&pages).unwrap()).unwrap();
}
