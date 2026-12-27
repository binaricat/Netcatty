use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

/// Cmd/Ctrl+D expands an empty caret first, then adds one more match.
/// Cmd/Ctrl+Shift+L uses the same literal query for all the selections.
pub(in crate::chrome::editor) fn select_occurrence(
    key: &str,
    options: &DocumentFind,
    scope: Option<&[Range<usize>]>,
    stroke: &Keystroke,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let primary = Modifiers::secondary_key(cx);
    let key_name = stroke.key.as_str();
    let all = key_name.eq_ignore_ascii_case("l")
        && stroke.modifiers
            == (Modifiers {
                shift: true,
                ..primary
            });
    let change = key_name.eq_ignore_ascii_case("f2") && stroke.modifiers == primary;
    if !all && !change && !(stroke.modifiers == primary && key_name.eq_ignore_ascii_case("d")) {
        return false;
    }
    let Some(binding) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
    else {
        return false;
    };
    let editor = binding.entity.clone();
    let focused = editor.focus_handle(cx).is_focused(window);
    let field = !focused
        && options.find_open
        && [&binding.find_field, &binding.replace_field]
            .into_iter()
            .filter_map(|f| f.as_ref()?.upgrade())
            .any(|f| f.focus_handle(cx).is_focused(window));
    if !focused && !(field && all) || change && !editor.read(cx).is_editable() {
        return false;
    }
    let all = all || change;
    let skip = !all
        && binding
            .skip_prefix
            .take()
            .is_some_and(|deadline| cx.background_executor().now() < deadline);
    if all && options.find_open && !options.find_query.is_empty() && (field || options.find_regex) {
        select_matches(key, options, scope, SelectFrom::Occurrence, window, cx);
        return true;
    }
    let state = editor.read(cx);
    let text = state.value();
    let mut selected = state.selected_range();
    let selections = binding.selections.clone();
    let current = selections.borrow().current(selected.clone());
    if !all && !skip {
        if let Some(expanded) = netcatty_editor_core::occurrences::expand_mixed(
            &text,
            &current,
            options.find_case_sensitive,
        ) {
            if expanded != current {
                editor.update(cx, |s, cx| comment_selections::restore(s, &expanded, cx));
                selections.borrow_mut().set(expanded);
            }
            return true;
        }
    }
    let word = (selected.is_empty() && current.len() == 1)
        || binding.occurrence_word.as_ref() == Some(&selected);
    if selected.is_empty() {
        selected = word_at_caret(&text, selected.start);
        if selected.is_empty() {
            return true;
        }
        selections.borrow_mut().clear();
        editor.update(cx, |s, cx| s.set_selected_range(selected.clone(), cx));
        if !all {
            cx.global_mut::<CodeEditorRuntimeGlobal>()
                .tabs
                .get_mut(key)
                .unwrap()
                .occurrence_word = Some(selected);
            return true;
        }
    }
    let find = DocumentFind {
        find_query: text[selected.clone()].to_owned(),
        find_case_sensitive: word || options.find_case_sensitive,
        find_whole_word: word || options.find_whole_word,
        ..Default::default()
    };
    if all {
        select_matches(key, &find, scope, SelectFrom::Occurrence, window, cx);
    } else {
        // A literal match cannot overlap the current selection. Wrap at EOF.
        let last = current.last().unwrap_or(&selected);
        let next = find
            .match_ranges(&text[last.end..], None, 1)
            .into_iter()
            .next()
            .map(|r| r.start + last.end..r.end + last.end)
            .or_else(|| {
                find.match_ranges(&text[..last.start], None, 1)
                    .into_iter()
                    .next()
            });
        if let Some(hit) = next {
            if skip {
                let mut kept = current;
                kept.pop();
                if !kept.contains(&hit) {
                    kept.push(hit);
                }
                editor.update(cx, |s, cx| comment_selections::restore(s, &kept, cx));
                selections.borrow_mut().set(kept);
            } else {
                selections.borrow_mut().add(selected, hit.clone());
                editor.update(cx, |s, cx| s.add_selection(hit, cx));
            }
        }
    }
    let active = editor.read(cx).selected_range();
    cx.global_mut::<CodeEditorRuntimeGlobal>()
        .tabs
        .get_mut(key)
        .unwrap()
        .occurrence_word = word.then_some(active);
    true
}

enum SelectFrom {
    FindWidget,
    Occurrence,
}

/// Alt+Enter in Monaco's find widget also returns focus on an empty result.
pub(in crate::chrome::editor) fn select_all(
    key: &str,
    find: &DocumentFind,
    scope: Option<&[Range<usize>]>,
    window: &mut Window,
    cx: &mut App,
) {
    select_matches(key, find, scope, SelectFrom::FindWidget, window, cx);
}

fn select_matches(
    key: &str,
    find: &DocumentFind,
    scope: Option<&[Range<usize>]>,
    source: SelectFrom,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(editor) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(key))
        .map(|b| b.entity.clone())
    else {
        return;
    };
    let selections = cx.global::<CodeEditorRuntimeGlobal>().tabs[key]
        .selections
        .clone();
    editor.update(cx, |editor, cx| {
        // Monaco defaults to 10,000 cursors. Avoid allocating one per byte in large files.
        let mut hits = find.match_ranges(&editor.value(), scope, 10_000);
        if hits.is_empty() {
            if matches!(source, SelectFrom::FindWidget) {
                editor.focus(window, cx);
            }
            return;
        }
        let current = editor.selected_range();
        match source {
            SelectFrom::FindWidget => {
                // FindModel.selectAllMatches keeps an exact match primary,
                // leaving every other selection in document order.
                if let Some(index) = hits.iter().position(|hit| *hit == current) {
                    hits[..=index].rotate_right(1);
                }
            }
            SelectFrom::Occurrence => {
                if let Some(index) = hits
                    .iter()
                    .position(|hit| hit.start <= current.end && current.start <= hit.end)
                {
                    hits.swap(0, index);
                }
            }
        }
        comment_selections::restore(editor, &hits, cx);
        selections.borrow_mut().set(hits);
        editor.focus(window, cx);
    });
}
