use super::*;
use crate::chrome::vault::known_hosts::LiveTextCallback;
use gpui_kit::base::text::editor_host::{parse_markdown, BlockNode, Span};
use netcatty_ui::markdown_editor::{BlockEditorModel, DocumentRef};

mod fence_spelling;

// Each editor owns its callback. Keep the original spelling (including [X])
// through toggles and undo. Rebase after a verified text edit.
pub(super) fn preserve_markers(
    source: SharedString,
    body_key: SharedString,
    change: LiveTextCallback,
    window: &mut Window,
) -> LiveTextCallback {
    let owner = window.window_handle().window_id();
    let fences = std::rc::Rc::new(std::cell::OnceCell::new());
    if source.contains("$$") || source.contains("```") || source.contains("~~~") {
        let initial = source.clone();
        let key = body_key.clone();
        let capture = fences.clone();
        window.on_next_frame(move |_, cx| {
            if let Some(ed) = get_block_editor_entity(owner, &key, cx) {
                if let Some(map) = fence_spelling::FenceSpelling::capture(initial, ed.read(cx).model()) {
                    let _ = capture.set(map);
                }
            }
        });
    }
    let original = std::cell::Cell::new(Some(source));
    std::rc::Rc::new(move |mut value, window, cx| {
        let editor = fences.get().and_then(|map| {
            get_block_editor_entity(owner, &body_key, cx).map(|ed| (map, ed))
        });
        let bound = editor.as_ref().map(|(map, ed)| (*map, ed.read(cx).model()));
        // A deferred subscription can run after the next keystroke. Do not
        // apply the next revision's block IDs to an obsolete source string.
        if bound.is_some_and(|(_, model)| model.source() != value) {
            return;
        }
        let raw = original.take().filter(|raw| {
            raw.contains("$$") || raw.contains('[') || raw.contains("```") || raw.contains("~~~")
        });
        // When code blocks moved, the same sequence of canonical strings
        // can represent different source markers. Only IDs disambiguate it.
        let same_order = bound.is_none_or(|(map, model)| map.same_order(model));
        if let Some(raw) = raw.filter(|_| same_order) {
            if let Some(updated) = marker_edit(&raw, &value) {
                original.set(Some(raw));
                return change(updated, window, cx);
            }
            if let Some(updated) = line_edit(&raw, &value) {
                original.set(Some(updated.clone().into()));
                return change(updated, window, cx);
            }
        }
        if let Some((map, model)) = bound {
            if let Some(updated) = map.restore(model, &value) {
                if same_order {
                    original.set(Some(updated.clone().into()));
                }
                value = updated;
            }
        }
        change(value, window, cx);
    })
}

// Only splice an unambiguous, verbatim line. The editor may have normalized
// unrelated list separators, fence spelling and line endings in its source.
fn line_edit(raw: &str, value: &str) -> Option<String> {
    let before = BlockEditorModel::from_markdown(raw, Default::default()).ok()?.source();
    let mut lines = before.split('\n');
    let mut edited = value.split('\n');
    let (old, new) = lines.by_ref().zip(edited.by_ref()).find(|(a, b)| a != b)?;
    if old.is_empty() || !lines.eq(edited) {
        return None;
    }
    let mut matches = raw.lines().filter(|line| *line == old);
    let line = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let at = raw.substr_range(line)?.start;
    let mut next = raw.to_owned();
    next.replace_range(at..at + old.len(), new);
    (BlockEditorModel::from_markdown(&next, Default::default()).ok()?.source() == value)
        .then_some(next)
}

fn marker_edit(raw: &str, value: &str) -> Option<String> {
    let spans = Markers::parse(raw)?;
    if spans.tasks.is_empty() && spans.code.is_empty() {
        return None;
    }
    let mut next = raw.to_owned();
    let canonical = Markers::parse(value)?;
    if spans.tasks.len() != canonical.tasks.len() || spans.code.len() != canonical.code.len() {
        return None;
    }
    for (old, new) in spans.tasks.into_iter().zip(canonical.tasks) {
        let (old, new) = (old?, new?);
        let byte = match (raw.get(old.start..old.end)?, value.get(new.start..new.end)?) {
            ("[ ]", "[x]") => "x",
            ("[x]" | "[X]", "[ ]") => " ",
            ("[ ]", "[ ]") | ("[x]" | "[X]", "[x]") => continue,
            _ => return None,
        };
        next.replace_range(old.start + 1..old.start + 2, byte);
    }
    // Pair by parser order, never by code text. Work backwards so offsets
    // remain valid across multiple language changes, undo and redo.
    for ((span, old), (_, new)) in spans.code.into_iter().zip(canonical.code).rev() {
        if old == new {
            continue;
        }
        let span = span?;
        let line = raw.get(span.start..span.end)?.lines().next()?;
        let marker = line.chars().next()?;
        let info = line.trim_start_matches(marker);
        if !matches!(marker, '`' | '~') || line.len() - info.len() < 3 {
            return None;
        }
        let token = info.trim_start().split_whitespace().next().unwrap_or_default();
        if token != old.as_deref().unwrap_or_default() {
            return None;
        }
        let start = span.start + line.len() - info.trim_start().len();
        next.replace_range(start..start + token.len(), new.as_deref().unwrap_or_default());
    }
    (BlockEditorModel::from_markdown(&next, Default::default())
        .ok()?
        .source()
        == value)
        .then_some(next)
}

