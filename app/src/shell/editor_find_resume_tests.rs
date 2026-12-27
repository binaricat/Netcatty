use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn closed_find_reuses_term_drops_scope_and_leaves_input_on_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("three.txt");
    let original = "猫-a 猫-b 猫-c\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    let selection = |ui: &mut VisualTestContext, count: usize| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let (body, _, range) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(body.len(), count);
            range
        })
    };
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫");
    let first = selection(&mut ui, 3);
    click(&mut ui, "editor-find-selection");
    assert_eq!(selection(&mut ui, 1), first);
    click(&mut ui, "editor-find-close");
    selection(&mut ui, 0);
    ui.simulate_keystrokes("f3");
    let second = selection(&mut ui, 3);
    assert_eq!(&original[second.start..second.end + 2], "猫-b");
    ui.simulate_keystrokes("escape");
    selection(&mut ui, 0);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-shift-g"
    } else {
        "shift-f3"
    });
    assert_eq!(selection(&mut ui, 3), first);
    ui.simulate_keystrokes("escape");
    selection(&mut ui, 0);
    ui.simulate_keystrokes("right");
    ui.simulate_keystrokes("shift-f3");
    let range = selection(&mut ui, 3);
    assert_eq!(range, first);
    ui.simulate_input("鸟");
    ui.run_until_parked();
    ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.find.query(), "猫");
        assert_eq!(modal.content, "鸟-a 猫-b 猫-c\r\n");
    });
}

#[::core::prelude::v1::test]
fn replace_from_selected_second_occurrence_saves_only_that_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.txt");
    let original = "apple apple\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("apple");
    ui.run_until_parked();
    click(&mut ui, "editor-find-next");
    click(&mut ui, "editor-find-close");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_input("莓");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    let expected = "apple 莓\r\n";
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            expected
        )
    });
    click(&mut ui, "editor-btn-save");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while std::fs::read_to_string(&path).unwrap() != expected {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(std::time::Instant::now() < end);
    }
}

#[::core::prelude::v1::test]
fn replace_respects_a_moved_caret_and_skips_matches_inside_inserted_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("three.txt");
    let original = "猫-a 猫-b 猫-c\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫");
    ui.run_until_parked();
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.replace");
    ui.simulate_input("猫🐾");
    ui.run_until_parked();
    let target = ui.update(|w, cx| {
        w.render_frame(cx);
        crate::chrome::editor::cursor_point(&key, original.find("-a").unwrap() + 1, cx)
    });
    ui.simulate_click(target, Modifiers::default());
    let check = |ui: &mut VisualTestContext, expected: &str, suffix: &str| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let (_, _, selection) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.content, expected);
            assert_eq!(&expected[selection.start..selection.end + 2], suffix);
        });
    };
    click(&mut ui, "editor-btn-replace-one");
    check(&mut ui, original, "猫-b");
    click(&mut ui, "editor-btn-replace-one");
    check(&mut ui, "猫-a 猫🐾-b 猫-c\r\n", "猫-c");
    click(&mut ui, "editor-btn-replace-one");
    check(&mut ui, "猫-a 猫🐾-b 猫🐾-c\r\n", "猫-a");
    let expected = "猫-a 猫🐾-b 猫🐾-c\r\n";
    click(&mut ui, "editor-btn-save");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while std::fs::read_to_string(&path).unwrap() != expected {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(std::time::Instant::now() < end);
    }
}

#[::core::prelude::v1::test]
fn open_find_tracks_clicks_before_arrows_shortcuts_and_replace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("three.txt");
    let original = "猫-a 猫-b 猫-c\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫");
    ui.run_until_parked();
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.replace");
    ui.simulate_input("鳥");
    let move_to = |ui: &mut VisualTestContext, needle: &str| {
        ui.run_until_parked();
        let target = ui.update(|w, cx| {
            w.render_frame(cx);
            crate::chrome::editor::cursor_point(&key, original.find(needle).unwrap(), cx)
        });
        ui.simulate_click(target, Modifiers::default());
    };
    let check = |ui: &mut VisualTestContext, expected: &str| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let (_, _, selection) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(&original[selection.start..selection.end + 2], expected);
        });
    };
    move_to(&mut ui, "b");
    click(&mut ui, "editor-find-next");
    check(&mut ui, "猫-c");
    // The decorated match did not change, but the real selection did.
    move_to(&mut ui, "b");
    ui.simulate_keystrokes("f3");
    check(&mut ui, "猫-c");
    move_to(&mut ui, "a");
    click(&mut ui, "editor-find-prev");
    check(&mut ui, "猫-a");
    move_to(&mut ui, "b");
    ui.simulate_keystrokes("shift-f3");
    check(&mut ui, "猫-b");
    click(&mut ui, "editor-btn-replace-one");
    click(&mut ui, "editor-btn-save");
    super::super::ui_test_support::wait(&mut ui, "save navigated match", |_| {
        std::fs::read_to_string(&path).unwrap() == "猫-a 鳥-b 猫-c\r\n"
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn cmd_e_finds_the_word_or_multiline_selection_without_stealing_focus() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("multi.txt");
    let original = "猫猫 abc\n猫猫 xyz";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    let check = |ui: &mut VisualTestContext, query: &str, count| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let (ranges, _, _) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(ranges.len(), count);
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.find.query(), query);
            assert_eq!(modal.content, original);
        });
    };
    ui.simulate_keystrokes("cmd-a left right cmd-e");
    check(&mut ui, "猫猫", 2);
    ui.read(|cx| {
        let (_, _, selection) = crate::chrome::editor::mounted_find_ranges(&key, cx);
        assert_eq!(
            selection,
            3..3,
            "Cmd+E must not replace the caret with a word selection"
        );
    });
    ui.simulate_keystrokes("cmd-a cmd-e");
    check(&mut ui, original, 1);
    ui.simulate_input("new body");
    ui.run_until_parked();
    ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.find.query(), original);
        assert_eq!(modal.content, "new body");
    });
}

