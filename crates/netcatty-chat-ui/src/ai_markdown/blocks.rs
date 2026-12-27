//! Adjacent block margins in MessageResponse collapse to the larger of the two.
//! Keep native Markdown text rendering for inline markup, selections, links and wrapping.
use super::*;
#[path = "list.rs"]
mod list;
use gpui_kit::base::text::{markdown_ast::Node, MarkdownExtensions, MarkdownNode};
use list::{supported_list, ListBody};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Copy)]
struct Spacing {
    top: u8,
    bottom: u8,
    kind: &'static str,
}
struct Document {
    source: SharedString,
    spacing: OnceLock<Arc<HashMap<usize, Spacing>>>,
}
#[derive(Clone)]
pub(super) struct CurrentLayout(Arc<RwLock<Layouts>>);

struct Layouts {
    current: Arc<Document>,
    // Keep the last visible spacing while the TextView parses an appended chunk.
    previous: Option<Arc<HashMap<usize, Spacing>>>,
}

fn contains_reference(node: &Node) -> bool {
    matches!(
        node,
        Node::LinkReference(_) | Node::ImageReference(_) | Node::FootnoteReference(_)
    ) || node
        .children()
        .is_some_and(|children| children.iter().any(contains_reference))
}
// (before, after, supported renderer). Leave complex Markdown with its original
// document context, including reference definitions and fenced code actions.
fn margins(node: &Node) -> (u8, u8, Option<&'static str>) {
    match node {
        Node::Heading(h) => {
            let (top, bottom) = match h.depth {
                1 => (16, 8),
                2 => (12, 6),
                3 => (8, 4),
                _ => (24, 8),
            };
            (
                top,
                bottom,
                (!contains_reference(node)).then_some("heading"),
            )
        }
        Node::Blockquote(q) => (
            16,
            16,
            (q.children.iter().all(|n| matches!(n, Node::Paragraph(_)))
                && !contains_reference(node))
            .then_some("quote"),
        ),
        Node::List(l) => (
            6,
            6,
            (supported_list(l) && !contains_reference(node)).then_some("list"),
        ),
        Node::ThematicBreak(_) => (12, 12, Some("rule")),
        Node::Table(_) => (16, 16, Some("table")),
        _ => (6, 6, None),
    }
}
impl Document {
    fn new(source: SharedString) -> Self {
        Self {
            source,
            spacing: OnceLock::new(),
        }
    }
    fn spacing(&self, offset: usize) -> Option<Spacing> {
        self.spacing
            .get_or_init(|| {
                let Ok(Node::Root(root)) =
                    ::markdown::to_mdast(&self.source, &::markdown::ParseOptions::gfm())
                else {
                    return Arc::new(HashMap::new());
                };
                let nodes: Vec<_> = root
                    .children
                    .iter()
                    .filter(|n| !matches!(n, Node::Definition(_) | Node::FootnoteDefinition(_)))
                    .filter_map(|n| Some((n.position()?.start.offset, margins(n))))
                    .collect();
                nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (offset, (top, bottom, kind)))| {
                        let kind = (*kind)?;
                        // The outer TextView already adds six pixels between blocks.
                        let above = i
                            .checked_sub(1)
                            .map(|j| {
                                let (_, (_, previous_bottom, _)) = nodes[j];
                                previous_bottom.max(*top).saturating_sub(6)
                            })
                            .unwrap_or(0);
                        let below = nodes
                            .get(i + 1)
                            .filter(|(_, (_, _, kind))| kind.is_none())
                            .map(|(_, (next, _, _))| bottom.max(next).saturating_sub(6))
                            .unwrap_or(0);
                        Some((
                            *offset,
                            Spacing {
                                top: above,
                                bottom: below,
                                kind,
                            },
                        ))
                    })
                    .collect::<HashMap<_, _>>()
                    .into()
            })
            .get(&offset)
            .copied()
    }
}
impl CurrentLayout {
    pub(super) fn new(source: SharedString) -> Self {
        Self(Arc::new(RwLock::new(Layouts {
            current: Arc::new(Document::new(source)),
            previous: None,
        })))
    }
    pub(super) fn update(&self, source: SharedString) {
        let mut state = self.0.write().unwrap();
        if state.current.source != source {
            if let Some(ready) = state.current.spacing.get().cloned() {
                state.previous = Some(ready);
            }
            state.current = Arc::new(Document::new(source));
        }
    }
    pub(super) fn prepare_table(&self, offset: usize) {
        self.prepare(offset, true);
    }
    fn prepare(&self, offset: usize, structural: bool) -> Option<Spacing> {
        let document = {
            let state = self.0.read().unwrap();
            if !structural && state.previous.is_none() {
                return None;
            }
            state.current.clone()
        };
        document.spacing(offset)
    }
    pub(super) fn wrap(&self, offset: usize, content: AnyElement) -> AnyElement {
        let gap = {
            let state = self.0.read().unwrap();
            state
                .current
                .spacing
                .get()
                .or(state.previous.as_ref())
                .and_then(|map| map.get(&offset))
                .copied()
        };
        let Some(gap) = gap else { return content };
        div()
            .w_full()
            .min_w_0()
            .pt(px(gap.top as f32))
            .pb(px(gap.bottom as f32))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .debug_selector(move || format!("ai-markdown-{}-{offset}", gap.kind))
                    .child(content),
            )
            .into_any_element()
    }
}
enum Body {
    Text(SharedString),
    List(ListBody),
    Rule,
}
struct Block {
    offset: usize,
    body: Body,
}
fn rich(
    source: SharedString,
    offset: usize,
    row: usize,
    options: &Options,
    w: &Window,
) -> AnyElement {
    let link = options.link.clone();
    TextView::markdown(
        (SharedString::from(format!("reply-block-{offset}")), row),
        source,
    )
    .style(style(options.tokens, w))
    .selectable(true)
    .text_size(px(13.))
    .line_height(px(21.125))
    .on_link_click(move |url, event, w, cx| {
        if event.standard_click() {
            link(url, w, cx)
        }
    })
    .into_any_element()
}
pub(super) fn register(
    ext: MarkdownExtensions,
    layout: CurrentLayout,
    config: Arc<RwLock<Options>>,
) -> MarkdownExtensions {
    let parsing = layout.clone();
    ext.block_parser(move |node, cx| {
        let offset = cx.offset() + node.position()?.start.offset;
        let structural = matches!(
            node,
            Node::Heading(_)
                | Node::Blockquote(_)
                | Node::List(_)
                | Node::ThematicBreak(_)
                | Node::Table(_)
        );
        let gap = parsing.prepare(offset, structural)?;
        let source = cx.node_source(node)?;
        let body = match (node, gap.kind) {
            (Node::List(list), "list") => Body::List(ListBody::from_ast(list, cx)?),
            (Node::ThematicBreak(_), "rule") => Body::Rule,
            (Node::Heading(_), "heading") | (Node::Blockquote(_), "quote") => {
                Body::Text(source.into())
            }
            _ => return None,
        };
        Some(
            MarkdownNode::new("netcatty-reply-block", Block { offset, body })
                .text(node.to_string())
                .markdown(source),
        )
    })
    .block_renderer("netcatty-reply-block", move |node, w, _cx| {
        let Some(block) = node.data::<Block>() else {
            return div().into_any_element();
        };
        let options = config.read().unwrap().clone();
        let content = match &block.body {
            Body::Rule => div()
                .h(px(1.))
                .bg(options.tokens.border.alpha(0.3))
                .into_any_element(),
            Body::Text(source) => rich(source.clone(), block.offset, 0, &options, w),
            Body::List(list) => list.render(&options, w),
        };
        layout.wrap(block.offset, content)
    })
}