// BlockEditor puts the caret in the clicked leaf even when read-only. Its IME
// bounds give us the first line after wrapping, indentation and scrolling.
pub(super) fn toggle_task(
    editor: &mut BlockEditorState,
    source: &str,
    original: Option<&str>,
    click: &MouseClickEvent,
    window: &mut Window,
    cx: &mut Context<BlockEditorState>,
) -> Option<String> {
    if !editor.selection().is_collapsed()
        || click.down.modifiers.shift
        || click.down.button != MouseButton::Left
    {
        return None;
    }
    let caret = editor.model().caret()?;
    let leaf = caret.block;
    let block = editor.model().document().block(leaf)?;
    let item = block.parent()?;
    let BlockKind::ListItem {
        checked: Some(checked),
    } = item.kind()
    else {
        return None;
    };
    if item.children().next()?.id() != leaf {
        return None;
    }
    let end = block.text()?.encode_utf16().count();
    let line = editor.bounds_for_range(0..0, Bounds::default(), window, cx)?;
    let last = editor.bounds_for_range(end..end, Bounds::default(), window, cx)?;
    // Live's mouse-down already owns the first 28px. Only extend that
    // region to the remaining visual lines of this exact leaf.
    let top = if editor.is_readonly() {
        line.top()
    } else {
        line.top() + px(28.)
    };
    let hit = |p: Point<Pixels>| {
        p.x >= line.left() - px(28.) && p.x < line.left() && p.y >= top && p.y < last.bottom()
    };
    if !hit(click.down.position) || !hit(click.up.position) {
        return None;
    }
    if !editor.is_readonly() {
        editor.set_task_checked(leaf, !checked, cx);
        return None;
    }
    let next = toggled_source(editor.model().document(), leaf, source, original?)?;
    // set_source resets the caret to the document start. A pending reveal
    // from mouse-down would otherwise scroll away from the checked item.
    let index = editor
        .model()
        .document()
        .leaves()
        .position(|b| b.id() == leaf)?;
    editor.set_source(&next, cx).ok()?;
    let target = editor
        .model()
        .document()
        .leaves()
        .nth(index)
        .map(|b| b.id());
    if let Some(id) = target {
        let _ = editor.set_selection(
            BlockSelection::caret(BlockPosition::new(id, caret.offset)),
            cx,
        );
    }
    Some(next)
}

#[derive(Default)]
struct Markers {
    tasks: Vec<Option<Span>>,
    code: Vec<(Option<Span>, Option<SharedString>)>,
}

impl Markers {
    fn parse(source: &str) -> Option<Self> {
        let mut out = Self::default();
        markers(&parse_markdown(source, Default::default()).ok()?, &mut out);
        Some(out)
    }
}

fn markers(nodes: &[BlockNode], out: &mut Markers) {
    for node in nodes {
        if let BlockNode::ListItem {
            checked: Some(_),
            task_marker,
            ..
        } = node
        {
            out.tasks.push(*task_marker);
        }
        match node {
            BlockNode::CodeBlock(block) => out.code.push((node.span(), block.lang())),
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => markers(children, out),
            _ => {}
        }
    }
}

