use super::layers;
use crate::engine::{SearchState, TerminalEngine};

#[::core::prelude::v1::test]
fn search_layers_follow_active_hit_across_wrap_and_disappear_on_reset() {
    let terminal = TerminalEngine::new(20, 8, 100);
    terminal.feed_bytes(b"hit ---------------HIT");
    let mut state = SearchState {
        query: "hit".into(),
        ..Default::default()
    };
    terminal.search(&mut state);
    let painted = |state: &SearchState| {
        layers(&state.painted_matches(), state.active_match(), 0..8, 20).collect::<Vec<_>>()
    };
    assert_eq!(
        painted(&state),
        [
            (0, 0..3, false),
            (0, 19..20, false),
            (1, 0..2, false),
            (0, 0..3, true)
        ]
    );
    state.next_match();
    assert_eq!(
        painted(&state),
        [
            (0, 0..3, false),
            (0, 19..20, false),
            (1, 0..2, false),
            (0, 19..20, true),
            (1, 0..2, true)
        ]
    );
    assert_eq!(
        layers(&[], state.active_match(), 1..9, 20).collect::<Vec<_>>(),
        [(0, 0..2, true)]
    );
    state.query.clear();
    terminal.search(&mut state);
    assert!(painted(&state).is_empty());
}

fn viewport(
    terminal: &TerminalEngine,
    state: &SearchState,
) -> Vec<(usize, std::ops::Range<usize>, bool)> {
    let snapshot = terminal.snapshot(false);
    layers(
        &state.painted_matches(),
        state.active_match(),
        super::rows(&snapshot, state.paint_origin),
        snapshot.cols,
    )
    .collect()
}

#[::core::prelude::v1::test]
fn search_layers_track_streamed_rows_before_refresh_and_clip_trimmed_wraps() {
    let terminal = TerminalEngine::new(8, 4, 2);
    terminal.feed_bytes(b"ABC\r\n123456abC\r\nother");
    let mut state = SearchState {
        query: "abc".into(),
        ..Default::default()
    };
    terminal.search(&mut state);
    state.next_match();
    let before = viewport(&terminal, &state);
    assert_eq!(
        before,
        [
            (0, 0..3, false),
            (1, 6..8, false),
            (2, 0..1, false),
            (1, 6..8, true),
            (2, 0..1, true),
        ]
    );
    terminal.feed_bytes(b"\r\nfiller");
    assert_eq!(
        viewport(&terminal, &state),
        [
            (0, 6..8, false),
            (1, 0..1, false),
            (0, 6..8, true),
            (1, 0..1, true)
        ]
    );
    terminal.scroll_display(1);
    assert_eq!(viewport(&terminal, &state), before);
    terminal.scroll_to_bottom();
    terminal.feed_bytes(b"\r\nmore\r\nmore\r\nmore");
    assert!(viewport(&terminal, &state).is_empty());
    terminal.scroll_display(2);
    assert_eq!(
        viewport(&terminal, &state),
        [(0, 0..1, false), (0, 0..1, true)]
    );
    terminal.search(&mut state);
    assert!(viewport(&terminal, &state).is_empty());
}

#[::core::prelude::v1::test]
fn search_layers_track_implicit_wraps_at_history_limit_and_isolate_alt_screen() {
    let terminal = TerminalEngine::new(8, 3, 1);
    terminal.feed_bytes(b"first\r\nsecond\r\nabc\r\n12345678");
    let mut state = SearchState {
        query: "abc".into(),
        ..Default::default()
    };
    terminal.search(&mut state);
    assert_eq!(
        viewport(&terminal, &state),
        [(1, 0..3, false), (1, 0..3, true)]
    );
    terminal.feed_bytes(b"x");
    let shifted = [(0, 0..3, false), (0, 0..3, true)];
    assert_eq!(viewport(&terminal, &state), shifted);
    terminal.search(&mut state);
    assert_eq!(viewport(&terminal, &state), shifted);
    terminal.feed_bytes(b"\x1b[?1049h");
    assert!(viewport(&terminal, &state).is_empty());
}

