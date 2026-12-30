use crate::engine::{SearchState, TerminalEngine};
use alacritty_terminal::{index::Side, selection::SelectionType};

fn prompt(width: usize) -> TerminalEngine {
    let term = TerminalEngine::new(width, 4, 30);
    term.feed_bytes(b"netcatty$ ");
    term.note_shell_echo(b"cat ");
    term.feed_bytes(b"c\x08cat ");
    assert_eq!(term.completion_line().unwrap().0, "cat ");
    term
}

#[test]
fn completion_preserves_zle_continuation_without_rejoining_search_or_copy() {
    let path = "/var/folders/qy/012345678901234567890123456789/T/.tmp123456/home/b.";
    let width = "netcatty$ cat ".len() + path.len();
    for fragmented in [false, true] {
        let term = prompt(width);
        term.note_shell_echo(format!("{path}txt ").as_bytes());
        let echo = format!("{path} \r\x1b[Kt\rtxt ");
        for bytes in echo
            .as_bytes()
            .chunks(if fragmented { 1 } else { echo.len() })
        {
            term.feed_bytes(bytes);
        }
        assert_eq!(term.completion_line().unwrap().0, format!("cat {path}txt "));
        let mut search = SearchState {
            query: "b.txt".into(),
            ..Default::default()
        };
        term.search(&mut search);
        assert_eq!(search.match_count(), 0);
        term.start_selection(SelectionType::Simple, width - 2, 0, Side::Left);
        term.update_selection(3, 1, Side::Left);
        assert_eq!(
            term.copy_selection(false).unwrap().replace("\r\n", "\n"),
            "b.\ntxt"
        );
        term.note_shell_echo(b"\r");
        assert!(term.completion_line().is_none());
    }
}

#[test]
fn completion_rejects_hard_breaks_unrelated_erase_and_unverified_input() {
    for sequence in [
        "abcd\r\nnew",
        "abcdX\r\x1b[Knew",
        "abcd \r\x1b[2Knew",
        "abcd \x1b[2;1H\x1b[Knew",
        "abcd \r\x1b[Knew\r\x1b[Kother",
    ] {
        let term = prompt(18);
        term.feed_bytes(sequence.as_bytes());
        assert!(term.completion_line().is_none(), "{sequence:?}");
    }
    let term = TerminalEngine::new(18, 4, 30);
    term.feed_bytes(b"netcatty$ cat abcd \r\x1b[Knew");
    assert!(term.completion_line().is_none());
}

#[test]
fn completion_tracks_multiple_zle_redraws_and_native_readline_wrap() {
    let term = prompt(18);
    term.feed_bytes(b"abcd \r\x1b[Ke\rabcdefghijklmnopqr \r\x1b[Ks\rstu");
    assert_eq!(
        term.completion_line().unwrap().0,
        "cat abcdabcdefghijklmnopqrstu"
    );
    let term = prompt(18);
    term.feed_bytes(b"abcd \refg");
    assert_eq!(term.completion_line().unwrap().0, "cat abcdefg");
}
