//! Search byte ranges shared by the visible document, replacement, and its overview ruler.
use super::*;
#[path = "search_text.rs"]
mod search_text;
use fancy_regex::{Captures, Regex, RegexBuilder};
use gpui_kit::base::input::{
    LineDecoration, LineDecorationCollection, LineDecorationProvider, OverviewRulerDecoration,
    OverviewRulerDecorationCollection, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle,
};
use search_text::SearchText;
use std::ops::Range;

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Matches {
    ranges: Vec<Range<usize>>,
    selected: usize,
    selected_segment: usize,
    beyond_limit: Option<Range<usize>>,
    scope_rows: Vec<Range<usize>>,
}

pub(super) const HIGHLIGHT_LIMIT: usize = 19_999;

impl Matches {
    pub(super) fn len(&self) -> usize {
        self.ranges.len()
    }
    pub(super) fn current(&self) -> Option<&Range<usize>> {
        self.ranges.get(self.selected).or(self.beyond_limit.as_ref())
    }
    #[cfg(test)]
    fn lines(&self, text: &str) -> Vec<usize> {
        let mut line = 1;
        let mut from = 0;
        self.ranges
            .iter()
            .map(|range| {
                line += text.as_bytes()[from..range.start]
                    .iter()
                    .filter(|&&byte| byte == b'\n')
                    .count();
                from = range.start;
                line
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DocumentFind {
    scope_history: scopes::History,
    pub(super) find_open: bool,
    pub(super) replace_open: bool,
    pub(super) find_query: String,
    pub(super) replace_query: String,
    pub(super) find_case_sensitive: bool,
    pub(super) preserve_case: bool,
    pub(super) width: Option<f32>,
    pub(super) find_regex: bool,
    pub(super) find_whole_word: bool,
    pub(super) find_match_index: usize,
    pub(super) find_focus_revision: u64,
    pub(super) focus_replace: bool,
    pub(super) keep_document_focus: bool,
    pub(super) origin: usize,
    pub(super) replacement_selection: Option<Range<usize>>,
}

impl DocumentFind {
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn open(&self) -> bool {
        self.find_open
    }
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn query(&self) -> &str {
        &self.find_query
    }

    pub(super) fn open_query(&mut self, seed: Option<String>, focus_replace: bool) {
        self.find_open = true;
        self.keep_document_focus = false;
        self.focus_replace = focus_replace;
        self.find_focus_revision = self.find_focus_revision.wrapping_add(1);
        if let Some(query) = seed {
            self.find_query = if self.find_regex {
                let mut escaped = String::new();
                for ch in query.chars() {
                    if r"\{}*+?|^$.[]()".contains(ch) {
                        escaped.push('\\');
                    }
                    escaped.push(ch);
                }
                escaped
            } else {
                query
            };
            self.find_match_index = 0;
        }
    }

    fn search_regex(&self) -> Option<Regex> {
        if self.find_query.is_empty() {
            return None;
        }
        let query = self.find_query.replace("\r\n", "\n");
        let query = if self.find_regex {
            query
        } else {
            regex::escape(&query)
        };
        RegexBuilder::new(&query)
            .case_insensitive(!self.find_case_sensitive)
            .multi_line(true)
            .crlf(true)
            .build()
            .ok()
    }
    #[cfg(test)]
    pub(super) fn matches_in(&self, text: &str) -> Matches {
        self.matches_in_scope(text, None)
    }

    pub(super) fn matches_in_scope(&self, text: &str, scope: Option<&[Range<usize>]>) -> Matches {
        let scope_rows = scopes::rows(text, scope.unwrap_or_default());
        // Only decorations are capped. Keep the active range separately so
        // selecting a distant match does not allocate a range per occurrence.
        let mut hits = Matches {
            scope_rows,
            ..Default::default()
        };
        let ok = self.visit_ranges(text, scope, |i, segment, hit| {
            if i == self.find_match_index || (i < self.find_match_index && i < HIGHLIGHT_LIMIT) {
                hits.selected_segment = segment;
            }
            if i < HIGHLIGHT_LIMIT {
                hits.ranges.push(hit);
            } else if i == self.find_match_index {
                hits.beyond_limit = Some(hit);
            }
            i + 1 < HIGHLIGHT_LIMIT || i < self.find_match_index
        });
        if !ok {
            hits.ranges.clear();
            hits.beyond_limit = None;
        }
        hits.selected = if hits.beyond_limit.is_some() {
            self.find_match_index
        } else {
            self.find_match_index.min(hits.len().saturating_sub(1))
        };
        hits
    }

    fn match_ranges(
        &self,
        text: &str,
        scope: Option<&[Range<usize>]>,
        limit: usize,
    ) -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        if !self.visit_ranges(text, scope, |_, _, hit| {
            ranges.push(hit);
            ranges.len() < limit
        }) {
            ranges.clear();
        }
        ranges
    }

    fn visit_ranges(
        &self,
        text: &str,
        scope: Option<&[Range<usize>]>,
        mut visit: impl FnMut(usize, usize, Range<usize>) -> bool,
    ) -> bool {
        let Some(re) = self.search_regex() else {
            return false;
        };
        let mut index = 0;
        for (part, segment) in scope_segments(scope).enumerate() {
            let Some(input) = SearchText::new(text, segment, &self.find_query, self.find_regex) else {
                return false;
            };
            for found in re.find_iter(input.value.as_ref()) {
                let Ok(m) = found else { return false };
                if self.find_whole_word && !whole_match(input.value.as_ref(), &m.range()) {
                    continue;
                }
                if !visit(index, part, input.original(m.range())) {
                    return true;
                }
                index += 1;
            }
        }
        true
    }

    // Seek in the full document, respecting regex context and the current scope.
    // Backward search keeps just the last eligible range, wrapping when necessary.
    fn seek(
        &self,
        text: &str,
        scope: Option<&[Range<usize>]>,
        backwards: bool,
        eligible: impl Fn(usize, &Range<usize>) -> bool,
    ) -> Option<(usize, Range<usize>)> {
        let mut fallback = None;
        let mut found = None;
        let ok = self.visit_ranges(text, scope, |i, _, hit| {
            if eligible(i, &hit) {
                found = Some((i, hit));
                return backwards;
            }
            if backwards && found.is_some() {
                return false;
            }
            if backwards || i == 0 {
                fallback = Some((i, hit));
            }
            true
        });
        if ok { found.or(fallback) } else { None }
    }

    fn adjacent(
        &self,
        text: &str,
        scope: Option<&[Range<usize>]>,
        selection: Range<usize>,
        backwards: bool,
    ) -> Option<(usize, Range<usize>)> {
        self.seek(text, scope, backwards, |_, hit| {
            if backwards {
                hit.end < selection.start || (hit.end == selection.start && !hit.is_empty())
            } else {
                hit.start > selection.end || (hit.start == selection.end && !hit.is_empty())
            }
        })
    }
}

impl CodeEditorState {
    pub(super) fn find_mut(&mut self) -> Option<&mut DocumentFind> {
        if !self.dispatch_to_detached && self.modal.is_some() {
            return self.modal.as_mut().map(|m| &mut m.find);
        }
        self.active_tab_mut().map(|t| &mut t.find)
    }
    fn searched_document(&self) -> Option<(&DocumentFind, &str, Option<&[Range<usize>]>)> {
        if !self.dispatch_to_detached {
            if let Some(modal) = &self.modal {
                return Some((&modal.find, &modal.content, modal.find_scope.as_deref()));
            }
        }
        self.active_tab()
            .map(|tab| (&tab.find, tab.content.as_str(), tab.find_scope.as_deref()))
    }
    #[cfg(test)]
    pub fn find_matching_lines(&self) -> Vec<usize> {
        self.searched_document()
            .filter(|(find, _, _)| find.find_open)
            .map(|(find, text, scope)| find.matches_in_scope(text, scope).lines(text))
            .unwrap_or_default()
    }
    pub(super) fn set_find_scope(&mut self, scope: Option<Vec<Range<usize>>>) {
        let scope = scope.map(scopes::normalize);
        if !self.dispatch_to_detached && self.modal.is_some() {
            self.modal.as_mut().unwrap().find_scope = scope;
        } else if let Some(tab) = self.active_tab_mut() {
            tab.find_scope = scope;
        }
        if let Some(find) = self.find_mut() {
            find.find_match_index = 0;
            find.scope_history = Default::default();
        }
    }
    pub(super) fn select_nearest_match(&mut self, origin: usize) {
        let Some((find, text, scope)) = self.searched_document() else {
            return;
        };
        let hit = find.seek(text, scope, false, |_, hit| hit.start >= origin);
        self.select_hit(hit);
    }

    // Like Monaco's matchFindAction, start at the actual selection when
    // resuming a closed widget, even if the caret moved since the last match.
    pub(super) fn resume_find(
        &mut self,
        seed: Option<String>,
        selection: Range<usize>,
        backwards: bool,
    ) {
        let Some(find) = self.find_mut() else { return };
        find.open_query(seed, false);
        find.keep_document_focus = true;
        find.origin = selection.end;
        let Some((find, text, scope)) = self.searched_document() else {
            return;
        };
        let hit = find.adjacent(text, scope, selection, backwards);
        self.select_hit(hit);
    }

    pub(super) fn move_match(&mut self, direction: isize) {
        let Some((find, text, scope)) = self.searched_document() else {
            return;
        };
        let hit = find.seek(text, scope, direction < 0, |i, _| match direction {
            -1 => i < find.find_match_index,
            0 => i == find.find_match_index,
            _ => i > find.find_match_index,
        });
        self.select_hit(hit);
    }

    fn select_hit(&mut self, hit: Option<(usize, Range<usize>)>) {
        let Some((selected, hit)) = hit else {
            if let Some(find) = self.find_mut() {
                find.find_match_index = 0;
            }
            return;
        };
        let Some((_, text, _)) = self.searched_document() else {
            return;
        };
        let start = hit.start;
        let prefix = &text[..start];
        let line = 1 + prefix.bytes().filter(|&b| b == b'\n').count();
        let column = 1 + prefix
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .encode_utf16()
            .count();
        if let Some(find) = self.find_mut() {
            find.find_match_index = selected;
        }
        if self.dispatch_to_detached || self.modal.is_none() {
            if let Some(tab) = self.active_tab_mut() {
                tab.cursor_line = line;
                tab.cursor_col = column;
            }
        }
    }
}

#[path = "search_replace.rs"]
mod search_replace;

mod scopes;
use scopes::scope_segments;

pub(super) fn document_key(state: &CodeEditorState, tab: &EditorTab) -> String {
    if tab.id == "__modal__" {
        if let Some(modal) = &state.modal {
            return format!("modal-{}", modal.instance_id);
        }
    }
    tab.id.clone()
}

pub(crate) fn focus_document(key: &str, window: &mut Window, cx: &mut App) {
    if let Some(entity) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
        .map(|b| b.entity.clone())
    {
        entity.update(cx, |s, cx| s.focus(window, cx));
    }
}

mod skip_chord;
pub(super) use skip_chord::{bind_skip, Prefix};
mod occurrences;
pub(super) use occurrences::{select_occurrence, select_all};
use netcatty_editor_core::occurrences::{word_at_caret, word_separator};

pub(super) fn open_find(key: &str, cx: &App) -> EditorAction {
    let (start, caret) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
        .map(|b| {
            let editor = b.entity.read(cx);
            let range = editor.selected_range();
            let caret = if editor.is_selection_reversed() {
                range.start
            } else {
                range.end
            };
            (range.start, caret)
        })
        .unwrap_or_default();
    EditorAction::OpenFind {
        seed: selected_query(key, cx),
        start,
        caret,
    }
}

pub(super) fn open_replace(key: &str, window: &Window, cx: &App) -> EditorAction {
    let find_focused = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
        .and_then(|t| t.find_field.as_ref()?.upgrade())
        .is_some_and(|e| e.focus_handle(cx).is_focused(window));
    let seed = if find_focused {
        None
    } else {
        selected_query(key, cx)
    };
    EditorAction::OpenReplace {
        start: cx.try_global::<CodeEditorRuntimeGlobal>()
            .and_then(|g| g.tabs.get(key))
            .map_or(0, |b| b.entity.read(cx).selected_range().start),
        focus_replace: find_focused || seed.is_some(),
        seed,
    }
}

pub(super) fn shortcut(
    stroke: &Keystroke,
    open: bool,
    scoped: bool,
    doc: &str,
    window: &Window,
    cx: &App,
) -> Option<EditorAction> {
    let key = stroke.key.as_str();
    let m = &stroke.modifiers;
    let mac = cfg!(target_os = "macos");
    let primary = if mac {
        m.platform && !m.control
    } else {
        m.control && !m.platform
    };
    // Monaco StartFindWithSelectionAction also accepts multiline selections
    // and does not transfer keyboard focus to the find input.
    if mac && primary && !m.alt && !m.shift && key == "e" {
        let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(doc)?;
        if !binding.entity.focus_handle(cx).is_focused(window) {
            return None;
        }
        let editor = binding.entity.read(cx);
        let text = editor.value();
        let mut selected = editor.selected_range();
        if selected.is_empty() {
            selected = word_at_caret(&text, selected.start);
        }
        let value = text.get(selected.clone())?;
        binding.preserve_find_selection.set(true);
        return Some(EditorAction::FindWithSelection {
            seed: (!value.is_empty() && value.encode_utf16().count() < 524_288)
                .then(|| value.to_owned()),
            start: selected.start,
        });
    }
    if !m.shift
        && ((mac && primary && m.alt && key == "f") || (!mac && primary && !m.alt && key == "h"))
    {
        return Some(open_replace(doc, window, cx));
    }
    if m.alt && !m.shift && !m.control && m.platform == mac {
        let action = match key {
            "c" => Some(EditorAction::ToggleFindCaseSensitive),
            "w" => Some(EditorAction::ToggleFindWholeWord),
            "r" => Some(EditorAction::ToggleFindRegex),
            "p" => Some(EditorAction::ToggleReplacePreserveCase),
            "l" => Some(EditorAction::SetFindScope(if scoped {
                None
            } else {
                mounted_selection(doc, cx)
            })),
            _ => None,
        };
        if action.is_some() {
            return action;
        }
    }
    let prefer_selection = key == "f3" && primary;
    if !m.alt && (prefer_selection || (key == "f3" && !m.control && !m.platform)
        || (mac && key == "g" && primary))
    {
        if prefer_selection || !open {
            let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(doc)?;
            let editor = binding.entity.read(cx);
            let selection = editor.selected_range();
            let seed = if prefer_selection && selection.is_empty() {
                let text = editor.value();
                let word = word_at_caret(&text, selection.start);
                (!word.is_empty()).then(|| text[word].to_owned())
            } else {
                selected_query(doc, cx)
            };
            return Some(EditorAction::ResumeFind {
                seed,
                selection,
                backwards: m.shift,
                prefer_selection,
            });
        }
        return Some(if m.shift {
            EditorAction::FindPrev
        } else {
            EditorAction::FindNext
        });
    }
    if !open {
        return None;
    }
    if primary && m.shift && !m.alt && key == "1" {
        return Some(EditorAction::ReplaceCurrent);
    }
    if primary && m.alt && !m.shift && key == "enter" {
        return Some(EditorAction::ReplaceAll);
    }
    None
}

pub(super) fn selected_query(key: &str, cx: &App) -> Option<String> {
    let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(key)?;
    let editor = binding.entity.read(cx);
    let selected = editor.selected_text().to_string();
    (!selected.is_empty()
        && !selected.contains(['\n', '\r'])
        && selected.encode_utf16().count() < 524_288)
        .then_some(selected)
}

pub(super) fn mounted_selection(key: &str, cx: &App) -> Option<Vec<Range<usize>>> {
    let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(key)?;
    let editor = binding.entity.read(cx);
    let text = editor.value();
    let ranges = binding.selections.borrow().current(editor.selected_range())
        .into_iter().filter_map(|range| selection_scope(&text, range)).collect::<Vec<_>>();
    (!ranges.is_empty()).then_some(ranges)
}

fn selection_scope(text: &str, mut range: Range<usize>) -> Option<Range<usize>> {
    let slice = text.get(range.clone())?;
    // Multiline scopes include complete lines except a final column-one edge.
    if slice.contains('\n') {
        range.start = text[..range.start].rfind('\n').map_or(0, |pos| pos + 1);
        if slice.ends_with('\n') {
            range.end -= 1;
        } else {
            range.end += text[range.end..].find('\n').unwrap_or(text.len() - range.end);
        }
        if text[..range.end].ends_with('\r') {
            range.end -= 1;
        }
    }
    (!range.is_empty()).then_some(range)
}

// Monaco also accepts a whole match whose first or last character is itself a word separator.
fn whole_match(text: &str, range: &Range<usize>) -> bool {
    let sep = word_separator;
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    let matched = &text[range.clone()];
    (before.is_none_or(sep) || matched.chars().next().is_some_and(sep))
        && (after.is_none_or(sep) || matched.chars().next_back().is_some_and(sep))
}

/// Monaco preserves corresponding hyphenated or underscored words independently.
fn preserve_case(matched: &str, replacement: &str) -> String {
    if matched.is_empty() || replacement.is_empty() {
        return replacement.to_owned();
    }
    let has_segments = |separator| {
        let count = matched.matches(separator).count();
        count > 0 && count == replacement.matches(separator).count()
    };
    let separator = match (has_segments('-'), has_segments('_')) {
        (true, false) => Some('-'),
        (false, true) => Some('_'),
        _ => None,
    };
    if let Some(separator) = separator {
        return matched
            .split(separator)
            .zip(replacement.split(separator))
            .map(|(m, r)| preserve_case(m, r))
            .collect::<Vec<_>>()
            .join(&separator.to_string());
    }
    if matched.to_uppercase() == matched {
        return replacement.to_uppercase();
    }
    if matched.to_lowercase() == matched {
        return replacement.to_lowercase();
    }
    let first_match = matched.chars().next().unwrap();
    let mut chars = replacement.chars();
    let first = chars.next().unwrap();
    let mut value = if first_match.is_uppercase() {
        first.to_uppercase().to_string()
    } else if first_match.is_lowercase() {
        first.to_lowercase().to_string()
    } else {
        first.to_string()
    };
    value.push_str(chars.as_str());
    value
}

fn expand_replacement(captures: &Captures<'_, str>, template: &str, preserve: bool) -> String {
    let mut dynamic = false;
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    let mut case_ops = Vec::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some(op @ ('u' | 'U' | 'l' | 'L')) => {
                    chars.next();
                    case_ops.push(op);
                }
                _ => out.push(c),
            }
            continue;
        }
        if c != '$' {
            out.push(c);
            continue;
        }
        let index = match chars.peek().copied() {
            Some('$') => {
                chars.next();
                out.push('$');
                continue;
            }
            Some('&' | '0') => {
                dynamic = true;
                chars.next();
                0
            }
            Some(n @ '1'..='9') => {
                dynamic = true;
                chars.next();
                let mut index = n.to_digit(10).unwrap() as usize;
                if let Some(next) = chars.peek().and_then(|c| c.to_digit(10)) {
                    let both = index * 10 + next as usize;
                    if both < captures.len() {
                        chars.next();
                        index = both;
                    }
                }
                if index >= captures.len() {
                    out.push('$');
                    out.push(n);
                    case_ops.clear();
                    continue;
                }
                index
            }
            _ => {
                out.push(c);
                continue;
            }
        };
        if let Some(m) = captures.get(index) {
            let mut op = case_ops.iter().peekable();
            for ch in m.as_str().chars() {
                match op.peek().copied().copied() {
                    Some('u') => {
                        out.extend(ch.to_uppercase());
                        op.next();
                    }
                    Some('l') => {
                        out.extend(ch.to_lowercase());
                        op.next();
                    }
                    Some('U') => out.extend(ch.to_uppercase()),
                    Some('L') => out.extend(ch.to_lowercase()),
                    _ => out.push(ch),
                }
            }
        }
        case_ops.clear();
    }
    if preserve && !dynamic {
        preserve_case(captures.get(0).unwrap().as_str(), &out)
    } else {
        out
    }
}

