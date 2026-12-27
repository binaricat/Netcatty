use super::*;
use std::prelude::v1::test;

fn rows(text: &'static str, wrap: Wrap, width: f32) -> Vec<(&'static str, usize)> {
    let p = Paragraph::preserved(shaped(text), px(20.), px(0.), wrap, text).unwrap();
    let mut out = Vec::new();
    let mut cursor = p.line.cursor();
    let (_, n) = p.words.rows(Some(px(width * 10.)), |row| {
        let w = row.right - row.left;
        if row.end > row.start {
            cursor.take_until(row.start);
            let mut piece = cursor.take_until(row.end);
            p.words.tabs.place(row, &mut piece);
            assert_eq!(piece.width, w);
        }
        out.push((&text[row.start..row.end], (w / px(10.)) as usize));
    });
    assert_eq!(out.len(), n);
    out
}

#[test]
fn preserved_hard_breaks_keep_blank_lines_without_a_trailing_phantom_line() {
    for wrap in [Wrap::All, Wrap::Emergency, Wrap::Normal] {
        assert_eq!(rows("\n", wrap, 5.), [("", 0)]);
        assert_eq!(rows("\n\n", wrap, 5.), [("", 0), ("", 0)]);
        assert_eq!(rows("A\nB\n", wrap, 5.), [("A", 1), ("B", 1)]);
        assert_eq!(
            rows("A  \n\n B\n   ", wrap, 5.),
            [("A", 1), ("", 0), (" B", 2), ("", 0)]
        );
        assert_eq!(rows("AA    BB", wrap, 5.), [("AA", 2), ("BB", 2)]);
        assert_eq!(rows("  AB  AB", wrap, 5.), [("  AB", 4), ("AB", 2)]);
        assert_eq!(rows("        A", wrap, 5.), [("", 0), ("A", 1)]);
    }
}

#[test]
fn preserved_indents_interact_with_long_words_and_composed_characters() {
    assert_eq!(
        rows("   ABCDEF", Wrap::All, 5.),
        [("   AB", 5), ("CDEF", 4)]
    );
    assert_eq!(
        rows("   ABCDEF", Wrap::Emergency, 5.),
        [("", 0), ("ABCDE", 5), ("F", 1)]
    );
    assert_eq!(
        rows("   ABCDEF", Wrap::Normal, 5.),
        [("", 0), ("ABCDEF", 6)]
    );
    assert_eq!(
        rows(" e\u{301}👩‍🌾Z\n  🇨🇳", Wrap::All, 3.),
        [(" e\u{301}👩‍🌾", 3), ("Z", 1), ("  🇨🇳", 3)]
    );
}

#[test]
fn preserved_tabs_restart_at_each_soft_or_hard_wrap() {
    for wrap in [Wrap::All, Wrap::Emergency, Wrap::Normal] {
        assert_eq!(rows("A\tB", wrap, 5.), [("A", 1), ("B", 1)]);
        assert_eq!(rows("A\tB\tC", wrap, 9.), [("A\tB", 9), ("C", 1)]);
        assert_eq!(rows("A\tB\tC", wrap, 18.), [("A\tB\tC", 17)]);
        assert_eq!(rows("ABCD\n\tA", wrap, 9.), [("ABCD", 4), ("\tA", 9)]);
        assert_eq!(rows("12345678\tX", wrap, 17.), [("12345678\tX", 17)]);
        assert_eq!(
            rows("12345678 AA\tB", wrap, 9.),
            [("12345678", 8), ("AA\tB", 9)]
        );
    }
}

#[test]
fn long_wrapped_and_blank_logs_drop_their_breaks_and_shaping() {
    // Keep LF and tabs mapped to one-byte placeholders, like native shaping.
    let text = "  abcdefgh  \tX\n\n".repeat(8192);
    assert_eq!(text.len(), 131_072);
    let line = shaped(&text.replace(['\n', '\t'], " "));
    let layout = Arc::downgrade(&*line);
    let p = Paragraph::preserved(line, px(20.), px(0.), Wrap::All, &text).unwrap();
    let breaks = Rc::downgrade(&p.words);
    assert_eq!(p.words.rows(Some(px(200.)), |_| {}).1, 2 * 8192);
    assert_eq!(p.words.rows(Some(px(100.)), |_| {}).1, 3 * 8192);
    drop(p);
    assert!(breaks.upgrade().is_none());
    assert!(layout.upgrade().is_none());
}
