//! Observe the installed Database source package. Preserve the ancestry
//! so the paired test can distinguish decorative images from real controls.
use super::*;
use gpui_kit::test::TestQueryExt;
use serde_json::Value;

fn collect(tree: &SemanticView, ids: &[Arc<str>], parent: &str, out: &mut Vec<Value>) {
    for id in ids {
        let node = tree.node(id).unwrap();
        let layout = &node.props["layout"];
        out.push(json!({
            "parent": parent, "id": id.as_ref(), "kind": node.kind, "text": node.text,
            "title": node.props["title"], "label": layout["ariaLabel"], "role": layout["role"], "level": layout["headingLevel"],
            "tabIndex": layout["tabIndex"], "events": node.events,
        }));
        collect(tree, &node.children, id, out);
    }
}

pub(super) fn observe(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    path: PathBuf,
) {
    app.update_window(window, |_, w, cx| {
        let tree = semantic_state(view, cx).unwrap();
        let mut nodes = Vec::new();
        collect(&tree, tree.roots(), "", &mut nodes);
        let elements: Vec<_> = w
            .elements()
            .iter()
            .map(|item| json!({"label": item.label(), "role": format!("{:?}", item.role())}))
            .collect();
        assert!(!elements.is_empty(), "no native accessibility observations");
        let data = json!({"nodes":nodes, "observed":elements});
        std::fs::write(path, serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    })
    .unwrap();
}
