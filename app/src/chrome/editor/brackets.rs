//! Monaco bracket configuration and nesting. Only document text gets the nesting colors.
//! The overview uses the underlying language highlights directly.
use super::*;
use gpui_kit::base::input::RopeExt;
use gpui_kit::component::input::{HighlightStyleResolver, InputEdit, InputHighlighter, Rope};
use std::{ops::Range, sync::LazyLock};

mod rules;
use rules::Rules;

pub(super) struct Ignored;
impl HighlightStyleResolver for Ignored {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let root = name.split('.').next().unwrap_or(name);
        matches!(
            root,
            "comment" | "string" | "regex" | "regexp" | "character"
        )
        .then(|| HighlightStyle {
            color: Some(rgb(0xff0000).into()),
            ..Default::default()
        })
    }
}
#[derive(Clone, Default)]
pub(super) struct Brackets(Rc<RefCell<Index>>);
#[derive(Default)]
struct Index {
    language: String,
    dark: bool,
    text: Rope,
    scanned: usize,
    pending: bool,
    #[cfg(all(test, feature = "ui-tests"))]
    displayed: std::collections::BTreeMap<usize, Hsla>,
    tokens: Vec<Token>,
    open: Option<usize>,
    open_by_kind: Vec<Option<usize>>,
}
struct Token {
    range: Range<usize>,
    id: usize,
    parent: Option<usize>,
    open_after: Option<usize>,
    previous_same: Option<usize>,
    mate: Option<usize>,
    color_depth: usize,
    paint: bool,
    unexpected: bool,
}
impl Index {
    fn rewind(&mut self, offset: usize) {
        if offset >= self.scanned {
            return;
        }
        self.scanned = offset;
        self.tokens
            .truncate(self.tokens.partition_point(|t| t.range.start < offset));
        self.open = self.tokens.last().and_then(|t| t.open_after);
        self.open_by_kind.fill(None);
        let mut cursor = self.open;
        while let Some(i) = cursor {
            let t = &mut self.tokens[i];
            t.mate = None;
            t.unexpected = false;
            if self.open_by_kind[t.id].is_none() {
                self.open_by_kind[t.id] = Some(i);
            }
            cursor = t.parent;
        }
    }
    fn scan(&mut self, target: usize, parser: Option<&dyn InputHighlighter>) {
        let config = rules::for_language(&self.language);
        let target = target.min(self.text.len());
        if config.pattern.is_none() {
            self.scanned = self.text.len();
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(12);
        while self.scanned < target.min(self.text.len()) {
            let start = self.scanned;
            let line = self.text.offset_to_point(start).row;
            let next = (line + 24).min(self.text.lines_len());
            let end = if next >= self.text.lines_len() {
                self.text.len()
            } else {
                self.text.line_start_offset(next)
            };
            if end <= start {
                break;
            }
            let batch_end = self
                .text
                .ceil_char_boundary(end.min(start.saturating_add(32 * 1024)));
            // A keyword or <!--/--> may straddle a batch. Include lookahead and the
            // preceding code point for regex word boundaries, but emit each match once.
            let left = if start == 0 {
                0
            } else {
                self.text.floor_char_boundary(start - 1)
            };
            let right = self
                .text
                .ceil_char_boundary(end.min(batch_end.saturating_add(config.longest + 1)));
            let chunk = self.text.slice(left..right).to_string();
            let mut consumed = batch_end;
            let ignored = parser
                .map(|p| p.styles(&(start..right), &Ignored))
                .unwrap_or_default();
            let mut ignores = ignored.iter().filter(|(_, s)| s.color.is_some()).peekable();
            if let Some(pattern) = &config.pattern {
                for found in pattern.find_iter(&chunk) {
                    let range = (left + found.start())..(left + found.end());
                    if range.start < start {
                        continue;
                    }
                    if range.start >= batch_end {
                        break;
                    }
                    consumed = consumed.max(range.end);
                    while ignores.peek().is_some_and(|(r, _)| r.end <= range.start) {
                        ignores.next();
                    }
                    if ignores.peek().is_some_and(|(r, _)| r.start < range.end) {
                        continue;
                    }
                    let key = found.as_str().to_ascii_lowercase();
                    self.push(config, config.tokens[&key], range);
                }
            }
            self.scanned = consumed;
            if self.scanned < target && std::time::Instant::now() >= deadline {
                self.pending = true;
                break;
            }
        }
        if self.scanned == self.text.len() {
            let mut unmatched = self.open;
            while let Some(id) = unmatched {
                let node = &mut self.tokens[id];
                if node.unexpected {
                    break;
                }
                node.unexpected = true;
                unmatched = node.parent;
            }
        }
    }
    fn push(&mut self, rules: &Rules, id: usize, range: Range<usize>) {
        let index = self.tokens.len();
        let word = &rules.kinds[id];
        let parent = self.open;
        let mut depth = parent.map_or(0, |parent| {
            self.tokens[parent].color_depth + usize::from(self.tokens[parent].paint)
        });
        let mut mate = None;
        let mut unexpected = false;
        let mut paint = word.colored;
        self.open_by_kind.resize(rules.kinds.len(), None);
        let previous_same = self.open_by_kind[id];
        if word.opens {
            self.open = Some(index);
            self.open_by_kind[id] = Some(index);
        } else {
            // Find the nearest compatible opener without repeatedly walking unrelated
            // nesting for a run of unmatched closing brackets in an unfinished file.
            mate = word
                .closes
                .iter()
                .filter_map(|kind| self.open_by_kind[*kind])
                .max();
            if let Some(open) = mate {
                while let Some(i) = self.open {
                    let entry = &self.tokens[i];
                    self.open_by_kind[entry.id] = entry.previous_same;
                    self.open = entry.parent;
                    if i == open {
                        break;
                    }
                    self.tokens[i].unexpected = true;
                }
                self.tokens[open].mate = Some(index);
                depth = self.tokens[open].color_depth;
                paint = word.colored && self.tokens[open].paint;
            } else {
                unexpected = true;
            }
        }
        self.tokens.push(Token {
            range,
            id,
            parent,
            open_after: self.open,
            previous_same,
            mate,
            color_depth: depth,
            paint,
            unexpected,
        });
    }
    fn pair(
        &mut self,
        caret: usize,
        parser: Option<&dyn InputHighlighter>,
    ) -> Option<[Range<usize>; 2]> {
        self.scan(caret.saturating_add(1), parser);
        if self.scanned < caret {
            return None;
        }
        let next = self.tokens.partition_point(|t| t.range.start <= caret);
        let mut candidate = next.checked_sub(1);
        while let Some(i) = candidate {
            let token = &self.tokens[i];
            if token.range.end < caret {
                candidate = token.open_after;
                break;
            }
            if token.open_after == Some(i) && token.mate.is_none() {
                self.finish_pair(i, parser);
            }
            if let Some(other) = self.tokens[i].mate {
                return Some([
                    self.tokens[i.min(other)].range.clone(),
                    self.tokens[i.max(other)].range.clone(),
                ]);
            }
            candidate = i.checked_sub(1);
        }
        while let Some(i) = candidate {
            self.finish_pair(i, parser);
            let t = &self.tokens[i];
            if let Some(other) = t.mate {
                if self.tokens[other].range.start >= caret {
                    return Some([t.range.clone(), self.tokens[other].range.clone()]);
                }
            }
            candidate = t.parent;
        }
        None
    }
    fn finish_pair(&mut self, open: usize, parser: Option<&dyn InputHighlighter>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(20);
        while !self.tokens[open].unexpected
            && self.tokens[open].mate.is_none()
            && self.scanned < self.text.len()
            && std::time::Instant::now() < deadline
        {
            self.scan(self.scanned + 1, parser);
        }
        if self.tokens[open].mate.is_none()
            && !self.tokens[open].unexpected
            && self.scanned < self.text.len()
        {
            self.pending = true;
        }
    }
    fn ink(&self, t: &Token) -> Hsla {
        if t.unexpected {
            return rgb(0xff1212).alpha(0.8).into();
        }
        let colors = if self.dark {
            [0xffd700, 0xda70d6, 0x179fff]
        } else {
            [0x0431fa, 0x319331, 0x7b3814]
        };
        rgb(colors[t.color_depth % 3]).into()
    }
}
impl Brackets {
    pub(super) fn jump(&self, caret: usize, map: &minimap::DocumentMap) -> usize {
        map.with_parser(|parser| {
            let mut index = self.0.borrow_mut();
            if let Some([open, close]) = index.pair(caret, parser) {
                // A caret between an empty pair touches both. Monaco gives
                // the closing bracket precedence. Inside, jump to the end.
                return if close.contains(&caret) || caret == close.end {
                    open.start
                } else {
                    close.start
                };
            }
            // An unfinished scan has no reliable "next" token yet. Do not
            // jump backwards to a token in the unparsed prefix.
            if index.scanned < index.text.len() && (index.scanned <= caret || index.pending) {
                return caret;
            }
            let next = index.tokens.partition_point(|t| t.range.start < caret);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(12);
            while next == index.tokens.len()
                && index.scanned < index.text.len()
                && std::time::Instant::now() < deadline
            {
                let target = index.scanned + 1;
                index.scan(target, parser);
            }
            index.tokens.get(next).map_or(caret, |t| t.range.start)
        })
    }

