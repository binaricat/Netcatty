//! Monaco line commands. Byte positions in the editor, UTF-16 columns when
//! projecting the old cursor onto another line after a delete.
use super::{content_end, line_end, line_start, LineEdit, Span};

#[derive(Clone, Copy)]
pub enum WholeLineOperation {
    Delete,
    Before,
    After,
}

pub fn whole_lines(
    text: &str,
    ranges: &[Span],
    reversed: bool,
    op: WholeLineOperation,
) -> Option<LineEdit> {
    let mut rows = Vec::new();
    for (i, s) in ranges.iter().enumerate() {
        text.get(s.clone())?;
        let active = if i == 0 && reversed { s.start } else { s.end };
        let row = line_start(text, active);
        if matches!(op, WholeLineOperation::Delete) {
            let end = if !s.is_empty() && text[..s.end].ends_with('\n') {
                s.end - 1
            } else {
                s.end
            };
            rows.push((
                line_start(text, s.start),
                line_start(text, end),
                text[row..active].encode_utf16().count(),
            ));
        } else {
            rows.push((row, row, i));
        }
    }
    rows.sort_by_key(|r| (r.0, r.1));
    if matches!(op, WholeLineOperation::Delete) {
        delete(text, rows)
    } else {
        insert(text, rows, matches!(op, WholeLineOperation::Before))
    }
}

fn project(text: &str, row: usize, mut column: usize) -> usize {
    let line = &text[row..line_end(text, row)];
    let mut at = row;
    for ch in line[..content_end(line)].chars() {
        if column < ch.len_utf16() {
            break;
        }
        column -= ch.len_utf16();
        at += ch.len_utf8();
    }
    at
}

fn delete(text: &str, rows: Vec<(usize, usize, usize)>) -> Option<LineEdit> {
    if text.is_empty() {
        return None;
    }
    let mut groups: Vec<(usize, usize, usize)> = Vec::new();
    for (row, end, column) in rows {
        if let Some(previous) = groups.last_mut() {
            if row <= line_end(text, previous.1) {
                previous.1 = previous.1.max(end);
                continue;
            }
        }
        groups.push((row, end, column));
    }
    let mut start = None;
    let mut prev = 0;
    let mut removed = 0;
    let mut replacement = String::new();
    let mut selections = Vec::new();
    for (row, last, column) in groups {
        let end = line_end(text, last);
        let (from, caret) = if text[last..end].ends_with('\n') {
            (row, project(text, end, column) - removed - (end - row))
        } else if row == 0 {
            (0, 0)
        } else {
            // Last line consumes the separator *before* it.
            let before = line_start(text, row - 1);
            (
                before + content_end(&text[before..row]),
                project(text, before, column) - removed,
            )
        };
        if start.is_some() {
            replacement.push_str(&text[prev..from]);
        } else {
            start = Some(from);
        }
        removed += end - from;
        prev = end;
        selections.push(caret..caret);
    }
    selections.dedup();
    Some(LineEdit {
        range: start?..prev,
        replacement,
        selections,
    })
}

fn insert(text: &str, mut rows: Vec<(usize, usize, usize)>, before: bool) -> Option<LineEdit> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    rows.dedup_by_key(|r| r.0);
    let mut start = None;
    let mut prev = 0;
    let mut replacement = String::new();
    let mut cursors = Vec::new();
    for (row, _, index) in rows {
        let first = before && row == 0;
        let (at, indent) = if first {
            (0, "")
        } else {
            let src = if before {
                line_start(text, row - 1)
            } else {
                row
            };
            let line = &text[src..line_end(text, src)];
            (
                src + content_end(line),
                &line[..line.len() - line.trim_start_matches([' ', '\t']).len()],
            )
        };
        if start.is_some() {
            replacement.push_str(&text[prev..at]);
        }
        let base = *start.get_or_insert(at);
        replacement.push_str(eol);
        replacement.push_str(indent);
        let caret = if first { 0 } else { base + replacement.len() };
        cursors.push((index, caret..caret));
        prev = at;
    }
    cursors.sort_by_key(|c| c.0);
    Some(LineEdit {
        range: start?..prev,
        replacement,
        selections: cursors.into_iter().map(|c| c.1).collect(),
    })
}

#[cfg(test)]
#[path = "whole_lines_tests.rs"]
mod tests;
