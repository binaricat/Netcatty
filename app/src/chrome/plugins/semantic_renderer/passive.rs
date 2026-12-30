//! Passive snapshots use the same validation, layout and drawing primitives
//! as live views, without registering focus, events or a mounted workbench.
use super::*;
use std::time::Instant;

pub(in crate::chrome) struct Snapshot(SemanticView);

impl Snapshot {
    pub(in crate::chrome) fn parse(root: Value) -> Option<Self> {
        let mut view = SemanticView::new("snapshot".into());
        let batch = json!({"kind":"host-ui.v2.update","instanceId":"snapshot","sequence":1,
            "ops":[{"op":"insert","parentId":"~","index":0,"node":root}]});
        let bytes = serde_json::to_vec(&batch).ok()?;
        view.apply(&bytes, Instant::now(), 0).ok()?;
        let mut pending = view.roots().to_vec();
        while let Some(id) = pending.pop() {
            let n = view.node(&id)?;
            if !n.events.is_empty()
                || !matches!(n.kind.as_str(), "Stack" | "Text" | "text")
                || n.children.iter().any(|child| {
                    view.node(child)
                        .is_none_or(|c| (c.kind == "text") != (n.kind == "Text"))
                })
            {
                return None;
            }
            pending.extend_from_slice(&n.children);
        }
        Some(Self(view))
    }

    pub(in crate::chrome) fn paint(
        &self,
        t: &UiTokens,
        window: &Window,
        cx: &mut App,
    ) -> Div {
        div()
            .relative()
            .overflow_hidden()
            .flex_shrink_0()
            .children(self.0.roots().iter().map(|id| self.node(id, t, window, cx)))
    }
    fn node(&self, id: &str, t: &UiTokens, window: &Window, cx: &mut App) -> AnyElement {
        let n = self.0.node(id).expect("validated child");
        let p = n.props.as_ref();
        let el = layout::layout(div().min_w_0().relative(), p, t);
        let el = geometry::paint(el, &p["layout"]);
        match n.kind.as_str() {
            "Stack" => layout::stack(el, p).children(
                n.children
                    .iter()
                    .map(|child| self.node(child, t, window, cx)),
            ),
            "Text" => {
                let label: SharedString = n
                    .children
                    .iter()
                    .filter_map(|id| self.0.node(id))
                    .map(|n| n.text.as_str())
                    .collect::<String>()
                    .into();
                layout::text(el, p, t, false, Some(&label), window, cx)
                    .child(label::content(label, p, cx))
            }
            _ => el.child(n.text.clone()),
        }
        .into_any_element()
    }
}
