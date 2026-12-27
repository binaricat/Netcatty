use super::super::super::{editor_highlighter_factory, Rope};

fn folds(language: &str, source: &str) -> Vec<(usize, usize)> {
    editor_highlighter_factory()(language)
        .unwrap()
        .fold_ranges(&Rope::from(source))
        .into_iter()
        .map(|range| (range.start_line, range.end_line))
        .collect()
}

#[test]
fn lexical_regions_match_language_markers_and_nest() {
    for (lang, source) in [
        ("batch", "::#region\necho x\nREM #endregion"),
        ("dart", "region a\nx\n#endregion"),
        ("vb", "#Region \"abc\"\nfoo\n#End Region"),
        ("less", "/* #region header */\nx\n/* #endregion */"),
        ("scss", "/* #region header */\nx\n/* #endregion */"),
        ("fsharp", "// #region title\nx\n// #endregion"),
    ] {
        assert_eq!(folds(lang, source), [(0, 2)], "{lang}");
    }
    assert_eq!(
        folds(
            "powershell",
            "#region main\nfoo\n#region x\n  a\n#endregion\n#endregion"
        ),
        [(0, 5), (2, 4)]
    );
    assert_eq!(
        folds(
            "fsharp",
            "(* #region abc *)\nlet a =\n  1\n(* #endregion *)"
        ),
        [(0, 3), (1, 2)]
    );
}

#[test]
fn lexical_regions_reject_unmatched_and_wrong_language_markers() {
    for source in [
        "#regional\nx\n#endregion",
        "#Region\nx\n#End Region",
        "x #region\ny\n#endregion",
    ] {
        assert!(folds("powershell", source).is_empty());
    }
    assert!(folds("r", "#region\na\n#endregion").is_empty());
    assert_eq!(folds("powershell", "#region a\n  body\nend"), [(0, 1)]);
}

#[test]
fn lexical_indentation_matches_two_column_tabs_and_includes_blank_lines() {
    assert_eq!(
        folds("dart", "outer\n  inner\n    body\n\n  tail\ndone"),
        [(0, 4), (1, 3)]
    );
    assert_eq!(folds("dart", "a\n  b\n\tc\n\nend\n"), [(0, 3)]);
    assert_eq!(folds("dart", "a\r\n  b\r\n"), [(0, 2)]);
}

#[test]
fn lexical_folding_limit_prefers_shallow_and_earlier_regions() {
    let source = "header\n  child\n    body\n".repeat(5001);
    let ranges = folds("dockerfile", &source);
    assert_eq!(ranges.len(), 5000);
    assert!(ranges
        .iter()
        .enumerate()
        .all(|(i, pair)| *pair == (i * 3, i * 3 + 2)));
}

#[test]
fn lexical_stylesheet_worker_folds_ignore_quoted_braces_and_keep_closing_lines() {
    for lang in ["scss", "less"] {
        assert_eq!(folds(lang, "// #region a\nx\n// #endregion"), [(0, 2)]);
        assert_eq!(folds(lang, ".outer {\ncolor:red;\n}"), [(0, 1)]);
        assert_eq!(folds(lang, "/* top\nfoo\n*/"), [(0, 2)]);
        assert_eq!(
            folds(lang, ".outer {\ncontent: \"}\";\n.inner {\ncolor:red; }\n}"),
            [(0, 3), (2, 3)]
        );
        assert_eq!(folds(lang, "/* unclosed\nfoo\n"), [(0, 2)]);
        assert!(folds(lang, "a{\nurl(http://example.com); }").is_empty());
        assert!(folds(lang, "foo\n  bar\nbaz").is_empty());
    }
}
