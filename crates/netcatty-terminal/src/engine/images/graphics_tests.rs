use super::*;

fn terminal() -> TerminalEngine {
    let e = TerminalEngine::new(20, 5, 40);
    e.configure_images(ImageOptions {
        enabled: true,
        megapixels: 1,
        ..Default::default()
    });
    e.image_cell_size(8.25, 16.5, 2.);
    e
}

fn replies(e: &TerminalEngine) -> Vec<String> {
    e.drain_side_events()
        .into_iter()
        .filter_map(|ev| match ev {
            TerminalSideEvent::PtyWrite(s) => Some(s),
            _ => None,
        })
        .collect()
}

#[test]
fn fragmented_da1_size_and_graphics_reports_use_css_pixels_and_do_not_double_reply() {
    let e = terminal();
    for b in b"\x1b[c\x1b[0c\x1b[14t\x1b[14;2t\x1b[16t\x1b[18t\x1b[?1;1S\x1b[?2;1S\x1b[?2;4S" {
        e.feed_bytes(&[*b]);
    }
    assert_eq!(
        replies(&e),
        [
            "\x1b[?62;4;9;22c",
            "\x1b[?62;4;9;22c",
            "\x1b[4;83;165t",
            "\x1b[6;17;8t",
            "\x1b[8;5;20t",
            "\x1b[?1;0;4096S",
            "\x1b[?2;0;165;83S",
            "\x1b[?2;0;1024;1024S"
        ]
    );
    e.image_cell_size(100., 120., 2.);
    e.feed_bytes(b"\x1b[?2;1S\x1b[?3;1S\x1b[?2;3;1S\x1b[?1S");
    assert_eq!(
        replies(&e),
        ["\x1b[?2;0;1024;1024S", "\x1b[?3;1S", "\x1b[?2;2S"]
    );
}

#[test]
fn palette_resize_affects_pixels_and_default_resets_previously_defined_colors() {
    let e = terminal();
    e.feed_bytes(b"\x1b[?1;3;16S\x1b[?1;1S\x1b[?1;4S\x1b[?1;3;4097S\x1b[?1;3;0S\x1b[?1;1S");
    assert_eq!(
        replies(&e),
        [
            "\x1b[?1;0;16S",
            "\x1b[?1;0;16S",
            "\x1b[?1;0;4096S",
            "\x1b[?1;2S",
            "\x1b[?1;2S",
            "\x1b[?1;0;16S"
        ]
    );
    e.feed_bytes(b"\x1bPq#17;2;100;0;0~\x1b\\\x1b[2J\x1bPq#1~\x1b\\");
    let pixel = || e.snapshot(false).image_spans[0].image.as_bytes(0).unwrap()[..4].to_vec();
    assert_eq!(pixel(), [0, 0, 255, 255]);
    e.feed_bytes(b"\x1b[?1;2S\x1b[2J\x1bPq#1~\x1b\\");
    assert_eq!(replies(&e), ["\x1b[?1;0;4096S"]);
    assert_eq!(pixel(), [204, 51, 51, 255]);
}

#[test]
fn sixel_cursor_returns_to_origin_column_or_displays_at_home_for_dec_mode_80() {
    let e = terminal();
    e.feed_bytes(b"\x1bPq!33~\x1b\\");
    assert_eq!(e.snapshot(false).image_spans[0].cols, 4);
    e.feed_bytes(b"\x1b[2;4H\x1bPq!10~-~-~-~\x1b\\");
    let position = || {
        let p = e.inner.lock().term.grid().cursor.point;
        (p.line.0, p.column.0)
    };
    assert_eq!(position(), (2, 3));
    e.feed_bytes(b"\x1b[2J\x1b[?80h\x1bPq!10~-~-~-~\x1b\\");
    let s = e.snapshot(false);
    assert_eq!((s.image_spans[0].row, s.image_spans[0].col), (0, 0));
    assert_eq!(position(), (2, 3));
    e.feed_bytes(b"\x1b[?80l\x1bPq~\x1b\\");
    let s = e.snapshot(false);
    let span = s.image_spans.last().unwrap();
    assert_eq!((span.row, span.col), (2, 3));
}

#[test]
fn reset_and_disabling_protocols_restore_defaults_without_leaking_replies() {
    let e = terminal();
    for reset in [b"\x1b[!p".as_slice(), b"\x1bc"] {
        e.feed_bytes(b"\x1b[?1;3;16S\x1b[?80h\x1bPq~\x1b\\");
        e.feed_bytes(reset);
        e.feed_bytes(b"\x1b[?1;1S");
        assert_eq!(replies(&e), ["\x1b[?1;0;16S", "\x1b[?1;0;4096S"]);
        assert!(e.snapshot(false).image_spans.is_empty());
        assert!(!e.inner.lock().keyboard.graphics().display_mode);
    }
    e.configure_images(ImageOptions {
        enabled: true,
        sixel: false,
        ..Default::default()
    });
    e.feed_bytes(b"\x1b[c\x1b[?1;1S");
    assert_eq!(replies(&e), ["\x1b[?1;2c", "\x1b[?1;0;4096S"]);
    for options in [
        ImageOptions {
            enabled: true,
            sixel: false,
            kitty: false,
            iip: false,
            ..Default::default()
        },
        ImageOptions::default(),
    ] {
        e.configure_images(options);
        e.feed_bytes(b"\x1b[c\x1b[?1;1S\x1b[14t\x1b[16t\x1b[18t");
        assert_eq!(replies(&e), ["\x1b[?6c", "\x1b[8;5;20t"]);
    }
}
