use super::*;
#[::core::prelude::v1::test]
fn multiline_regex_current_replacement_uses_original_byte_offsets() {
    let mut editor = CodeEditorState::default();
    editor.open_file(
        "a.txt".into(),
        "/a.txt".into(),
        "local".into(),
        "猫🐾\r\n河\r\n猫🐾\r\n河\r\n".into(),
    );
    editor.apply(EditorAction::ToggleFindRegex);
    editor.apply(EditorAction::SetFindQuery(r"(猫🐾)\n(河)".into()));
    editor.apply(EditorAction::SetReplaceQuery(r"$2\n$1".into()));
    editor.apply(EditorAction::FindNext);
    editor.apply(EditorAction::ReplaceCurrent);
    assert_eq!(
        editor.active_tab().unwrap().content,
        "猫🐾\r\n河\r\n河\r\n猫🐾\r\n"
    );
}

#[::core::prelude::v1::test]
fn monaco_document_ranges_whole_separators_captures_lookaround_and_limits() {
    let mut s = DocumentFind::default();
    s.find_query = ".".into();
    s.find_whole_word = true;
    assert_eq!(s.matches_in("a.b").ranges, vec![1..2]);
    s.find_query = "猫".into();
    assert_eq!(s.matches_in("子猫 猫吧,猫!").len(), 1);
    s.find_regex = true;
    s.find_whole_word = false;
    s.find_query = r"(?<=:)(a)(b)\2".into();
    let re = s.search_regex().unwrap();
    let captures = re.captures(":abb").unwrap().unwrap();
    assert_eq!(
        expand_replacement(&captures, r"\U$2-\u$1-$&-$$-\n", false),
        "B-A-abb-$-\n"
    );
    assert_eq!(preserve_case("FOX-red", "small-MOON"), "SMALL-moon");
    assert_eq!(preserve_case("one_TWO", "New_tree"), "new_TREE");
    assert_eq!(preserve_case("Cat", "dog"), "Dog");
    assert_eq!(expand_replacement(&captures, "FOX", true), "fox");
    assert_eq!(expand_replacement(&captures, "FOX$1", true), "FOXa");
    s.find_query = "[".into();
    assert_eq!(s.matches_in("[").len(), 0);
    s.find_query = " ".into();
    assert_eq!(s.matches_in(&" ".repeat(20_100)).len(), 19_999);
}

#[::core::prelude::v1::test]
fn replace_current_skips_inserted_hits_and_wraps_at_the_last_match() {
    let mut editor = CodeEditorState::default();
    editor.open_file(
        "a.txt".into(),
        "/a.txt".into(),
        "local".into(),
        "猫 猫 猫".into(),
    );
    editor.apply(EditorAction::SetFindQuery("猫".into()));
    editor.apply(EditorAction::SetReplaceQuery("猫🐾猫".into()));
    for (expected, next) in [
        ("猫🐾猫 猫 猫", 2),
        ("猫🐾猫 猫🐾猫 猫", 4),
        ("猫🐾猫 猫🐾猫 猫🐾猫", 0),
    ] {
        editor.apply(EditorAction::ReplaceCurrent);
        let tab = editor.active_tab().unwrap();
        assert_eq!(tab.content, expected);
        assert_eq!(tab.find.find_match_index, next);
    }
}

#[::core::prelude::v1::test]
fn scoped_replace_grows_only_the_selected_repeat_and_advances_zero_width_hits() {
    let mut editor = CodeEditorState::default();
    editor.open_file(
        "a.txt".into(),
        "/a.txt".into(),
        "local".into(),
        "aaaa".into(),
    );
    editor.apply(EditorAction::SetFindQuery("a".into()));
    editor.apply(EditorAction::SetFindScope(Some(vec![1..2])));
    editor.apply(EditorAction::SetReplaceQuery("aa".into()));
    editor.apply(EditorAction::ReplaceCurrent);
    assert_eq!(editor.active_tab().unwrap().find_scope, Some(vec![1..3]));
    editor.apply(EditorAction::ReplaceAll);
    assert_eq!(editor.active_tab().unwrap().content, "aaaaaaa");
    assert_eq!(editor.active_tab().unwrap().find_scope, Some(vec![1..5]));
    editor.apply(EditorAction::SetFindScope(None));
    editor.apply(EditorAction::ToggleFindRegex);
    editor.apply(EditorAction::OpenFind {
        seed: None,
        start: 0,
        caret: 0,
    });
    editor.apply(EditorAction::SetFindQuery("(?=a)".into()));
    editor.apply(EditorAction::SetReplaceQuery("🐾".into()));
    editor.apply(EditorAction::ReplaceCurrent);
    assert_eq!(
        editor.active_tab().unwrap().find.replacement_selection,
        Some(5..5)
    );
}

