//! Line operations for the active SFTP or local document, not the find fields.
use super::*;
use netcatty_editor_core::line_ops::{
    delete_to_line_edge, edit, paste_edit, whole_lines, LineEdge, LineOperation,
    WholeLineOperation,
};

mod cursor_history;
pub(super) use cursor_history::CursorHistory;

enum Navigation {
    Jump,
    Expand,
    LineEnds,
}

enum Command {
    Move(LineOperation),
    Whole(WholeLineOperation),
    Join,
    DeleteEdge(LineEdge),
    Trim,
    Paste(String, LineEnding),
    Complete(String),
}

// Primary+Enter already has an input action. Catch these shortcuts before
// keymap resolution, but only for a focused, editable code surface.
pub(super) fn bind(
    document: &str,
    editor: &Entity<EditorState>,
    window: &mut Window,
    cx: &mut App,
) {
    let owner = window.window_handle();
    window.use_keyed_state(("file-whole-lines", editor.entity_id()), cx, |_, cx| {
        let document = document.to_owned();
        cx.intercept_keystrokes(move |event, w, cx| {
            let key = &event.keystroke;
            let mut primary = Modifiers::secondary_key(cx);
            primary.shift = key.modifiers.shift;
            if owner != w.window_handle() || key.modifiers != primary {
                return;
            }
            let op = match (key.key.as_str(), primary.shift) {
                ("enter", true) => WholeLineOperation::Before,
                ("enter", false) => WholeLineOperation::After,
                ("k" | "K", true) => WholeLineOperation::Delete,
                _ => return,
            };
            if apply(&document, w, cx, Command::Whole(op)) {
                w.prevent_default();
                cx.stop_propagation();
            }
        })
    });
}

pub(super) fn handle(document: &str, key: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let m = key.modifiers;
    let mut primary = Modifiers::secondary_key(cx);
    primary.shift = m.shift;
    if cfg!(target_os = "macos")
        && m == (Modifiers {
            control: true,
            ..Default::default()
        })
        && key.key.eq_ignore_ascii_case("j")
    {
        return apply(document, window, cx, Command::Join);
    }
    if m == primary {
        match (key.key.as_str(), m.shift) {
            ("u" | "U", false) => return CursorHistory::undo(document, window, cx),
            ("l" | "L", false) => return navigate(document, Navigation::Expand, window, cx),
            ("\\" | "|" | "backslash", true) => {
                return navigate(document, Navigation::Jump, window, cx)
            }
            _ => {}
        }
    }
    if m == (Modifiers {
        alt: true,
        shift: true,
        ..Default::default()
    }) && key.key.eq_ignore_ascii_case("i")
    {
        return navigate(document, Navigation::LineEnds, window, cx);
    }
    if !m.alt || m.platform || m.function || m.control != (cfg!(target_os = "linux") && m.shift) {
        return false;
    }
    let operation = match (key.key.as_str(), m.shift) {
        ("up", false) => LineOperation::MoveUp,
        ("down", false) => LineOperation::MoveDown,
        ("up", true) => LineOperation::CopyUp,
        ("down", true) => LineOperation::CopyDown,
        _ => return false,
    };
    apply(document, window, cx, Command::Move(operation))
}

// Unlike edits these commands are also available in read-only documents.
fn navigate(document: &str, op: Navigation, window: &mut Window, cx: &mut App) -> bool {
    let Some(tab) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(document))
    else {
        return false;
    };
    let entity = tab.entity.clone();
    let selections = tab.selections.clone();
    if !entity.focus_handle(cx).is_focused(window) {
        return false;
    }
    let state = entity.read(cx);
    let ranges = selections.borrow().current(state.selected_range());
    let next = match op {
        Navigation::Jump => {
            let mut seen = std::collections::HashSet::new();
            ranges
                .iter()
                .map(|range| tab.brackets.jump(range.start, &tab.minimap))
                .filter(|offset| seen.insert(*offset))
                .map(|offset| offset..offset)
                .collect()
        }
        Navigation::LineEnds => {
            netcatty_editor_core::line_ops::cursors_at_line_ends(&state.value(), &ranges)
                .unwrap_or_default()
        }
        Navigation::Expand => {
            let Some(expanded) =
                netcatty_editor_core::line_ops::expand_line_selections(&state.value(), &ranges)
            else {
                return false;
            };
            expanded
        }
    };
    if next.is_empty() {
        return true;
    }
    entity.update(cx, |state, cx| {
        state.dismiss_completion_overlay(cx);
        comment_selections::restore(state, &next, cx);
    });
    selections.borrow_mut().set(next);
    true
}

