//! Ordered, unordered and read-only task lists in assistant messages.
use super::*;
use gpui_kit::base::text::{markdown_ast::List, MarkdownParseContext};
pub(super) fn supported_list(list: &List) -> bool {
    list.children.iter().all(|node| {
        let Node::ListItem(item) = node else {
            return false;
        };
        let paragraphs = item
            .children
            .iter()
            .take_while(|n| matches!(n, Node::Paragraph(_)))
            .count();
        paragraphs > 0
            && item.children[paragraphs..]
                .iter()
                .all(|node| matches!(node,Node::List(list) if supported_list(list)))
    })
}

struct Row {
    paragraphs: Vec<(usize, SharedString)>,
    checked: Option<bool>,
    nested: Vec<ListBody>,
}
pub(super) struct ListBody {
    offset: usize,
    start: Option<u32>,
    rows: Vec<Row>,
    loose: bool,
}
impl ListBody {
    pub(super) fn from_ast(list: &List, cx: &MarkdownParseContext<'_>) -> Option<Self> {
        let mut rows = Vec::with_capacity(list.children.len());
        for item in &list.children {
            let Node::ListItem(item) = item else {
                return None;
            };
            let mut paragraphs = Vec::new();
            let mut nested = Vec::new();
            for child in &item.children {
                match child {
                    Node::List(sublist) => nested.push(Self::from_ast(sublist, cx)?),
                    Node::Paragraph(p) => {
                        let (first, last) = p.children.first().zip(p.children.last())?;
                        let source = cx
                            .source()
                            .get(first.position()?.start.offset..last.position()?.end.offset)?;
                        paragraphs.push((
                            cx.offset() + p.position.as_ref()?.start.offset,
                            source.into(),
                        ));
                    }
                    _ => return None,
                }
            }
            rows.push(Row {
                paragraphs,
                checked: item.checked,
                nested,
            });
        }
        Some(Self {
            offset: cx.offset() + list.position.as_ref()?.start.offset,
            start: list.ordered.then_some(list.start.unwrap_or(1)),
            loose: list.spread
                || list
                    .children
                    .iter()
                    .any(|n| matches!(n,Node::ListItem(i) if i.spread)),
            rows,
        })
    }
}
impl ListBody {
    pub(super) fn render(&self, options: &Options, w: &Window) -> AnyElement {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .pl(px(16.))
            .gap(px(2.))
            .children(self.rows.iter().enumerate().map(|(i, row)| {
                let offset = self.offset;
                // The original uses an outside marker. Wrapped lines align
                // with the first text line, not with the dot or number.
                let marker = div()
                    .absolute()
                    .right(relative(1.))
                    .top(px(if self.loose { 10. } else { 4. }))
                    .h(px(21.125))
                    .mr(px(4.))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .when_some(self.start, |el, n| {
                        el.child(format!("{}.", u64::from(n) + i as u64))
                    })
                    .when(self.start.is_none(), |el| {
                        el.mr(px(6.)).child(
                            div()
                                .size(px(4.))
                                .rounded_full()
                                .bg(options.tokens.foreground.alpha(0.9)),
                        )
                    });
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .py(px(4.))
                    .debug_selector(move || format!("ai-markdown-item-{offset}-{i}"))
                    .child(marker)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .when(self.loose, |el| el.py(px(6.)))
                            .children(row.paragraphs.iter().enumerate().map(|(j, (pos, text))| {
                                let checked = row.checked.filter(|_| j == 0);
                                let display = if checked.is_some() {
                                    SharedString::from(format!("&emsp;&nbsp;{text}"))
                                } else {
                                    text.clone()
                                };
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .relative()
                                    .debug_selector(move || {
                                        if j == 0 {
                                            format!("ai-markdown-item-text-{offset}-{i}")
                                        } else {
                                            format!("ai-markdown-item-text-{offset}-{i}-{j}")
                                        }
                                    })
                                    .child(rich(display, *pos, j, options, w))
                                    .when_some(checked, |el, checked| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(2.))
                                                .left_0()
                                                .size(px(13.))
                                                .debug_selector(move || {
                                                    format!(
                                                        "ai-markdown-task-{offset}-{i}-{checked}"
                                                    )
                                                })
                                                .child(
                                                    gpui_kit::base::Checkbox::new((
                                                        "markdown-task",
                                                        *pos,
                                                    ))
                                                    .checked(checked)
                                                    .disabled(true)
                                                    .accessibility_label(text.clone())
                                                    .size(px(13.))
                                                    .rounded(px(2.))
                                                    .border_1()
                                                    .border_color(options.tokens.border)
                                                    .bg(options.tokens.muted)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when(checked, |el| {
                                                        el.child(
                                                            Icon::new(IconName::Check)
                                                                .size(px(10.))
                                                                .text_color(
                                                                    options.tokens.muted_foreground,
                                                                ),
                                                        )
                                                    }),
                                                ),
                                        )
                                    })
                            })),
                    )
                    .children(
                        row.nested
                            .iter()
                            .map(|list| div().py(px(6.)).child(list.render(options, w))),
                    )
            }))
            .into_any_element()
    }
}
