use super::*;

fn double_click(text: &[u8], separators: &str, cases: &[(usize, &str)]) {
    let e = TerminalEngine::new(24, 8, 100);
    e.set_word_separators(separators);
    e.feed_bytes(text);
    for &(col, expected) in cases {
        e.start_selection(SelectionType::Semantic, col, 0, Side::Left);
        assert_eq!(
            e.copy_selection(false).as_deref(),
            Some(expected),
            "col {col}"
        );
    }
}

#[test]
fn tab_advance_separates_words_even_at_the_last_cell_before_a_tab_stop() {
    double_click(
        b"abcdefg\tdata",
        " ()[]{}",
        &[(2, "abcdefg"), (7, " "), (8, "data")],
    );
    double_click(
        b"a\tdata",
        " ()[]{}",
        &[(0, "a"), (1, "       "), (7, "       "), (8, "data")],
    );
}

#[test]
fn custom_separator_distinguishes_unwritten_cells_and_printed_spaces() {
    double_click(b"left\x1b[4Cright", "|", &[(0, "left"), (9, "right")]);
    double_click(
        b"left    right   ",
        "|",
        &[(0, "left    right   "), (9, "left    right   ")],
    );
    double_click(b"left\x1b[4Cright", "|", &[(5, "    ")]);
}

#[test]
fn empty_separator_option_uses_xterm_fallback_without_changing_netcatty_default() {
    double_click(b"abc,def", "", &[(0, "abc"), (5, "def")]);
    let e = TerminalEngine::new(24, 8, 100);
    e.feed_bytes(b"abc,def");
    e.start_selection(SelectionType::Semantic, 0, 0, Side::Left);
    assert_eq!(e.copy_selection(false).as_deref(), Some("abc,def"));
}

#[test]
fn tabs_preserve_existing_printed_spaces_and_separate_wide_fields() {
    double_click(
        b"abcd    \r\x1b[4C\tdata",
        "|",
        &[(1, "abcd    data"), (8, "abcd    data")],
    );
    double_click(
        "中文abc\tdata".as_bytes(),
        " ()[]{}",
        &[(0, "中文abc"), (8, "data")],
    );
}

fn table() -> TerminalEngine {
    let e = TerminalEngine::new(24, 8, 100);
    e.feed_bytes(
        b"first line\r\nabc target xyz\r\nnext line wraps across the terminal grid\r\nlast line",
    );
    e
}

fn raw(e: &TerminalEngine) -> String {
    e.copy_selection(false).unwrap().replace("\r\n", "\n")
}

#[test]
fn shift_click_extends_both_ways_retaining_the_initial_word() {
    let e = table();
    e.start_selection(SelectionType::Semantic, 5, 1, Side::Left);
    for (col, row, expected) in [
        (6, 1, "target"),
        (1, 1, "bc target"),
        (11, 1, "target "),
        (5, 0, " line\nabc target"),
        (3, 2, "target xyz\nnex"),
    ] {
        assert!(e.extend_selection(col, row, Side::Left));
        assert_eq!(raw(&e), expected);
    }
    e.extend_selection(1, 1, Side::Right);
    assert_eq!(raw(&e), "c target");
}

#[test]
fn shift_click_after_triple_click_extends_by_character_and_keeps_the_line() {
    let e = table();
    e.start_selection(SelectionType::Lines, 5, 1, Side::Left);
    for (col, row, expected) in [
        (6, 1, "abc target xyz"),
        (5, 0, " line\nabc target xyz"),
        (3, 2, "abc target xyz\nnex"),
    ] {
        assert!(e.extend_selection(col, row, Side::Left));
        assert_eq!(raw(&e), expected);
    }
}

#[test]
fn triple_click_drag_extends_to_physical_row_including_part_of_wrapped_output() {
    let e = table();
    e.start_selection(SelectionType::Lines, 4, 1, Side::Left);
    e.update_selection(3, 2, Side::Left);
    assert_eq!(raw(&e), "abc target xyz\nnext line wraps across t");
    e.start_selection(SelectionType::Lines, 4, 4, Side::Left);
    e.update_selection(3, 3, Side::Right);
    assert_eq!(raw(&e), "he terminal grid\nlast line");
    e.start_selection(SelectionType::Lines, 4, 3, Side::Left);
    assert_eq!(raw(&e), "next line wraps across the terminal grid");
}

#[test]
fn preserve_click_anchor_when_more_output_scrolls_original_word() {
    let e = TerminalEngine::new(24, 3, 100);
    e.feed_bytes(b"first line\r\nabc target xyz\r\nnext line");
    e.start_selection(SelectionType::Semantic, 5, 1, Side::Left);
    e.feed_bytes(b"\r\nmore");
    e.extend_selection(1, 0, Side::Left);
    assert_eq!(raw(&e), "bc target");
    e.update_selection(5, 1, Side::Left);
    assert_eq!(raw(&e), "target xyz\nnext line");
}
