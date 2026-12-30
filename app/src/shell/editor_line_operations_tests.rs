use super::super::ui_test_support::{click, window};
use super::*;

#[::core::prelude::v1::test]
fn move_copy_undo_type_and_save_crlf_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("three.txt");
    let original = "文🐾\r\nriver\r\nend";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let (begin, undo) = if cfg!(target_os = "macos") {
        ("cmd-a left", "cmd-z")
    } else {
        ("ctrl-a left", "ctrl-z")
    };
    let (copy_down, copy_up) = if cfg!(target_os = "linux") {
        ("ctrl-alt-shift-down", "ctrl-alt-shift-up")
    } else {
        ("alt-shift-down", "alt-shift-up")
    };
    ui.simulate_keystrokes(begin);
    ui.simulate_keystrokes("alt-up");
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes("down right right");
    for (command, expected) in [
        ("alt-up", "river\r\n文🐾\r\nend"),
        (copy_down, "river\r\nriver\r\n文🐾\r\nend"),
        ("alt-down", "river\r\n文🐾\r\nriver\r\nend"),
        (copy_up, "river\r\n文🐾\r\nriver\r\nriver\r\nend"),
        (undo, "river\r\n文🐾\r\nriver\r\nend"),
        ("x", "river\r\n文🐾\r\nrixver\r\nend"),
    ] {
        ui.simulate_keystrokes(command);
        assert_eq!(text(&mut ui), expected, "after {command}");
    }
    click(&mut ui, "editor-btn-save");
    crate::shell::ui_test_support::wait(&mut ui, "save moved lines", |_| {
        std::fs::read_to_string(&path).is_ok_and(|s| s == "river\r\n文🐾\r\nrixver\r\nend")
    });
}

#[::core::prelude::v1::test]
fn move_adjacent_cursors_and_move_across_final_newline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.txt");
    let original = "a\r\nb\r\nc\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let text = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.read(|cx| {
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .content
                .clone()
        })
    };
    let (begin, undo, end) = if cfg!(target_os = "macos") {
        ("cmd-a left cmd-alt-down", "cmd-z", "cmd-a right")
    } else if cfg!(target_os = "linux") {
        ("ctrl-a left alt-shift-down", "ctrl-z", "ctrl-a right")
    } else {
        ("ctrl-a left ctrl-alt-down", "ctrl-z", "ctrl-a right")
    };
    ui.simulate_keystrokes(begin);
    ui.simulate_keystrokes("alt-down");
    assert_eq!(text(&mut ui), "c\r\na\r\nb\r\n");
    ui.simulate_keystrokes("x");
    assert_eq!(text(&mut ui), "c\r\nxa\r\nxb\r\n");
    ui.simulate_keystrokes(undo);
    ui.simulate_keystrokes(undo);
    assert_eq!(text(&mut ui), original);
    ui.simulate_keystrokes(end);
    ui.simulate_keystrokes("up alt-down");
    assert_eq!(text(&mut ui), "a\r\nb\r\n\r\nc");
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[::core::prelude::v1::test]
fn whole_line_commands_preserve_indentation_selection_undo_and_saved_crlf() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("line-commands.txt");
    let original = "  文🐾\r\nrow\r\nrow\r\nend";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let p = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let mut check = |keys: &str, expected: &str| {
        ui.simulate_keystrokes(&keys.replace("primary", p));
        ui.run_until_parked();
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).editor_state.modal.as_ref().unwrap().content,
                expected,
                "{keys}"
            );
        });
    };
    check(
        "primary-a left right primary-enter x",
        "  文🐾\r\n  x\r\nrow\r\nrow\r\nend",
    );
    check("primary-shift-k", original);
    check("primary-z", "  文🐾\r\n  x\r\nrow\r\nrow\r\nend");
    check("primary-shift-k", original);
    check(
        "primary-a left primary-shift-enter z",
        "z\r\n  文🐾\r\nrow\r\nrow\r\nend",
    );
    check(
        "primary-a left down down right primary-d primary-d primary-shift-k",
        "z\r\n  文🐾\r\nend",
    );
    click(&mut ui, "editor-btn-save");
    crate::shell::ui_test_support::wait(&mut ui, "save line commands", |_| {
        std::fs::read_to_string(&path).is_ok_and(|s| s == "z\r\n  文🐾\r\nend")
    });
}