struct SearchScopeRows(Vec<Range<usize>>);

impl LineDecorationProvider for SearchScopeRows {
    fn line_decorations(&self, visible: Range<usize>, _: &App) -> Vec<LineDecoration> {
        let amber: Hsla = rgb(0xe8c547).into();
        self.0.iter().flat_map(|rows| visible.start.max(rows.start)..visible.end.min(rows.end))
            .map(|row| LineDecoration::new(row).with_background(amber.alpha(34.0 / 255.0)))
            .collect()
    }
}

pub(super) struct PaintedMatches {
    last: Matches,
    body: RangeDecorationCollection,
    overview: OverviewRulerDecorationCollection,
    scope: LineDecorationCollection,
}

pub(super) fn paint(tab_id: &str, state: &Entity<EditorState>, matches: Matches, cx: &mut App) {
    let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[tab_id];
    // Updating decorations after typing or Cmd+E must not move the caret.
    // Opening Find seeds the query from the primary selection. Don't collapse
    // the other selections before the user can enable Find in Selection.
    let initial_multi = binding.find_marks.as_ref().is_none_or(|m| m.last.ranges.is_empty())
        && binding.selections.borrow().current(state.read(cx).selected_range()).len() > 1;
    let preserve_selection = binding.preserve_find_selection.replace(false) || initial_multi;
    match &binding.find_marks {
        Some(existing) if existing.last == matches => return,
        None if matches.ranges.is_empty() && matches.scope_rows.is_empty() => return,
        _ => {}
    }
    binding.minimap.set_matches(&matches.ranges);
    let (body, overview, scope) = if let Some(marks) = &binding.find_marks {
        (
            marks.body.clone(),
            marks.overview.clone(),
            marks.scope.clone(),
        )
    } else {
        state.update(cx, |s, cx| {
            (
                s.create_range_decorations_collection(vec![], cx),
                s.create_overview_ruler_decorations_collection(vec![], cx),
                s.create_line_decorations_collection(Rc::new(SearchScopeRows(Vec::new())), cx),
            )
        })
    };
    let amber: Hsla = rgb(0xe8c547).into();
    if !matches.scope_rows.is_empty() {
        scope.set_provider(Rc::new(SearchScopeRows(matches.scope_rows.clone())), cx);
    } else {
        scope.clear(cx);
    }
    // Keep the active match distinct even when the query field has the caret.
    let active: Hsla = rgb(0x6e9e8a).into();
    body.set(
        matches
            .ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                RangeDecoration::new(r.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(if i == matches.selected {
                        active.alpha(0.36)
                    } else {
                        amber.alpha(58.0 / 255.)
                    })
            })
            .collect(),
        cx,
    );
    overview.set(
        matches
            .ranges
            .iter()
            .cloned()
            .map(|r| OverviewRulerDecoration::new(r).with_color(amber.alpha(153.0 / 255.)))
            .collect(),
        cx,
    );
    if let Some(current) = matches.current().filter(|_| !preserve_selection) {
        cx.global::<CodeEditorRuntimeGlobal>().tabs[tab_id]
            .selections
            .borrow_mut()
            .clear();
        state.update(cx, |s, cx| s.set_selected_range(current.clone(), cx));
    }
    cx.global_mut::<CodeEditorRuntimeGlobal>()
        .tabs
        .get_mut(tab_id)
        .unwrap()
        .find_marks = Some(PaintedMatches {
        last: matches,
        body,
        overview,
        scope,
    });
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn mounted(key: &str, cx: &App) -> (Vec<Range<usize>>, Vec<Range<usize>>, Range<usize>) {
    let binding = &cx.global::<CodeEditorRuntimeGlobal>().tabs[key];
    let marks = binding
        .find_marks
        .as_ref()
        .expect("find decorations were installed");
    (
        marks.body.get_ranges(cx),
        marks.overview.get_ranges(cx),
        binding.entity.read(cx).selected_range(),
    )
}

#[cfg(test)]
#[path = "search_matches_tests.rs"]
mod tests;
