use super::*;
use gpui_kit::{base::input::RopeExt, Task};

pub(super) struct TreeSitterDelegateHighlighter {
    inner: Rc<RefCell<SyntaxHighlighter>>,
    pending: Option<Task<()>>,
    invalidate: Rc<dyn Fn()>,
}

impl TreeSitterDelegateHighlighter {
    pub(super) fn new(language: &str, invalidate: Rc<dyn Fn()>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SyntaxHighlighter::new(language))),
            pending: None,
            invalidate,
        }
    }
}

fn translate(edit: InputEdit) -> tree_sitter::InputEdit {
    use tree_sitter::Point;
    tree_sitter::InputEdit {
        start_byte: edit.start_byte,
        old_end_byte: edit.old_end_byte,
        new_end_byte: edit.new_end_byte,
        start_position: Point::new(edit.start_position.row, edit.start_position.column),
        old_end_position: Point::new(edit.old_end_position.row, edit.old_end_position.column),
        new_end_position: Point::new(edit.new_end_position.row, edit.new_end_position.column),
    }
}

impl InputHighlighter for TreeSitterDelegateHighlighter {
    fn language(&self) -> SharedString {
        self.inner.borrow().language().clone()
    }

    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        folding: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        // Replacing this task also prevents late results after a language change.
        self.pending.take();
        let language = self.language();
        let edit = edit.map(translate);
        {
            let mut syntax = self.inner.borrow_mut();
            if edit.is_none() && syntax.text().len() != 0 {
                *syntax = SyntaxHighlighter::new(&language);
            }
            if text.len() > 256 * 1024 {
                syntax.edit_tree(edit, text);
            } else if syntax.update(edit, text, Some(Duration::from_millis(5))) {
                return;
            }
        }
        let snapshot = text.clone();
        let slot = Rc::downgrade(&self.inner);
        let invalidate = self.invalidate.clone();
        self.pending = Some(cx.spawn_in(window, async move |entity, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let (parser, ranges) = cx
                .background_executor()
                .spawn(async move {
                    let mut parser = SyntaxHighlighter::new(&language);
                    parser.update(None, &snapshot, None);
                    let ranges = if folding {
                        folds(&parser, &snapshot, 0..=usize::MAX)
                    } else {
                        vec![]
                    };
                    (parser, ranges)
                })
                .await;
            let Some(slot) = slot.upgrade() else { return };
            *slot.borrow_mut() = parser;
            invalidate();
            let _ = entity.update(cx, |state, cx| {
                state.apply_highlighter_fold_candidates(ranges, cx)
            });
        }));
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.inner.borrow().styles(range, resolver)
    }
    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        folds(&self.inner.borrow(), text, 0..=usize::MAX)
    }
    fn fold_ranges_for_edit(&self, range: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        let row = |byte: usize| text.offset_to_point(byte.min(text.len())).row;
        folds(
            &self.inner.borrow(),
            text,
            row(range.start)..=row(range.end),
        )
    }
}

// Walk iteratively so deeply nested input cannot overflow the UI thread stack.
fn folds(
    parser: &SyntaxHighlighter,
    text: &Rope,
    rows: std::ops::RangeInclusive<usize>,
) -> Vec<FoldRange> {
    let Some(tree) = parser.tree() else {
        return vec![];
    };
    let mut cursor = tree.walk();
    let mut ranges = Vec::<FoldRange>::new();
    loop {
        let node = cursor.node();
        let start = node.start_position().row;
        let end = node.end_position().row;
        if end > start && end + 1 >= *rows.start() && start <= *rows.end() {
            if node.is_named()
                && node.parent().is_some()
                && !node.is_error()
                && node.end_byte() <= text.len()
                && ranges.last().is_none_or(|r| r.start_line != start)
            {
                // FoldRange ends exclusively. Preserve a separate closing delimiter
                // or following statement, but include the last body/comment line.
                let line = text.slice_line(end).to_string();
                let rest = line.get(node.end_position().column..).unwrap_or("");
                let keep = line.trim_start().starts_with(['}', ']', ')'])
                    || line.trim_start().starts_with("</")
                    || !rest.trim().is_empty()
                    || node.end_position().column == 0;
                let stop = end + usize::from(!keep);
                if stop > start + 1 {
                    ranges.push(FoldRange::new(start, stop));
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return ranges;
            }
        }
    }
}