#[::core::prelude::v1::test]
fn expand_line_selection_repeats_and_replaces_all_selected_rows_in_one_edit() {
    let original = "文🐾\r\nrow\r\nline\r\nrow\r\nend";
    navigation_edits(
        "lines.txt",
        original,
        &[
            (
                "primary-a left right primary-l primary-l x",
                "xline\r\nrow\r\nend",
            ),
            ("primary-z", original),
            (
                "primary-a right primary-l z",
                "文🐾\r\nrow\r\nline\r\nrow\r\nz",
            ),
            ("primary-z", original),
            (
                "primary-a left down right primary-d primary-d primary-l z",
                "文🐾\r\nzline\r\nzend",
            ),
        ],
    );
}

#[::core::prelude::v1::test]
fn jump_to_bracket_uses_next_enclosing_and_matching_pairs_and_skips_json_strings() {
    let original = r#" {"x": "[", "n": 12}"#;
    let end = r#" {"x": "[", "n": 12x}"#;
    navigation_edits(
        "brackets.json",
        original,
        &[
            (r"primary-a left primary-shift-\ primary-shift-\ x", end),
            ("primary-z", original),
            (
                r"primary-a right primary-shift-\ x",
                r#" x{"x": "[", "n": 12}"#,
            ),
            ("primary-z", original),
            (r"primary-a left right right right primary-shift-\ x", end),
        ],
    );
}

#[::core::prelude::v1::test]
fn jump_to_bracket_handles_multiple_cursors_and_merges_coincident_targets() {
    let original = "[{word word}, {word}]";
    navigation_edits(
        "pairs.js",
        original,
        &[
            (
                r"primary-a left right right right primary-d primary-d primary-d primary-shift-\ x",
                "[{word wordx}, {wordx}]",
            ),
            ("primary-z", original),
            (
                r"primary-a right primary-shift-\ x",
                "x[{word word}, {word}]",
            ),
        ],
    );
}

fn navigation_edits(name: &str, original: &str, steps: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let p = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    for (keys, expected) in steps {
        ui.simulate_keystrokes(&keys.replace("primary", p));
        ui.run_until_parked();
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).editor_state.modal.as_ref().unwrap().content,
                *expected,
                "{keys}"
            )
        });
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    click(&mut ui, "editor-btn-save");
    crate::shell::ui_test_support::wait(&mut ui, "save after navigation", |_| {
        std::fs::read_to_string(&path).is_ok_and(|s| s == steps.last().unwrap().1)
    });
}

#[::core::prelude::v1::test]
fn add_cursors_to_line_ends_keeps_blank_rows_partial_end_and_crlf() {
    let original = "文🐾\r\n\r\nlast\r\n";
    navigation_edits(
        "ends.txt",
        original,
        &[
            ("primary-a alt-shift-i x", "文🐾x\r\nx\r\nlastx\r\n"),
            ("primary-z", original),
            (
                "primary-a left right shift-down shift-down alt-shift-i z",
                "文🐾z\r\nz\r\nlzast\r\n",
            ),
            ("primary-z", original),
            (
                "primary-a left primary-l alt-shift-i x",
                "文🐾x\r\n\r\nlast\r\n",
            ),
        ],
    );
}

#[::core::prelude::v1::test]
fn cursor_undo_restores_previous_multi_selection_without_undoing_text() {
    let original = "row row row\r\nend";
    navigation_edits(
        "cursor.txt",
        original,
        &[
            (
                "primary-a left right primary-d primary-d primary-d primary-u x",
                "x x row\r\nend",
            ),
            ("primary-z", original),
            (
                "primary-a left right right primary-u z",
                "rzow row row\r\nend",
            ),
            ("primary-u x", "rzxow row row\r\nend"),
            ("primary-a alt-shift-i primary-u y", "y"),
        ],
    );
}

#[::core::prelude::v1::test]
fn next_occurrence_expands_each_cursor_without_discarding_distinct_words() {
    let original = "猫\r\n\r\nriver\r\ncat\r\n";
    navigation_edits(
        "words.txt",
        original,
        &[
            ("primary-a alt-shift-i primary-d x", "x\r\nx\r\nx\r\nx\r\n"),
            ("primary-z", original),
            (
                "primary-a alt-shift-i primary-d primary-d z",
                "z\r\nz\r\nz\r\nz\r\n",
            ),
        ],
    );
}

#[::core::prelude::v1::test]
fn change_all_shortcut_distinguishes_word_and_manual_selection() {
    let original = "cat Cat cats cat";
    navigation_edits(
        "all.txt",
        original,
        &[
            ("primary-a left right primary-f2 x", "x Cat cats x"),
            ("primary-z", original),
            (
                "primary-a left shift-right shift-right shift-right primary-f2 y",
                "y y ys y",
            ),
        ],
    );
}

