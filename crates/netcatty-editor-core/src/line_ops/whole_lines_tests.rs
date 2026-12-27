use super::{
    whole_lines, Span,
    WholeLineOperation::{self, *},
};

fn check(
    text: &str,
    ranges: &[Span],
    reverse: bool,
    command: WholeLineOperation,
    expected: &str,
    points: &[usize],
) {
    let edit = whole_lines(text, ranges, reverse, command).unwrap();
    let mut result = text.to_string();
    result.replace_range(edit.range, &edit.replacement);
    assert_eq!(result, expected);
    assert_eq!(
        edit.selections,
        points.iter().map(|&p| p..p).collect::<Vec<_>>()
    );
}

#[test]
fn deleting_projects_utf16_column_and_does_not_include_column_one() {
    check("文🐾\r\nabcde", &[7..7], false, Delete, "abcde", &[3]);
    check("文🐾\r\nabcde", &[3..9], true, Delete, "abcde", &[1]);
    check("文🐾\r\nabcde", &[3..9], false, Delete, "abcde", &[0]);
    check("a\n🐾", &[1..1], false, Delete, "🐾", &[0]);
    assert!(whole_lines("", &[0..0], false, Delete).is_none());
}

#[test]
fn deleting_through_eof_and_disjoint_groups() {
    check(
        "a\nb\nc\nd\ne",
        &[0..0, 2..2, 7..7],
        false,
        Delete,
        "c\ne",
        &[0, 3],
    );
    check("abc\r\nxyz", &[7..7], false, Delete, "abc", &[2]);
    check("abc\r\n", &[5..5], false, Delete, "abc", &[0]);
    check("abc\r\n", &[3..3], false, Delete, "", &[0]);
    check("abc\nxyz", &[0..7], false, Delete, "", &[0]);
}

#[test]
fn insert_on_active_rows_in_selection_order() {
    check("  a\r\nb", &[0..6], false, Before, "  a\r\n  \r\nb", &[7]);
    check("  a\r\nb", &[0..6], true, Before, "\r\n  a\r\nb", &[0]);
    check(
        "  a\r\nb",
        &[6..6, 0..0, 1..1],
        false,
        After,
        "  a\r\n  \r\nb\r\n",
        &[12, 7],
    );
    check("", &[0..0], false, After, "\n", &[1]);
    check("", &[0..0], false, Before, "\n", &[0]);
}
