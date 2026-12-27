use super::*;
use std::prelude::v1::test;

fn shaped(text: &str) -> ShapedLine {
    let mut line = ShapedLine::default();
    line.text = text.to_owned().into();
    *line = Arc::new(LineLayout {
        width: px(text.graphemes(true).count() as f32 * 10.),
        len: text.len(),
        runs: vec![ShapedRun {
            font_id: FontId(0),
            glyphs: text
                .grapheme_indices(true)
                .enumerate()
                .map(|(n, (index, _))| ShapedGlyph {
                    id: GlyphId(1),
                    index,
                    position: point(px(n as f32 * 10.), px(0.)),
                    is_emoji: false,
                })
                .collect(),
        }],
        ..Default::default()
    });
    line
}

#[test]
fn word_wrap_keeps_overflowing_words_and_cjk_punctuation() {
    let line = shaped("在 Gallery 中直接连接 Album、相机。");
    let p = Paragraph::new(line, px(20.8), px(0.), Wrap::Normal).unwrap();
    let mut pieces = vec![];
    let (w, n) = p
        .words
        .rows(Some(px(29.)), |r| pieces.push(&p.line.text[r.start..r.end]));
    assert_eq!(
        pieces,
        ["在", "Gallery", "中直", "接连", "接", "Album、", "相", "机。"]
    );
    assert_eq!((w, n), (px(70.), 8));
    assert_eq!(p.words.rows(None, |_| {}).1, 1);
}

#[test]
fn spacing_is_per_cluster_preserves_shared_glyphs_and_changes_wrap() {
    let line = shaped("Cafe\u{301} 👨‍👧");
    for (delta, count) in [(-1., 1), (0., 1), (1., 2)] {
        let p = Paragraph::new(line.clone(), px(18.), px(delta), Wrap::Normal).unwrap();
        assert_eq!(p.line.width, px(60. + 6. * delta));
        assert_eq!(p.line.runs[0].glyphs[5].position.x, px(50. + 5. * delta));
        assert_eq!(p.words.rows(Some(px(60.)), |_| {}).1, count);
        assert_eq!(line.runs[0].glyphs[5].position.x, px(50.));
    }
    let p = Paragraph::new(line, px(18.), px(1.), Wrap::None).unwrap();
    assert_eq!(p.words.rows(Some(px(29.)), |_| {}).1, 1);
}

#[test]
fn emergency_wrap_splits_only_an_overflowing_word_at_whole_clusters() {
    let p = Paragraph::new(
        shaped("A bb Cafe\u{301}x"),
        px(20.),
        px(1.),
        Wrap::Emergency,
    )
    .unwrap();
    for (w, expected) in [
        (px(33.), vec!["A", "bb", "Caf", "e\u{301}x"]),
        (px(44.), vec!["A bb", "Cafe\u{301}", "x"]),
        (px(11.), vec!["A", "b", "b", "C", "a", "f", "e\u{301}", "x"]),
    ] {
        let mut pieces = vec![];
        let (_, n) = p
            .words
            .rows(Some(w), |r| pieces.push(&p.line.text[r.start..r.end]));
        assert_eq!(pieces, expected);
        assert_eq!(n, expected.len());
    }
}

#[test]
fn ordinary_space_before_slash_can_end_a_line() {
    for (label, width, expected) in [
        (
            "Project Directory / Archive",
            170.,
            vec!["Project Directory", "/ Archive"],
        ),
        (
            "Project Directory / Archive",
            190.,
            vec!["Project Directory /", "Archive"],
        ),
        ("a/b", 10., vec!["a/", "b"]),
        ("a\u{a0}/ b", 10., vec!["a\u{a0}/", "b"]),
    ] {
        let p = Paragraph::new(shaped(label), px(13.2), px(0.), Wrap::Normal).unwrap();
        let mut lines = vec![];
        p.words
            .rows(Some(px(width)), |r| lines.push(&label[r.start..r.end]));
        assert_eq!(lines, expected, "{label} at {width}");
    }
}