    pub(super) fn dark(&self) -> bool {
        self.0.borrow().dark
    }

    pub(super) fn configure(&self, language: &str, dark: bool) {
        let mut index = self.0.borrow_mut();
        if index.language != language {
            index.language = language.to_owned();
            index.rewind(0);
        }
        #[cfg(all(test, feature = "ui-tests"))]
        if index.dark != dark {
            index.displayed.clear();
        }
        index.dark = dark;
    }
    pub(super) fn update(&self, text: &Rope, edit: Option<InputEdit>) {
        let mut index = self.0.borrow_mut();
        let from = edit.map_or(0, |e| {
            text.line_start_offset(e.start_position.row.saturating_sub(1))
        });
        index.rewind(from);
        #[cfg(all(test, feature = "ui-tests"))]
        index.displayed.retain(|start, _| *start < from);
        index.text = text.clone();
    }
    pub(super) fn styles(
        &self,
        range: &Range<usize>,
        base: Vec<(Range<usize>, HighlightStyle)>,
        parser: Option<&dyn InputHighlighter>,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut index = self.0.borrow_mut();
        if !rules::for_language(&index.language).has_colors || index.text.len_utf16() > 5_000_000 {
            return base;
        }
        index.scan(range.end, parser);
        let first = index.tokens.partition_point(|t| t.range.end <= range.start);
        let count = index.tokens[first..].partition_point(|t| t.range.start < range.end);
        let colored = &index.tokens[first..first + count];
        if colored.iter().all(|t| !t.paint) {
            return base;
        }
        let mut bounds = vec![range.start, range.end];
        for (r, _) in &base {
            bounds.extend([r.start.max(range.start), r.end.min(range.end)]);
        }
        for t in colored.iter().filter(|t| t.paint) {
            bounds.extend([t.range.start.max(range.start), t.range.end.min(range.end)]);
        }
        bounds.retain(|p| range.start <= *p && *p <= range.end);
        bounds.sort_unstable();
        bounds.dedup();
        let mut syntax = base.iter().peekable();
        let mut brackets = colored.iter().filter(|t| t.paint).peekable();
        let mut spans = Vec::with_capacity(bounds.len());
        for pair in bounds.windows(2) {
            let r = pair[0]..pair[1];
            while syntax.peek().is_some_and(|(s, _)| s.end <= r.start) {
                syntax.next();
            }
            while brackets.peek().is_some_and(|t| t.range.end <= r.start) {
                brackets.next();
            }
            let mut style = syntax
                .peek()
                .filter(|(s, _)| s.contains(&r.start))
                .map(|(_, s)| s.clone())
                .unwrap_or_default();
            if let Some(token) = brackets.peek().filter(|t| t.range.contains(&r.start)) {
                style.color = Some(index.ink(token));
            }
            spans.push((r, style));
        }
        #[cfg(all(test, feature = "ui-tests"))]
        {
            let inks: Vec<_> = colored
                .iter()
                .filter(|t| t.paint)
                .map(|t| (t.range.start, index.ink(t)))
                .collect();
            index.displayed.extend(inks);
        }
        spans
    }
    pub(super) fn surface(
        &self,
        editor: Entity<EditorState>,
        map: minimap::DocumentMap,
        focus_scope: FocusHandle,
        primary: Hsla,
    ) -> impl IntoElement {
        let brackets = self.clone();
        canvas(
            |_, _, _| {},
            move |_, _, w, cx| {
                let state = editor.read(cx);
                if std::mem::take(&mut brackets.0.borrow_mut().pending) {
                    let view = editor.clone();
                    w.on_next_frame(move |w, cx| {
                        view.update(cx, |_, cx| cx.notify());
                        w.refresh();
                    });
                }
                let selection = state.selected_range();

                if !selection.is_empty() || !focus_scope.contains_focused(w, cx) {
                    return;
                }
                let ranges = map.with_parser(|p| brackets.0.borrow_mut().pair(selection.start, p));

                if brackets.0.borrow().pending {
                    w.request_animation_frame();
                }
                let Some(clipping) = state.text_bounds() else {
                    return;
                };
                w.with_content_mask(Some(ContentMask { bounds: clipping }), |w| {
                    for r in ranges.into_iter().flatten() {
                        if let Some(bounds) = state.range_to_bounds(&r) {
                            w.paint_quad(
                                fill(bounds, primary.alpha(20. / 255.))
                                    .border_widths(px(1.))
                                    .border_color(primary.alpha(64. / 255.)),
                            );
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn mounted(
    key: &str,
    cx: &App,
) -> (
    Option<[Range<usize>; 2]>,
    std::collections::BTreeMap<usize, Hsla>,
) {
    let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[key];
    let state = binding.entity.read(cx);
    let mut idx = binding.brackets.0.borrow_mut();
    let range = state.selected_range();
    let pair = range
        .is_empty()
        .then(|| binding.minimap.with_parser(|p| idx.pair(range.start, p)))
        .flatten();
    (pair, idx.displayed.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn bracket_index_handles_edits_around_incomplete_pairs_and_shared_closers() {
        let mut index = Index {
            language: "javascript".into(),
            dark: true,
            text: Rope::from("{\n (x\n}"),
            ..Default::default()
        };
        index.scan(index.text.len(), None);
        assert_eq!(index.pair(1, None), Some([0..1, 6..7]));
        assert!(
            index
                .tokens
                .iter()
                .find(|t| t.range.start == 3)
                .unwrap()
                .unexpected
        );
        index.rewind(2);
        index.text = Rope::from("{\n (x)\n}");
        assert_eq!(index.pair(4, None), Some([3..4, 5..6]));
        let open = index.tokens.iter().find(|t| t.range.start == 3).unwrap();
        assert!(!open.unexpected);
        index = Index {
            language: "st".into(),
            text: Rope::from("VAR_INPUT\n  x : BOOL;\nEND_VAR"),
            ..Default::default()
        };
        assert_eq!(index.pair(4, None), Some([0..9, 22..29]));
    }

    #[::core::prelude::v1::test]
    fn long_editor_line_keeps_compound_brackets_whole_across_parse_batches() {
        let pad = " ".repeat(32767);
        let source = format!("{pad}<!--content-->");
        let mut index = Index {
            language: "html".into(),
            text: Rope::from(source.as_str()),
            ..Default::default()
        };
        index.scan(index.text.len(), None);
        assert_eq!(
            index.pair(pad.len() + 2, None),
            Some([32767..32771, 32778..32781])
        );
    }
}