#[::core::prelude::v1::test]
fn typing_with_open_find_does_not_replace_the_next_hit_on_repaint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("multi.txt");
    let original = "猫-a 猫-b\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫");
    ui.run_until_parked();
    click(&mut ui, "editor-find-close");
    ui.simulate_keystrokes("f3");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    for part in ["🐾", "鳥"] {
        ui.simulate_input(part);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    }
    let expected = "猫-a 🐾鳥-b\r\n";
    ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.find.query(), "猫");
        assert_eq!(modal.content, expected);
    });
    click(&mut ui, "editor-btn-save");
    super::super::ui_test_support::wait(&mut ui, "save typed text", |_| {
        std::fs::read_to_string(&path).unwrap() == expected
    });
}

#[::core::prelude::v1::test]
fn multi_selection_find_replaces_only_disjoint_hits_and_undoes_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disjoint.txt");
    let original = "cat cat cat\r\ncat";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        format!("modal-{}", modal.instance_id)
    });
    let primary = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    click(&mut ui, "editor-code-surface");
    // Select two occurrences, then move only the last selection past the middle cat.
    ui.simulate_keystrokes(&format!(
        "{primary}-a left {primary}-d {primary}-d {primary}-k {primary}-d {primary}-f"
    ));
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.find.query(), "cat");
    });
    click(&mut ui, "editor-find-selection");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let (body, overview, _) = crate::chrome::editor::mounted_find_ranges(&key, cx);
        assert_eq!(body, vec![0..3, 8..11]);
        assert_eq!(overview, body);
    });
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.replace");
    ui.simulate_input("猫🐾");
    ui.run_until_parked();
    click(&mut ui, "editor-btn-replace-all");
    super::tests::until(&mut ui, &shell, |s| {
        s.editor_state.modal.as_ref().unwrap().content == "猫🐾 cat 猫🐾\r\ncat"
    });
    click(&mut ui, "editor-find-close");
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(&format!("{primary}-z"));
    super::tests::until(&mut ui, &shell, |s| {
        let modal = s.editor_state.modal.as_ref().unwrap();
        modal.content == original && !modal.is_dirty()
    });
}

#[::core::prelude::v1::test]
fn multi_selection_find_keeps_gaps_during_typing_backspace_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disjoint-typing.txt");
    let original = "cat cat cat\r\ncat";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.read(|cx| {
        let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
        format!("modal-{}", modal.instance_id)
    });
    let primary = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(&format!(
        "{primary}-a left {primary}-d {primary}-d {primary}-k {primary}-d {primary}-f"
    ));
    ui.run_until_parked();
    click(&mut ui, "editor-find-selection");
    click(&mut ui, "editor.find");
    ui.simulate_keystrokes(&format!("{primary}-shift-l"));

    // The middle and final cat must never become search hits, even when both
    // selected matches temporarily disappear and then reappear at new offsets.
    let check = |ui: &mut VisualTestContext, expected: &str, hits: &[std::ops::Range<usize>]| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.content, expected);
            assert_eq!(modal.find.query(), "cat");
            let (body, overview, _) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(body.as_slice(), hits, "body after {expected:?}");
            assert_eq!(overview, body);
        });
    };
    check(&mut ui, original, &[0..3, 8..11]);
    for (key, expected) in [
        ("x", "x cat x\r\ncat"),
        ("c", "xc cat xc\r\ncat"),
        ("a", "xca cat xca\r\ncat"),
    ] {
        ui.simulate_keystrokes(key);
        check(&mut ui, expected, &[]);
    }
    ui.simulate_keystrokes("t");
    check(&mut ui, "xcat cat xcat\r\ncat", &[1..4, 10..13]);
    ui.simulate_keystrokes("backspace");
    check(&mut ui, "xca cat xca\r\ncat", &[]);

    // GPUI may group adjacent character insertions into one undo record.
    for _ in 0..5 {
        ui.simulate_keystrokes(&format!("{primary}-z"));
        ui.run_until_parked();
        if ui.read(|cx| shell.read(cx).editor_state.modal.as_ref().unwrap().content == original) {
            break;
        }
    }
    check(&mut ui, original, &[0..3, 8..11]);
    // Deleting all matches leaves two empty anchors. Retyping must expand
    // each independently, even with a multibyte prefix.
    click(&mut ui, "editor.find");
    ui.simulate_keystrokes("alt-enter");
    ui.run_until_parked();
    ui.simulate_keystrokes("backspace");
    check(&mut ui, " cat \r\ncat", &[]);
    ui.simulate_input("猫cat");
    check(&mut ui, "猫cat cat 猫cat\r\ncat", &[3..6, 14..17]);
}
