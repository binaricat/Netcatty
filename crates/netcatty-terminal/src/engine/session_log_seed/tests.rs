use super::TerminalEngine;

fn check(input: &str, line: &str, alternate: bool) {
    for chunk_size in [1, input.len()] {
        let engine = TerminalEngine::new(10, 5, 12);
        for bytes in input.as_bytes().chunks(chunk_size) {
            engine.feed_bytes(bytes);
        }
        assert_eq!(
            engine.session_log_seed(),
            (line.to_owned(), alternate),
            "{input:?}"
        );
    }
}

#[test]
fn log_seed_includes_last_column_only_while_wrap_is_pending() {
    check("$ abcdefgh", "$ abcdefgh", false);
    check("$ abcdefgh1234567890", "$ abcdefgh1234567890", false);
    check("1234567890", "1234567890", false);
    check("$ abcdefgh\x1b[10G", "$ abcdefg", false);
    check("$ abcdefgh\x1b[?1049h", "", true);
}

#[test]
fn log_seed_keeps_combining_marks_in_previous_prompt() {
    check("$ xy\u{301}z\r\noutput", "$ xy\u{301}z     ", false);
}
