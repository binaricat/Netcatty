use super::{edit, LineOperation::*};

#[test]
fn lines_keep_utf8_offsets_crlf_and_the_monaco_copy_direction() {
    let original = "文🐾\r\nriver\r\nend";
    let mut text = original.to_owned();
    let mut selected = vec![11..11];
    for (command, expected, point) in [
        (MoveUp, "river\r\n文🐾\r\nend", 2),
        (CopyDown, "river\r\nriver\r\n文🐾\r\nend", 9),
        (MoveDown, "river\r\n文🐾\r\nriver\r\nend", 18),
        (CopyUp, "river\r\n文🐾\r\nriver\r\nriver\r\nend", 18),
    ] {
        let change = edit(&text, &selected, command).unwrap();
        text.replace_range(change.range, &change.replacement);
        assert_eq!(text, expected);
        assert_eq!(change.selections, [point..point]);
        selected = change.selections;
    }
}

#[test]
fn partial_final_line_empty_rows_and_multicursor_groups() {
    for (original, selections, op, expected, mapped) in [
        ("a\nb\nc", vec![0..2], MoveDown, "b\na\nc", vec![2..4]),
        ("a\nb", vec![0..2], MoveDown, "b\na", vec![2..3]),
        ("a\n", vec![2..2], MoveUp, "\na", vec![0..0]),
        ("a\n", vec![0..0], MoveDown, "\na", vec![1..1]),
        ("a\r\n", vec![0..3], MoveDown, "\r\na", vec![2..3]),
        ("a\r\n", vec![3..3], CopyDown, "a\r\n\r\n", vec![5..5]),
        (
            "a\nb\nc\nd",
            vec![4..4, 0..0],
            MoveDown,
            "b\na\nd\nc",
            vec![6..6, 2..2],
        ),
        (
            "a\nb\nc",
            vec![2..2, 0..0],
            MoveDown,
            "c\na\nb",
            vec![4..4, 2..2],
        ),
        (
            "a\nb\nc",
            vec![2..2, 0..0],
            CopyDown,
            "a\na\nb\nb\nc",
            vec![6..6, 2..2],
        ),
        (
            "a\nb\nc",
            vec![2..2, 3..3],
            CopyUp,
            "a\nb\nb\nc",
            vec![2..2, 3..3],
        ),
    ] {
        let mut text = original.to_owned();
        let change = edit(&text, &selections, op).unwrap();
        text.replace_range(change.range, &change.replacement);
        assert_eq!(text, expected);
        assert_eq!(change.selections, mapped);
    }
    assert!(edit("a", &[0..0], MoveUp).is_none());
    assert!(edit("a", &[1..1], MoveDown).is_none());
    assert!(edit("🐾", &[1..1], CopyDown).is_none());
}

#[test]
fn every_text_boundary_remains_valid_after_line_commands() {
    for original in ["", "\n", "a\n", "🐾\r\n文\r\n", "a\n\n🐾\n文", "a\r\nb\nc"] {
        let points = (0..=original.len())
            .filter(|&n| {
                original.is_char_boundary(n)
                    && !(original[n..].starts_with('\n') && original[..n].ends_with('\r'))
            })
            .collect::<Vec<_>>();
        for &start in &points {
            for &end in points.iter().filter(|&&n| n >= start) {
                for op in [MoveDown, MoveUp, CopyDown, CopyUp] {
                    let Some(change) = edit(original, &[start..end], op) else {
                        continue;
                    };
                    let mut text = original.to_owned();
                    text.replace_range(change.range, &change.replacement);
                    assert!(
                        text.get(change.selections[0].clone()).is_some(),
                        "{original:?} {start}..{end} {op:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn expand_lines_preserves_primary_and_adjacent_cursors_but_joins_overlaps() {
    use super::expand_line_selections as expand;
    let text = "文\r\nb\r\nc\r\n";
    let once = expand(text, &[8..8, 0..0, 5..5, 3..3, 11..11]).unwrap();
    assert_eq!(once, vec![8..11, 0..5, 5..8]);
    assert_eq!(expand(text, &once).unwrap(), vec![0..11]);
    assert_eq!(expand(text, &[11..11]).unwrap(), vec![11..11]);
    assert_eq!(expand(text, &[1..3]), None);
    assert_eq!(expand(text, &[0..12]), None);
}

#[test]
fn line_end_cursors_respect_selection_order_blank_lines_and_partial_rows() {
    use super::cursors_at_line_ends as ends;
    let text = "文\r\n\r\nlast\n";
    assert_eq!(
        ends(text, &[7..9, 0..7, 3..5, 11..11]).unwrap(),
        vec![9..9, 3..3, 5..5]
    );
    assert_eq!(ends(text, &[0..12]).unwrap(), vec![3..3, 5..5, 11..11]);
    assert!(ends(text, &[3..3]).unwrap().is_empty());
    assert!(ends(text, &[2..7]).is_none());
    let large = "\n".repeat(10001);
    assert_eq!(ends(&large, &[0..large.len()]).unwrap().len(), 10000);
}
