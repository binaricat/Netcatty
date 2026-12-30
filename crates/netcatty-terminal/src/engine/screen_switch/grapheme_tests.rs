use crate::engine::{SearchState, TerminalEngine};
use alacritty_terminal::{index::Side, selection::SelectionType};

// Electron createXTermRuntime enables UnicodeGraphemesAddon 15-graphemes.
#[test]
fn emoji_clusters_occupy_one_wide_cell_in_grid_search_and_copy() {
    let mut failures = Vec::new();
    for glyph in ["👨‍💻", "👩🏽‍🚀", "👨‍👩‍👦", "👍🏿", "👩🏾‍💻", "💻", "界", "a\u{ad}b"]
    {
        let printed = glyph.replace('\u{ad}', "");
        for (prefix, y, x) in [("A", 0, 4), ("abc", 1, 1), ("abcd", 1, 3)] {
            let text = format!("{prefix}{glyph}Z");
            let expected = format!("{prefix}{printed}Z");
            let x = if glyph == "a\u{ad}b" && prefix == "abcd" {
                2
            } else {
                x
            };
            for size in [text.len(), 1] {
                let term = TerminalEngine::new(5, 4, 20);
                for chunk in text.as_bytes().chunks(size) {
                    term.feed_bytes(chunk);
                }
                let frame = term.snapshot(false);
                let actual = (frame.cursor_row, frame.cursor_col);
                term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
                term.update_selection(x - 1, y, Side::Right);
                let copied = term.copy_selection(false);
                let mut search = SearchState {
                    query: expected.clone(),
                    ..Default::default()
                };
                term.search(&mut search);
                if actual != (y, x)
                    || copied.as_ref() != Some(&expected)
                    || search.match_count() != 1
                {
                    failures.push(format!(
                        "{text:?} expected {y},{x} got {actual:?} copy {copied:?} matches {}",
                        search.match_count()
                    ));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn emoji_clusters_do_not_join_across_controls_or_unrelated_glyphs() {
    for (text, expected, y, x) in [
        ("A🐶🐱Z", "A🐶🐱\nZ\n\n", 1, 1),
        ("A👨‍\x1b[31m💻Z", "A👨‍💻\nZ\n\n", 1, 1),
        ("Ae\u{301}Z", "Ae\u{301}Z\n\n\n", 0, 3),
    ] {
        let term = TerminalEngine::new(5, 4, 20);
        term.feed_bytes(text.as_bytes());
        let frame = term.snapshot(false);
        assert_eq!((frame.cursor_row, frame.cursor_col), (y, x), "{text:?}");
        assert_eq!(term.visible_screen_text(), expected, "{text:?}");
    }
}

#[test]
fn presentation_and_flags_widen_across_packets_without_splitting_the_selection() {
    let mut failures = Vec::new();
    for glyph in [
        "🇨🇳",
        "🇺🇸",
        "❤️",
        "☀️",
        "©️",
        "1️⃣",
        "#️⃣",
        "X️",
        "😀️",
        "❤️‍🔥",
        "♥️",
        "☺️",
    ] {
        for (prefix, y, x, col, row) in
            [("A", 0, 4, 1, 0), ("abc", 1, 1, 3, 0), ("abcd", 1, 3, 0, 1)]
        {
            let text = format!("{prefix}{glyph}Z");
            for size in [text.len(), 1] {
                let term = TerminalEngine::new(5, 4, 20);
                for bytes in text.as_bytes().chunks(size) {
                    term.feed_bytes(bytes);
                }
                let frame = term.snapshot(false);
                let actual = (frame.cursor_row, frame.cursor_col);
                term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
                term.update_selection(x - 1, y, Side::Right);
                let copy = term.copy_selection(false);
                let mut search = SearchState {
                    query: text.clone(),
                    ..Default::default()
                };
                term.search(&mut search);
                let cells = &frame.visible_rows[row].cells;
                if actual != (y, x)
                    || copy.as_ref() != Some(&text)
                    || search.match_count() != 1
                    || !cells[col]
                        .flags
                        .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR)
                    || !cells[col + 1]
                        .flags
                        .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
                {
                    failures.push(format!(
                        "{text:?} expected {y},{x} got {actual:?} copy {copy:?} matches {}",
                        search.match_count()
                    ));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn presentation_and_flags_preserve_pairs_text_and_margins() {
    for (text, expected) in [
        ("A🇯🇵🇨🇳Z", "A🇯🇵🇨🇳\nZ\n\n"),
        ("abcd🇯🇵🇨🇳Z", "abcd\n🇯🇵🇨🇳Z\n\n"),
        ("abca\x1b[31m\u{fe0f}Z", "abca\n\u{fe0f}Z\n\n"),
        ("abcda\x1b[31m\u{fe0f}Z", "abcda\n\u{fe0f}Z\n\n"),
        ("abcd🇦Z", "abcd🇦\nZ\n\n"),
        ("abcd❤︎Z", "abcd❤︎\nZ\n\n"),
        ("\x1b[?7labcd🇨🇳Z", "abcdZ\n\n\n"),
        ("\x1b[?7labcd❤️Z", "abcdZ\n\n\n"),
        ("A\r\nB\r\nC\r\nabcd❤️Z", "B\nC\nabcd\n❤️Z"),
        ("A\r\nB\r\nC\r\nabcd🇨🇳Z", "B\nC\nabcd\n🇨🇳Z"),
    ] {
        let term = TerminalEngine::new(5, 4, 20);
        for byte in text.bytes() {
            term.feed_bytes(&[byte]);
        }
        assert_eq!(term.visible_screen_text(), expected, "{text:?}");
    }
}