#[::core::prelude::v1::test]
fn selection_navigation_skips_zero_width_edges_and_wraps() {
    let find = DocumentFind {
        find_regex: true,
        find_query: "(?=x)".into(),
        ..Default::default()
    };
    let adjacent = |selection, backwards| {
        find.adjacent(" x x x", None, selection, backwards)
            .map(|hit| hit.0)
    };
    assert_eq!(adjacent(1..3, false), Some(2));
    assert_eq!(adjacent(3..5, true), Some(0));
    assert_eq!(adjacent(1..1, true), Some(2));
    assert_eq!(adjacent(5..5, false), Some(0));
    assert_eq!(find.adjacent("", None, 0..0, false), None);
}

#[::core::prelude::v1::test]
fn find_beyond_highlight_limit_wraps_and_replaces_the_exact_utf8_hit() {
    let mut editor = CodeEditorState::default();
    let prefix = "猫 ".repeat(HIGHLIGHT_LIMIT);
    let text = format!("{prefix}猫 猫");
    editor.open_file("a".into(), "/a".into(), "lab".into(), text.clone());
    editor.apply(EditorAction::SetFindQuery("猫".into()));
    let verify = |editor: &CodeEditorState, index: usize, start: usize| {
        let tab = editor.active_tab().unwrap();
        let hits = tab.find.matches_in(&tab.content);
        assert_eq!(hits.len(), HIGHLIGHT_LIMIT);
        assert_eq!(tab.find.find_match_index, index);
        assert_eq!(hits.current(), Some(&(start..start + 3)));
    };
    editor.select_nearest_match(prefix.len() - 4);
    editor.apply(EditorAction::FindNext);
    verify(&editor, HIGHLIGHT_LIMIT, prefix.len());
    editor.apply(EditorAction::FindNext);
    verify(&editor, HIGHLIGHT_LIMIT + 1, text.len() - 3);
    editor.apply(EditorAction::FindNext);
    verify(&editor, 0, 0);
    editor.apply(EditorAction::FindPrev);
    verify(&editor, HIGHLIGHT_LIMIT + 1, text.len() - 3);
    editor.resume_find(None, text.len() - 3..text.len(), true);
    verify(&editor, HIGHLIGHT_LIMIT, prefix.len());
    editor.apply(EditorAction::SetReplaceQuery("🐾".into()));
    editor.apply(EditorAction::ReplaceCurrent);
    assert_eq!(
        editor.active_tab().unwrap().content,
        format!("{prefix}🐾 猫")
    );
    verify(&editor, HIGHLIGHT_LIMIT, prefix.len() + 5);
    editor.apply(EditorAction::ReplaceAll);
    assert_eq!(
        editor.active_tab().unwrap().content,
        format!("{}🐾", "🐾 ".repeat(HIGHLIGHT_LIMIT + 1))
    );
}

#[::core::prelude::v1::test]
fn find_beyond_highlight_limit_keeps_scoped_zero_width_hits_on_crlf_boundaries() {
    let text = "x\r\n".repeat(HIGHLIGHT_LIMIT + 4);
    let scope = [3..text.len() - 3];
    let find = DocumentFind {
        find_query: "(?=x)".into(),
        find_regex: true,
        find_match_index: HIGHLIGHT_LIMIT + 1,
        ..Default::default()
    };
    let last = text.len() - 6;
    let hits = find.matches_in_scope(&text, Some(&scope));
    assert_eq!(hits.len(), HIGHLIGHT_LIMIT);
    assert_eq!(hits.current(), Some(&(last..last)));
    assert_eq!(
        find.adjacent(&text, Some(&scope), last..last, false),
        Some((0, 3..3))
    );
    assert_eq!(
        find.adjacent(&text, Some(&scope), 3..3, true),
        Some((HIGHLIGHT_LIMIT + 1, last..last))
    );
}

