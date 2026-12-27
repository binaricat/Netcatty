//! Plan byte edits over complete lines, using the two-column tab stops of the file editor.
use super::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentMode {
    Toggle,
    Add,
    Remove,
}

fn indent(line: &str) -> usize {
    line.bytes()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count()
}

fn width(column: usize, byte: u8) -> usize {
    if byte == b'\t' {
        column + 2 - column % 2
    } else {
        column + 1
    }
}

pub fn comment_edits(
    text: &str,
    base: usize,
    prefix: &str,
    mode: CommentMode,
    mut emit: impl FnMut(Span, String),
) {
    let lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    let nonempty = lines.clone().filter(|l| indent(l) < l.len());
    let blanks = mode == CommentMode::Toggle && nonempty.clone().next().is_none();
    let remove = mode == CommentMode::Remove
        || (mode == CommentMode::Toggle
            && !blanks
            && nonempty.clone().all(|l| l[indent(l)..].starts_with(prefix)));
    let minimum = if remove {
        0
    } else {
        lines
            .filter(|l| blanks || indent(l) < l.len())
            .map(|l| l[..indent(l)].bytes().fold(0, width))
            .min()
            .unwrap_or(0)
            / 2
            * 2
    };
    let mut offset = base;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let col = indent(line);
        if remove {
            if let Some(rest) = line[col..].strip_prefix(prefix) {
                let at = offset + col;
                let end = at + prefix.len() + usize::from(rest.starts_with(' '));
                emit(at..end, String::new());
            }
        } else if blanks || col < line.len() {
            let mut visible = 0;
            let mut at = offset;
            for b in line[..col].bytes() {
                if visible >= minimum {
                    break;
                }
                visible = width(visible, b);
                at += 1;
            }
            emit(at..at, format!("{prefix} "));
        }
        offset += raw.len() + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comment_columns_align_tabs_spaces_and_skip_empty_force_operations() {
        let mut edits = Vec::new();
        comment_edits("\tfoo\r\n   bar\r\n", 10, "//", CommentMode::Add, |r, s| {
            edits.push((r, s))
        });
        assert_eq!(
            edits,
            [(11..11, "// ".to_string()), (18..18, "// ".to_string())]
        );
        for mode in [CommentMode::Add, CommentMode::Remove] {
            comment_edits("\t \r\n  ", 0, "#", mode, |_, _| {
                panic!("blank line changed")
            });
        }
    }
}