#[::core::prelude::v1::test]
fn select_occurrences_from_find_field_honors_regex_and_search_selection_scope() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scope.txt");
    let original = "a1 a2\r\na3 a4";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let p = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    ui.simulate_keystrokes(&format!("{p}-a left {p}-l {p}-f"));
    ui.run_until_parked();
    click(&mut ui, "editor-find-selection");
    click(&mut ui, "editor-find-regex");
    ui.simulate_keystrokes(&format!("{p}-a"));
    ui.simulate_input("a[0-9]");
    ui.run_until_parked();
    ui.read(|cx| {
        let doc = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(doc.find.query(), "a[0-9]");
    });
    ui.simulate_keystrokes(&format!("{p}-shift-l z"));
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            "z z\r\na3 a4"
        )
    });
    click(&mut ui, "editor-btn-save");
    crate::shell::ui_test_support::wait(&mut ui, "save matching words", |_| {
        std::fs::read_to_string(&path).is_ok_and(|s| s == "z z\r\na3 a4")
    });
}

#[::core::prelude::v1::test]
fn skip_occurrence_moves_last_selection_wraps_and_cancels_unknown_second_keys() {
    let original = "cat cat cat";
    navigation_edits(
        "skip.txt",
        original,
        &[
            (
                "primary-a left primary-d primary-d primary-k primary-d x",
                "x cat x",
            ),
            ("primary-z", original),
            (
                "primary-a left primary-d primary-k primary-d x",
                "cat x cat",
            ),
            ("primary-z", original),
            (
                "primary-a right primary-d primary-k primary-d x",
                "x cat cat",
            ),
            ("primary-z", original),
            (
                "primary-a left primary-d primary-k escape primary-d x",
                "x x cat",
            ),
            ("primary-z", original),
            (
                "primary-a left primary-d primary-k q primary-d x",
                "x x cat",
            ),
            ("primary-z", original),
            ("primary-a left primary-k primary-d x", "x cat cat"),
        ],
    );
}

#[::core::prelude::v1::test]
fn skip_occurrence_prefix_expires_and_cannot_move_to_another_document() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.txt");
    let second = dir.path().join("second.txt");
    let original = "cat cat cat";
    for path in [&first, &second] {
        std::fs::write(path, original).unwrap();
    }
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    let p = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &first);
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(&format!("{p}-a left {p}-d {p}-k"));
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_secs(6));
    ui.simulate_keystrokes(&format!("{p}-d x"));
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            "x x cat"
        )
    });
    ui.simulate_keystrokes(&format!("{p}-z {p}-a left {p}-d {p}-k"));
    click(&mut ui, "editor-btn-modal-close");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &second);
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(&format!("{p}-a left {p}-d {p}-d x"));
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            "x x cat"
        )
    });
}

#[::core::prelude::v1::test]
fn comment_chords_add_layers_remove_only_commented_lines_and_keep_crlf() {
    let original = "  // one\r\n  two\r\n\r\n    猫";
    let plain = "  one\r\n  two\r\n\r\n    猫";
    let once = "  // // one\r\n  // two\r\n\r\n  //   猫";
    let twice = "  // // // one\r\n  // // two\r\n\r\n  // //   猫";
    navigation_edits(
        "layers.js",
        original,
        &[
            ("primary-a primary-k primary-c", once),
            ("primary-k primary-c", twice),
            ("primary-z", once),
            ("primary-a primary-k primary-u", original),
            ("primary-k primary-u", plain),
            ("primary-k primary-u", plain),
        ],
    );
}

#[::core::prelude::v1::test]
fn comment_chords_edit_same_line_once_and_restore_multiple_selections() {
    let original = "word word\r\n  keep\r\nword";
    let once = "# word word\r\n  keep\r\n# word";
    navigation_edits(
        "ranges.py",
        original,
        &[
            ("primary-a left primary-shift-l primary-k primary-c", once),
            ("primary-k primary-u", original),
            ("primary-k primary-c", once),
            ("x", "# x x\r\n  keep\r\n# x"),
        ],
    );
}

#[::core::prelude::v1::test]
fn comment_chords_fall_back_to_block_for_html() {
    let original = "<div>\n猫\n</div>";
    let commented = "<!-- <div>\n猫\n</div> -->";
    navigation_edits(
        "index.html",
        original,
        &[
            ("primary-a primary-k primary-c", commented),
            ("primary-k primary-c", original),
            ("primary-k primary-u", commented),
        ],
    );
}

