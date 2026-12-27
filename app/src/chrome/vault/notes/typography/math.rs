use super::super::*;
use gpui_kit::base::text::editor_host::{BlockNode, FlowPosition, RenderContext};
use std::rc::Rc;

mod layout;

type Delimiters = (SharedString, SharedString);

#[derive(Clone)]
pub(super) struct MathView {
    dollars: Rc<HashMap<BlockId, Delimiters>>,
    top: Rc<HashMap<usize, BlockId>>,
    readonly: bool,
    body: f32,
    ui: UiTokens,
}

impl MathView {
    pub(super) fn new(
        state: &Entity<BlockEditorState>,
        source: SharedString,
        ui: UiTokens,
        body: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let dollars = if source.contains("$$") {
            let revision = state.read(cx).revision();
            let cache =
                window.use_keyed_state(("note-dollar-blocks", state.entity_id()), cx, |_, _| {
                    std::cell::RefCell::new(
                        None::<(u64, SharedString, Rc<HashMap<BlockId, Delimiters>>)>,
                    )
                });
            let editor = state.read(cx);
            let mut slot = cache.read(cx).borrow_mut();
            if slot
                .as_ref()
                .is_none_or(|(rev, old, _)| *rev != revision || old != &source)
            {
                let blocks = reading::dollar_blocks(&source, editor.model());
                *slot = Some((revision, source, Rc::new(blocks)));
            }
            slot.as_ref().unwrap().2.clone()
        } else {
            Rc::default()
        };
        let editor = state.read(cx);
        let top = if dollars.is_empty() {
            HashMap::new()
        } else {
            editor
                .model()
                .document()
                .root()
                .children()
                .enumerate()
                .filter(|(_, b)| dollars.contains_key(&b.id()))
                .map(|(i, b)| (i, b.id()))
                .collect()
        };
        Self {
            dollars,
            top: Rc::new(top),
            readonly: editor.is_readonly(),
            body,
            ui,
        }
    }

    pub(super) fn render(
        &self,
        id: Option<BlockId>,
        node: &BlockNode,
        index: usize,
        flow: FlowPosition,
        context: &RenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let BlockNode::CodeBlock(code) = node else {
            return None;
        };
        let id = id.or_else(|| self.top.get(&index).copied());
        let lang = code.lang().unwrap_or_default();
        if let Some((open, close)) = id
            .and_then(|key| self.dollars.get(&key))
            .filter(|_| lang.is_empty())
        {
            let line = px(self.body * 1.75);
            let block = StyleRefinement::default()
                .p_0()
                .border_0()
                .bg(transparent_black())
                .font_family(window.text_style().font_family.clone())
                .text_size(px(self.body))
                .text_color(self.ui.foreground)
                .line_height(line);
            let text = context
                .clone()
                .with_style(context.style().clone().with_code_block(block))
                .with_code_block_highlighter(|_| Vec::new());
            let body = node.render(index, flow.last(true), &text, window, cx);
            return Some(
                div()
                    .w_full()
                    .min_w_0()
                    .debug_selector(|| "note-dollar-block".into())
                    .text_size(px(self.body))
                    .line_height(line)
                    .mb(px(super::PARAGRAPH_GAP))
                    .child(open.clone())
                    .child(body)
                    .when(!close.is_empty(), |d| d.child(close.clone()))
                    .into_any_element(),
            );
        }
        if !is_tex(&lang) || code.code().trim_matches(math_space).is_empty() {
            return None;
        }
        let key = id.map(|v| v.as_u64() as usize).unwrap_or(index);
        let preview = formula(key, &code.code(), self.body, self.ui);
        Some(
            div()
                .w_full()
                .min_w_0()
                .when(!self.readonly, |d| {
                    d.child(node.render(index, flow.last(true), context, window, cx))
                })
                .child(preview)
                .into_any_element(),
        )
    }

    pub(super) fn replaces_fence(&self, id: BlockId, node: &BlockNode) -> bool {
        let BlockNode::CodeBlock(code) = node else {
            return false;
        };
        let lang = code.lang().unwrap_or_default();
        (lang.is_empty() && self.dollars.contains_key(&id))
            || (self.readonly && is_tex(&lang) && !code.code().trim_matches(math_space).is_empty())
    }
}

// Keep pasted formula boundaries consistent with JavaScript trim and \s.
fn math_space(c: char) -> bool {
    c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace())
}

fn is_tex(lang: &str) -> bool {
    let label = lang.trim_matches(math_space);
    label.eq_ignore_ascii_case("tex")
        || label.eq_ignore_ascii_case("latex")
        || label.split(math_space).any(|s| {
            s.eq_ignore_ascii_case("language-tex") || s.eq_ignore_ascii_case("language-latex")
        })
}

fn normalized(s: &str) -> &str {
    let s = s.trim_matches(math_space);
    s.strip_prefix("$$")
        .and_then(|s| s.strip_suffix("$$"))
        .or_else(|| s.strip_prefix("\\[").and_then(|s| s.strip_suffix("\\]")))
        .unwrap_or(s)
        .trim_matches(math_space)
}

fn formula(id: usize, source: &str, body: f32, ui: UiTokens) -> AnyElement {
    let size = body * 1.45;
    let text = normalized(source);
    let rendered = layout::formula(text, size, ui);
    div()
        .id(("note-math", id))
        .debug_selector(|| "note-formula-preview".into())
        .w_full()
        .min_w_0()
        .overflow_x_scroll()
        .flex()
        .py(px(9.))
        .my(px(6.))
        .font_family(if cfg!(target_os = "macos") {
            "STIXGeneral"
        } else if cfg!(target_os = "windows") {
            "Cambria Math"
        } else {
            "DejaVu Serif"
        })
        .text_size(px(size))
        .line_height(px(size * 1.4))
        .text_color(ui.foreground)
        .child(
            div()
                .min_w(relative(1.0))
                .flex_none()
                .flex()
                .justify_center()
                .items_center()
                .child(rendered),
        )
        .into_any_element()
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests;