#[::core::prelude::v1::test]
fn search_layers_follow_xterm_region_splices_and_dispose_deleted_hits() {
    // xterm uses splices for SU/SD/IL/DL, but copies in place for reverse
    // index and for linefeed with a nonzero top margin.
    for (seq, background, active) in [
        ("\x1b[S", vec![0, 1, 2, 3, 5], Some(1)),
        ("\x1b[T", vec![0, 2, 3, 4, 5], Some(3)),
        ("\x1b[L", vec![0, 1, 3, 4, 5], Some(3)),
        ("\x1b[M", vec![0, 1, 2, 3, 5], None),
        ("\x1b[2;1H\x1bM", vec![0, 1, 2, 3, 4, 5], Some(2)),
        ("\x1b[5;1H\r\n", vec![0, 1, 2, 3, 4, 5], Some(2)),
        ("\x1b[1;5r\x1b[5;1H\r\n", vec![0, 1, 2, 3, 5], Some(1)),
        ("\x1b[1;1H\x1b[M", vec![0, 1, 2, 3, 4, 5], Some(2)),
        ("\x1b[2T\x1b[2S", vec![0, 1, 2, 5], Some(2)),
        ("\x1b[99S", vec![0, 5], None),
    ] {
        let terminal = TerminalEngine::new(8, 6, 2);
        terminal.feed_bytes(b"hit0\r\nhit1\r\nhit2\r\nhit3\r\nhit4\r\nhit5\x1b[2;5r\x1b[3;1H");
        let mut state = SearchState {
            query: "hit".into(),
            active_index: 2,
            ..Default::default()
        };
        terminal.search(&mut state);
        terminal.feed_bytes(seq.as_bytes());
        let expected: Vec<_> = background
            .into_iter()
            .map(|row| (row, 0..3, false))
            .chain(active.map(|row| (row, 0..3, true)))
            .collect();
        assert_eq!(viewport(&terminal, &state), expected, "sequence {seq:?}");
    }
}

#[::core::prelude::v1::test]
fn search_layers_keep_history_outside_edits_and_reset_on_rescan() {
    let terminal = TerminalEngine::new(8, 4, 3);
    terminal.feed_bytes(b"hit0\r\nhit1\r\nhit2\r\nhit3\r\nhit4");
    let mut state = SearchState {
        query: "hit".into(),
        ..Default::default()
    };
    terminal.search(&mut state);
    terminal.feed_bytes(b"\x1b[2;1H\x1b[Lnew");
    terminal.scroll_display(1);
    assert_eq!(
        viewport(&terminal, &state),
        [
            (0, 0..3, false),
            (1, 0..3, false),
            (3, 0..3, false),
            (0, 0..3, true)
        ]
    );
    state.query = "new".into();
    terminal.search(&mut state);
    assert_eq!(
        viewport(&terminal, &state),
        [(2, 0..3, false), (2, 0..3, true)]
    );
    terminal.feed_bytes(b"\x1b[M");
    assert!(viewport(&terminal, &state).is_empty());
    state.reset();
    terminal.feed_bytes(b"\x1b[L");
    assert!(terminal.snapshot(false).search_rows.is_empty());
}

#[::core::prelude::v1::test]
fn search_paint_partial_scroll_never_reads_outside_history_even_without_search() {
    for seq in ["\x1b[S", "\x1b[M", "\n", "\x1bE", "12345678X"] {
        for offset in [1, 2] {
            let terminal = TerminalEngine::new(8, 4, 8);
            terminal.feed_bytes(b"a\r\nb\r\nc\r\nd\r\ne\r\nf\x1b[2;4r\x1b[4;1H");
            terminal.scroll_display(offset);
            let before = terminal.snapshot(false);
            // Keep DL away from the last line to exercise Grid::scroll_up's
            // partial rotation instead of its single-row clear shortcut.
            if seq == "\x1b[M" {
                terminal.feed_bytes(b"\x1b[2;1H");
            }
            terminal.feed_bytes(seq.as_bytes());
            let after = terminal.snapshot(false);
            assert_eq!(after.history_size, 2, "{seq:?}");
            assert_eq!(after.display_offset, offset as usize, "{seq:?}");
            assert_eq!(
                after.visible_rows[0].cells[0].c,
                before.visible_rows[0].cells[0].c
            );
        }
    }
}