#[::core::prelude::v1::test]
fn comment_chords_keep_html_caret_and_do_not_replace_the_entire_line_on_input() {
    navigation_edits(
        "caret.html",
        "<div>猫</div>",
        &[
            (
                "primary-a left right primary-k primary-c",
                "<!-- <div>猫</div> -->",
            ),
            ("x", "<!-- <xdiv>猫</div> -->"),
            ("primary-k primary-u", "<xdiv>猫</div>"),
            ("y", "<xydiv>猫</div>"),
        ],
    );
}

#[::core::prelude::v1::test]
fn trim_trailing_whitespace_chord_keeps_crlf_and_all_selected_words() {
    let source = "word   \r\n  word\t \r\n   \r\n  abc   ";
    let trimmed = "word\r\n  word\r\n\r\n  abc";
    navigation_edits(
        "trailing.txt",
        source,
        &[
            (
                "primary-a left primary-shift-l primary-k primary-x",
                trimmed,
            ),
            ("primary-z", source),
            (
                "primary-a left primary-shift-l primary-k primary-x",
                trimmed,
            ),
            ("x", "x\r\n  x\r\n\r\n  abc"),
        ],
    );
}

#[::core::prelude::v1::test]
fn trim_chord_leaves_multiline_javascript_string_whitespace_alone() {
    navigation_edits(
        "trailing.js",
        "//  trailing  \r\nconst x = `hello   \r\nmore   \r\nend`;   ",
        &[(
            "primary-a left primary-k primary-x",
            "//  trailing\r\nconst x = `hello   \r\nmore   \r\nend`;",
        )],
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn join_lines_collapses_padding_keeps_caret_and_undoes_in_one_step() {
    let source = "猫🐾  \r\n    two\r\n   \r\n  abc   ";
    navigation_edits(
        "join.txt",
        source,
        &[
            ("primary-a left ctrl-j", "猫🐾 two\r\n   \r\n  abc   "),
            ("x", "猫🐾 xtwo\r\n   \r\n  abc   "),
            ("primary-z", "猫🐾 two\r\n   \r\n  abc   "),
            ("primary-z", source),
            ("primary-a ctrl-j", "猫🐾 two abc   "),
            ("x", "x"),
        ],
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn overlapping_join_commands_keep_both_word_selections() {
    let original = "word here\r\nword next\r\nlast";
    navigation_edits(
        "overlap.txt",
        original,
        &[
            ("primary-a left primary-shift-l ctrl-j", original),
            ("x", "x here\r\nx next\r\nlast"),
        ],
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn delete_to_end_joins_only_at_line_end_and_undoes() {
    let text = "猫🐾\r\n  two\r\n3";
    navigation_edits(
        "end.txt",
        text,
        &[
            ("primary-a left right ctrl-k", "猫\r\n  two\r\n3"),
            ("primary-z", text),
            (
                "primary-a left right right primary-delete",
                "猫🐾  two\r\n3",
            ),
            ("x", "猫🐾x  two\r\n3"),
        ],
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn delete_to_start_joins_only_at_line_start() {
    navigation_edits(
        "begin.txt",
        "abc\r\n  two\r\n3",
        &[
            ("primary-a left down primary-backspace", "abc  two\r\n3"),
            ("x", "abcx  two\r\n3"),
        ],
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn delete_to_edge_respects_direction_for_multi_selections() {
    let text = "word 1\r\nnext word 2\r\nother";
    navigation_edits(
        "many.txt",
        text,
        &[
            (
                "primary-a left primary-shift-l ctrl-k",
                " 1\r\nnext  2\r\nother",
            ),
            ("primary-z", text),
            (
                "primary-a left primary-shift-l primary-backspace",
                " 1\r\n 2\r\nother",
            ),
            ("x", "x 1\r\nx 2\r\nother"),
        ],
    );
}

#[::core::prelude::v1::test]
fn selection_find_f3_uses_document_match_without_stealing_find_input_focus() {
    use gpui_kit::test::TestWindowExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selection.txt");
    let original = "a.b axb a.b";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let p = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(&format!("{p}-a left {p}-f"));
    ui.run_until_parked();
    click(&mut ui, "editor-find-regex");
    ui.simulate_input("a[.]b");
    ui.run_until_parked();
    for (keys, expected) in [(format!("{p}-f3"), 8..11), (format!("{p}-shift-f3"), 0..3)] {
        ui.simulate_keystrokes(&keys);
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.find.query(), r"a\.b");
            let key = format!("modal-{}", modal.instance_id);
            let (ranges, _, selection) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(ranges, vec![0..3, 8..11]);
            assert_eq!(selection, expected);
        });
    }
    ui.simulate_keystrokes(&format!("{p}-a"));
    ui.simulate_input("axb");
    ui.run_until_parked();
    ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.find.query(), "axb");
        assert_eq!(modal.content, original);
    });
}