pub(super) fn paste(document: &str, ending: LineEnding, window: &mut Window, cx: &mut App) {
    let Some(tab) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(document))
    else {
        return;
    };
    if !tab.entity.focus_handle(cx).is_focused(window) || !tab.entity.read(cx).is_editable() {
        return;
    }
    let Some(value) = cx.read_from_clipboard().and_then(|c| c.text()) else {
        return;
    };
    if !value.contains(['\r','\n']) {
        return;
    }
    if apply(document, window, cx, Command::Paste(value, ending)) {
        cx.stop_propagation();
        window.prevent_default();
    }
}

pub(super) fn complete(document: &str, label: String, window: &mut Window, cx: &mut App) -> bool {
    apply(document, window, cx, Command::Complete(label))
}

pub(super) fn delete_edge_shortcut(key: &Keystroke) -> Option<LineEdge> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    if key.modifiers
        == (Modifiers {
            platform: true,
            ..Default::default()
        })
    {
        return match key.key.as_str() {
            "backspace" => Some(LineEdge::Start),
            "delete" => Some(LineEdge::End),
            _ => None,
        };
    }
    (key.modifiers
        == (Modifiers {
            control: true,
            ..Default::default()
        })
        && key.key.eq_ignore_ascii_case("k"))
    .then_some(LineEdge::End)
}

pub(super) fn delete_edge(
    document: &str,
    edge: LineEdge,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    apply(document, window, cx, Command::DeleteEdge(edge))
}

pub(super) fn trim(document: &str, window: &mut Window, cx: &mut App) {
    apply(document, window, cx, Command::Trim);
}

struct ProtectedWhitespace;
impl gpui_kit::component::input::HighlightStyleResolver for ProtectedWhitespace {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        matches!(
            name.split('.').next()?,
            "string" | "regexp" | "regex" | "character"
        )
        .then(|| HighlightStyle {
            color: Some(rgb(0xff0000).into()),
            ..Default::default()
        })
    }
}

fn apply(document: &str, window: &mut Window, cx: &mut App, command: Command) -> bool {
    let Some(tab) = cx
        .try_global::<CodeEditorRuntimeGlobal>()
        .and_then(|g| g.tabs.get(document))
    else {
        return false;
    };
    let entity = tab.entity.clone();
    let map = tab.minimap.clone();
    let selections = tab.selections.clone();
    if !entity.focus_handle(cx).is_focused(window) {
        return false;
    }
    entity.update(cx, |state, cx| {
        if !state.is_editable() {
            return false;
        }
        let ranges = selections.borrow().current(state.selected_range());
        if matches!(command, Command::Complete(_)) && ranges.len() < 2 {
            return false;
        }
        let text = state.value();
        let reversed = state.is_selection_reversed();
        let change = match command {
            Command::DeleteEdge(edge) => delete_to_line_edge(&text, &ranges, edge),
            Command::Join => netcatty_editor_core::line_ops::join_lines(&text, &ranges),
            Command::Trim => map.with_parser(|parser| {
                // Bound the syntax query even on a large document. Trim candidates arrive in order.
                let mut end = 0;
                let mut runs = Vec::new();
                netcatty_editor_core::line_ops::trim_trailing(&text, &ranges, |at| {
                    let Some(parser) = parser else { return false };
                    if at >= end {
                        let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
                        // Keep a giant unparsed row intact rather than trim a possible literal.
                        if at - start > 32768 {
                            return true;
                        }
                        end = text.floor_char_boundary((at + 32768).min(text.len()));
                        runs = parser.styles(&(start..end), &ProtectedWhitespace);
                    }
                    runs.get(runs.partition_point(|(span, _)| span.end <= at))
                        .is_some_and(|(span, style)| span.contains(&at) && style.color.is_some())
                })
            }),
            Command::Move(op) => edit(&text, &ranges, op),
            Command::Whole(op) => whole_lines(&text, &ranges, reversed, op),
            Command::Complete(label) => netcatty_editor_core::word_suggestions::complete(
                &text,
                &ranges,
                state.cursor(),
                &label,
            ),
            Command::Paste(value, ending) => {
                let Some(edit) = paste_edit(&text, &ranges, &value, ending) else {
                    return false;
                };
                Some(edit)
            }
        };
        let Some(change) = change else { return true };
        state.dismiss_completion_overlay(cx);
        let changed = text[change.range.clone()] != change.replacement;
        if changed {
            state.set_selected_range(change.range, cx);
            state.replace(change.replacement, window, cx);
        }
        if change.selections.len() == 1 {
            state.set_selected_range_with_direction(change.selections[0].clone(), reversed, cx);
        } else {
            comment_selections::restore(state, &change.selections, cx);
        }
        if changed {
            selections
                .borrow_mut()
                .record(&text, &state.value(), ranges, change.selections);
        } else {
            selections.borrow_mut().set(change.selections);
        }
        true
    })
}
