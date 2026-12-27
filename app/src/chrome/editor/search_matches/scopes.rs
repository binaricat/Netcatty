use super::*;
/// Keep find's selected area attached to the text through user edits.
fn adjust(ranges: &mut [Range<usize>], old: &str, new: &str) {
    if old == new {
        return;
    }
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let suffix = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut shared = suffix;
    while !old.is_char_boundary(old.len() - shared) || !new.is_char_boundary(new.len() - shared) {
        shared -= 1;
    }
    let old_end = old.len() - shared;
    let new_end = new.len() - shared;
    let move_edge = |edge: usize, right: bool| {
        if edge < start || (!right && edge == start) {
            edge
        } else if edge >= old_end {
            new_end + (edge - old_end)
        } else if right {
            new_end
        } else {
            start
        }
    };
    for scope in ranges {
        *scope = move_edge(scope.start, false)..move_edge(scope.end, true);
    }
}

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

// None represents the whole document. An empty selection list, including
// one left after a deletion, must never turn into a whole-document replace.
pub(super) fn scope_segments(
    scope: Option<&[Range<usize>]>,
) -> impl Iterator<Item = Option<&Range<usize>>> {
    scope
        .is_none()
        .then_some(None)
        .into_iter()
        .chain(scope.into_iter().flatten().map(Some))
}

pub(super) fn normalize(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    // Monaco merges overlaps, but adjacent scopes remain separate regex inputs.
    ranges.sort_unstable_by_key(|r| (r.start, r.end));
    let mut result: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = result.last_mut().filter(|r| r.end > range.start) {
            last.end = last.end.max(range.end);
        } else {
            result.push(range);
        }
    }
    result
}

// Walk the text once even when thousands of cursors share a line.
pub(super) fn rows(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut row = 0;
    let mut offset = 0;
    let mut spans = Vec::with_capacity(ranges.len());
    for r in ranges {
        let (Some(before), Some(within)) = (text.get(offset..r.start), text.get(r.clone())) else {
            continue;
        };
        row += before.bytes().filter(|b| *b == b'\n').count();
        let first = row;
        row += within.bytes().filter(|b| *b == b'\n').count();
        spans.push(first..row + 1);
        offset = r.end;
    }
    normalize(spans)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct History(Vec<(u64, Arc<[Range<usize>]>)>);

fn revision(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl History {
    fn remember(&mut self, text: &str, scope: &[Range<usize>]) {
        let id = revision(text);
        self.0.retain(|(key, _)| *key != id);
        if self.0.len() >= 32 {
            self.0.remove(0);
        }
        self.0.push((id, scope.into()));
    }
}

impl DocumentFind {
    pub(in crate::chrome::editor) fn track_scope(
        &mut self,
        scope: &mut Option<Vec<Range<usize>>>,
        old: &str,
        new: &str,
        edits: &[netcatty_editor_core::scope_edits::Edit],
    ) {
        let Some(ranges) = scope else { return };
        if old == new {
            return;
        }
        let history = &mut self.scope_history;
        let key = revision(new);
        let restored = history
            .0
            .iter()
            .find(|(id, _)| *id == key)
            .map(|(_, r)| r.to_vec());
        history.remember(old, ranges);
        if let Some(saved) = restored {
            *ranges = saved;
        } else {
            // IME commits can report the whole buffer as a single replacement.
            // Narrow those to the changed text to avoid swallowing unrelated hits.
            let snapshot = matches!(edits, [edit] if edit.start == 0 && edit.old_end == old.len());
            if snapshot
                || !netcatty_editor_core::scope_edits::rebase(ranges, edits, old.len(), new.len())
            {
                adjust(ranges, old, new);
            }
            *ranges = normalize(std::mem::take(ranges));
        }
    }
}

impl CodeEditorState {
    // GPUI undo publishes the entire previous text, not the individual edits.
    // Retain the small scope snapshots needed to recover untouched gaps.
    pub(super) fn remember_scope_change(
        &mut self,
        content: &str,
        updated: Option<&[Range<usize>]>,
    ) {
        let Some(updated) = updated else { return };
        let Some((find, text, Some(scope))) = self.searched_document() else {
            return;
        };
        if text == content {
            return;
        }
        let mut history = find.scope_history.clone();
        history.remember(text, scope);
        history.remember(content, updated);
        if let Some(find) = self.find_mut() {
            find.scope_history = history;
        }
    }
}

impl CodeEditorState {
    pub(crate) fn apply_mounted(&mut self, action: EditorAction, cx: &App) {
        let key = match &action {
            EditorAction::UpdateContent { tab_id, .. } => Some(tab_id.clone()),
            EditorAction::UpdateModalContent { .. } => self
                .modal
                .as_ref()
                .map(|m| format!("modal-{}", m.instance_id)),
            _ => None,
        };
        let edits = key
            .and_then(|key| {
                let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(&key)?;
                Some(binding.pending_edits.take())
            })
            .unwrap_or_default();
        self.apply_with_edits(action, &edits);
    }
}
