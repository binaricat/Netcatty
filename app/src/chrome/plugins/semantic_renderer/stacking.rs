//! Paint only within the current parent. No plugin layer can escape its
//! surface or change the registration order of controls and event handlers.
use super::*;

pub(super) fn rank(node: &Node) -> i64 {
    let layout = &node.props["layout"];
    if layout["absolute"] != true {
        return 0;
    }
    // Reserve zero for normal flow. Automatic and explicit zero layers tie.
    let layer = layout["layer"].as_f64().unwrap_or_default() as i32;
    i64::from(layer) + i64::from(layer >= 0)
}

pub(super) fn children(
    tree: &SemanticView,
    ids: &[std::sync::Arc<str>],
    mut render: impl FnMut(&str) -> AnyElement,
) -> Vec<AnyElement> {
    let mut elements = Vec::with_capacity(ids.len());
    let mut layers = Vec::new();
    for id in ids {
        let key = tree.node(id).map_or(0, rank);
        let element = render(id);
        if key == 0 {
            elements.push(element);
        } else {
            layers.push((key, element));
        }
    }
    if !layers.is_empty() {
        layers.sort_by_key(|(key, _)| *key);
        let behind = layers.partition_point(|(key, _)| *key < 0);
        let end = elements.len() + behind;
        elements.extend(layers.into_iter().map(|(_, element)| element));
        if behind != 0 {
            elements[..end].rotate_right(behind);
        }
    }
    elements
}

#[cfg(test)]
mod tests;