// The editor retains task IDs but serializes canonical Markdown. Recover the
// original marker spans with its own parser so only the check byte changes.
fn toggled_source(
    doc: DocumentRef<'_>,
    target: BlockId,
    source: &str,
    original: &str,
) -> Option<String> {
    let tasks = doc.leaves().filter_map(|leaf| {
        let item = leaf.parent()?;
        let BlockKind::ListItem {
            checked: Some(checked),
        } = item.kind()
        else {
            return None;
        };
        (item.children().next()?.id() == leaf.id()).then_some((leaf.id(), checked))
    });
    let mut spans = Markers::parse(source)?.tasks.into_iter();
    let mut change = None;
    for (id, checked) in tasks {
        let span = spans.next()??;
        match (source.get(span.start..span.end)?, checked) {
            ("[ ]", false) | ("[x]" | "[X]", true) => {}
            _ => return None,
        }
        if id == target {
            change = Some((span.start + 1, checked));
        }
    }
    if spans.next().is_some() {
        return None;
    }
    let (at, checked) = change?;
    let mut next = source.to_owned();
    // Read-only edits never shift byte offsets within this editor.
    let mark = if original.as_bytes().get(at) == Some(&b'X') {
        "X"
    } else {
        "x"
    };
    next.replace_range(at..at + 1, if checked { " " } else { mark });
    Some(next)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_live_toggle_preserves_raw_text_but_never_drops_edits() {
    let raw = "β\r\n\r\n* [X] same\r\n\r\n* [ ] same\r\n";
    let canonical = |s: &str| {
        BlockEditorModel::from_markdown(s, Default::default())
            .unwrap()
            .source()
    };
    let next = raw.replace("[ ]", "[x]");
    assert_eq!(marker_edit(raw, &canonical(&next)), Some(next));
    assert_eq!(marker_edit(raw, &canonical(raw)), Some(raw.to_owned()));
    assert_eq!(marker_edit(raw, &canonical(&raw.replace("β", "γ"))), None);
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_typing_preserves_unedited_task_and_fence_bytes() {
    for raw in [
        "Intro beta\n\n- [ ] first\n- [X] second\n\n\nEnd\n",
        "Intro beta\r\n\r\n* [ ] first\r\n* [x] second\r\n\r\nEnd",
        "```bash\necho first\n```\n\n```rust\nIntro beta\n```\n\nEnd\n",
    ] {
        let mut previous = raw.to_owned();
        for text in ["betaz", "betazβ", "beta"] {
            let expected = raw.replace("beta", text);
            let canonical = BlockEditorModel::from_markdown(&expected, Default::default()).unwrap().source();
            assert_eq!(line_edit(&previous, &canonical).as_deref(), Some(expected.as_str()));
            previous = expected;
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_language_preserves_source_outside_the_info_token() {
    for ending in ["", "\n", "\r\n", "\n\n\n"] {
        let raw = format!("```bash\r\nsame\r\n```\r\n\r\nβ\r\n\r\n~~~~ python\r\nsame\r\n~~~~\r\n\r\nEnd{ending}");
        let next = raw.replace("python", "rust");
        let canonical = BlockEditorModel::from_markdown(&next, Default::default()).unwrap().source();
        assert_eq!(marker_edit(&raw, &canonical), Some(next));
        assert_eq!(marker_edit(&raw, &canonical.replace("End", "Edited")), None);
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn notes_reading_changes_only_the_clicked_marker() {
    let src = "β Memory<1GB\r\n\r\n- [ ] same\r\n\r\n```\r\n- [ ] same\r\n```\r\n\r\n<!--\r\n- [ ] same\r\n-->\r\n\r\n> * [X] same\r\n\r\n1. [ ] same  ";
    let model = BlockEditorModel::from_markdown(src, Default::default()).unwrap();
    let ids: Vec<_> = model
        .document()
        .leaves()
        .filter(|b| b.text().map(str::trim_end) == Some("same"))
        .map(|b| b.id())
        .collect();
    assert_eq!(ids.len(), 3);
    for (id, expected) in ids.iter().zip([
        src.replacen("[ ]", "[x]", 1),
        src.replace("[X]", "[ ]"),
        src.replace("1. [ ]", "1. [x]"),
    ]) {
        assert_eq!(
            toggled_source(model.document(), *id, src, src),
            Some(expected)
        );
    }
    assert_eq!(
        toggled_source(model.document(), ids[0], "- [ ] same", src),
        None
    );
}

#[cfg(test)]
mod fence_tests;

// The block projection deliberately omits Markdown delimiters. Read only
// parser-confirmed math spans; a literal $$ within a code block is ordinary text.
pub(super) fn dollar_blocks(
    source: &str,
    model: &BlockEditorModel,
) -> HashMap<BlockId, (SharedString, SharedString)> {
    let mut result = HashMap::new();
    if !source.contains("$$") {
        return result;
    }
    let Some(parsed) = Markers::parse(source) else { return result };
    let blocks = model.document().leaves().filter(|b| b.kind() == BlockKind::CodeBlock);
    if blocks.count() != parsed.code.len() {
        return result;
    }
    let blocks = model.document().leaves().filter(|b| b.kind() == BlockKind::CodeBlock);
    for (block, (span, language)) in blocks.zip(parsed.code) {
        let Some(span) = span else { continue };
        let Some(raw) = source.get(span.start..span.end) else { continue };
        if language.is_some() || !raw.starts_with("$$") {
            continue;
        }
        let first = raw.lines().next().unwrap_or_default();
        let last = raw.lines().next_back().filter(|s| s.trim_start().starts_with("$$") && raw.contains('\n')).unwrap_or_default();
        result.insert(block.id(), (first.to_owned().into(), last.to_owned().into()));
    }
    result
}