#[test]
fn ellipsis_preserves_spaces_and_punctuation_without_splitting_clusters() {
    for (text, width, prefix) in [
        ("Area 51", 50., "Area "),
        ("abc.def", 40., "abc."),
        ("名字：测试", 30., "名字："),
        ("Cafe\u{301} date", 40., "Cafe\u{301}"),
        ("a👨‍👧xyz", 20., "a👨‍👧"),
        ("a👨‍👧xyz", 19.5, "a"),
        ("xy", 9., "x"),
        ("👩‍🌾abc", -5., "👩‍🌾"),
        ("é", 0., "é"),
    ] {
        let p = Paragraph::new(shaped(text), px(18.), px(0.), Wrap::None).unwrap();
        assert_eq!(&text[..p.prefix(px(width))], prefix);
    }
}

#[test]
fn ellipsis_skips_a_partially_fitting_ligature() {
    let mut line = shaped("affix");
    Arc::get_mut(&mut *line).unwrap().runs[0].glyphs.drain(2..4);
    let p = Paragraph::new(line, px(18.), px(0.), Wrap::None).unwrap();
    assert_eq!(p.prefix(px(39.)), 1);
    assert_eq!(p.prefix(px(40.)), 4);
}

#[test]
fn break_all_fills_the_current_line_without_isolating_spaces() {
    for (mode, expected) in [
        (Wrap::Normal, vec!["AB", "CDEFG", "HI"]),
        (Wrap::Emergency, vec!["AB", "CDEF", "G HI"]),
        (Wrap::All, vec!["AB C", "DEFG", "HI"]),
    ] {
        let p = Paragraph::new(shaped("AB CDEFG HI"), px(18.), px(0.), mode).unwrap();
        let mut rows = vec![];
        p.words
            .rows(Some(px(40.)), |w| rows.push(&p.line.text[w.start..w.end]));
        assert_eq!(rows, expected);
        assert!(p.words.emergency.is_empty() == (mode != Wrap::Emergency));
    }
    assert_eq!(
        collapse_spaces("  AB  CDEF\t\nG\u{A0}HI  ".into()).as_ref(),
        "AB CDEF G\u{A0}HI"
    );
}

#[test]
fn break_all_never_splits_a_cluster_or_shaped_ligature() {
    let mut line = shaped("affix");
    Arc::get_mut(&mut *line).unwrap().runs[0].glyphs.drain(2..4);
    for (line, expected) in [
        (line, vec!["a", "ffi", "x"]),
        (
            shaped("a👩‍🌾be\u{301}x"),
            vec!["a", "👩‍🌾", "b", "e\u{301}", "x"],
        ),
        (shaped("旗🇨🇳🧑🏿‍💻人"), vec!["旗", "🇨🇳", "🧑🏿‍💻", "人"]),
        (shaped("ABCDE"), vec!["A", "B", "C", "D", "E"]),
    ] {
        let p = Paragraph::new(line, px(12.), px(0.), Wrap::All).unwrap();
        for width in [px(0.), px(10.)] {
            let mut rows = vec![];
            p.words
                .rows(Some(width), |w| rows.push(&p.line.text[w.start..w.end]));
            assert_eq!(rows, expected);
        }
        assert_eq!(p.words.rows(None, |_| {}).1, 1);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn oversized_color_glyphs_use_one_em_and_leave_the_cached_line_unchanged() {
    let mut line = shaped("A✉️👩‍🌾Z");
    let layout = Arc::get_mut(&mut *line).unwrap();
    layout.font_size = px(15.);
    layout.width = px(62.);
    let glyphs = &mut layout.runs[0].glyphs;
    glyphs[1].is_emoji = true;
    glyphs[2].is_emoji = true;
    glyphs[2].position.x = px(31.);
    glyphs[3].position.x = px(52.);
    let p = Paragraph::new(line.clone(), px(20.), px(1.), Wrap::All).unwrap();
    assert_eq!(p.line.width, px(54.));
    assert_eq!(p.line.runs[0].glyphs[3].position.x, px(43.));
    assert_eq!(p.words.rows(Some(px(54.)), |_| {}).1, 1);
    assert_eq!(p.words.rows(Some(px(53.)), |_| {}).1, 2);
    assert_eq!(line.width, px(62.));
    assert_eq!(line.runs[0].glyphs[3].position.x, px(52.));
    let normal = Paragraph::new(line, px(20.), px(1.), Wrap::Normal).unwrap();
    assert_eq!(normal.line.width, px(66.));
}

#[path = "preserved_tests.rs"]
mod preserved;