#[::core::prelude::v1::test]
fn scoped_regex_uses_only_selected_text_and_multiline_expands_to_whole_lines() {
    let lines = "first\r\nsecond\r\nthird";
    assert_eq!(selection_scope(lines, 2..8), Some(0..13));
    assert_eq!(selection_scope(lines, 2..7), Some(0..5));
    assert_eq!(selection_scope(lines, 2..4), Some(2..4));
    for action in [EditorAction::ReplaceCurrent, EditorAction::ReplaceAll] {
        let mut editor = CodeEditorState::default();
        editor.open_file("x".into(), "/x".into(), "local".into(), "猫ab猫".into());
        editor.apply(EditorAction::ToggleFindRegex);
        editor.apply(EditorAction::SetFindScope(Some(vec![3..5])));
        editor.apply(EditorAction::SetFindQuery("^(a)(b)$".into()));
        editor.apply(EditorAction::SetReplaceQuery("$2$1".into()));
        editor.apply(action);
        assert_eq!(editor.active_tab().unwrap().content, "猫ba猫");
    }
}

#[::core::prelude::v1::test]
fn scoped_find_sorts_and_merges_overlaps_but_keeps_touching_segments_independent() {
    let mut editor = CodeEditorState::default();
    editor.open_file("a".into(), "/a".into(), "lab".into(), "abcdef".into());
    editor.apply(EditorAction::ToggleFindRegex);
    editor.set_find_scope(Some(vec![2..5, 0..3]));
    let inspect = |editor: &mut CodeEditorState, query: &str| {
        editor.apply(EditorAction::SetFindQuery(query.into()));
        let (find, text, ranges) = editor.searched_document().unwrap();
        find.matches_in_scope(text, ranges).ranges
    };
    assert_eq!(inspect(&mut editor, "^.*$"), [0..5]);
    editor.set_find_scope(Some(vec![3..6, 0..3]));
    assert_eq!(inspect(&mut editor, "^.*$"), [0..3, 3..6]);
    assert!(inspect(&mut editor, "cd").is_empty());
    assert!(inspect(&mut editor, "(?<=c)d").is_empty());
    assert_eq!(inspect(&mut editor, "(?=d)"), [3..3]);
    editor.apply(EditorAction::SetReplaceQuery("猫".into()));
    editor.apply(EditorAction::ReplaceCurrent);
    let tab = editor.active_tab().unwrap();
    assert_eq!(tab.content, "abc猫def");
    assert_eq!(tab.find_scope, Some(vec![0..3, 3..9]));
}

#[::core::prelude::v1::test]
fn scoped_find_undo_redo_keeps_the_gap_out_of_scope_and_tracks_row_decorations() {
    let mut editor = CodeEditorState::default();
    let before = "a\r\na\r\na";
    let after = "猫🐾\r\na\r\n猫🐾";
    editor.open_file("a".into(), "/a".into(), "lab".into(), before.into());
    editor.set_find_scope(Some(vec![6..7, 0..1]));
    editor.apply(EditorAction::SetFindQuery("a".into()));
    editor.apply(EditorAction::SetReplaceQuery("猫🐾".into()));
    editor.apply(EditorAction::ReplaceAll);
    let tab = editor.active_tab().unwrap();
    let id = tab.id.clone();
    assert_eq!(tab.content, after);
    for (text, ranges) in [
        (before, vec![0..1, 6..7]),
        (after, vec![0..7, 12..19]),
        (before, vec![0..1, 6..7]),
    ] {
        editor.apply(EditorAction::UpdateContent {
            tab_id: id.clone(),
            content: text.into(),
        });
        let (find, text, scope) = editor.searched_document().unwrap();
        assert_eq!(scope, Some(ranges.as_slice()));
        let hits = find.matches_in_scope(text, scope);
        assert_eq!(hits.scope_rows, [0..1, 2..3]);
        if text == before {
            assert_eq!(hits.ranges, ranges);
        } else {
            assert!(hits.ranges.is_empty());
        }
    }
}
