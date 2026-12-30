use super::*;

#[::core::prelude::v1::test]
fn bounded_history_preserves_the_forward_stack_on_failed_navigation() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    for index in 1..=54 {
        tab.navigate_to(&format!("/f{index}"));
        tab.confirm_directory();
    }
    assert_eq!(tab.history.len(), 50);
    assert_eq!(tab.history[0], "/f5");
    assert_eq!(tab.history_index, 49);
    tab.navigate_to("/unreadable");
    tab.restore_directory();
    assert_eq!(tab.history[0], "/f5");
    assert!(tab.go_back());
    tab.confirm_directory();
    tab.navigate_to("/f53/");
    assert!(tab.can_go_forward());
    tab.navigate_to("/missing");
    tab.restore_directory();
    assert_eq!(tab.current_path, "/f53");
    assert!(tab.go_forward());
    tab.confirm_directory();
    assert_eq!(tab.current_path, "/f54");
    assert!(tab.go_back());
    tab.confirm_directory();
    tab.navigate_to("/branch");
    tab.confirm_directory();
    assert_eq!(tab.history.len(), 50);
    assert!(!tab.can_go_forward());
}

fn current_crumb_id(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) -> &'static str {
    let index = ui.read(|cx| {
        shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .current_path
            .split('/')
            .filter(|v| !v.is_empty())
            .count()
            - 1
    });
    Box::leak(format!("sftp-bc-left-{index}").into_boxed_str())
}

fn open_current_crumb(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    let id = current_crumb_id(ui, shell);
    let position = ui
        .debug_bounds(id)
        .unwrap()
        .center();
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    for click_count in [1, 2] {
        ui.simulate_event(MouseDownEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.run_until_parked();
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .path_edit
            .is_some())
    });
}

#[::core::prelude::v1::test]
fn crumb_completion_bookmark_and_history_stay_in_their_pane() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let settle = |ui: &mut VisualTestContext, expected: &str| {
        let path = root.path().join(expected);
        wait(ui, expected, |ui| {
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                let tab = state.left.active_tab().unwrap();
                assert_eq!(
                    state.right.active_tab().unwrap().current_path,
                    root.path().join("target").to_str().unwrap()
                );
                !tab.loading
                    && tab.path_edit.is_none()
                    && tab.current_path == path.to_str().unwrap()
            })
        });
    };
    click(&mut ui, "sftp-bookmarks-right");
    open_current_crumb(&mut ui, &shell);
    ui.simulate_keystrokes("f o l d e r up tab");
    ui.run_until_parked();
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(tab.path_input.ends_with("/source/folder"));
        assert!(tab.current_path.ends_with("/source"));
    });
    ui.simulate_keystrokes("enter");
    settle(&mut ui, "source/folder");
    click(&mut ui, "sftp-back-left");
    settle(&mut ui, "source");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.left.active_tab_mut().unwrap().reconnecting = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-fwd-left");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            assert!(tab.current_path.ends_with("/source"));
            tab.reconnecting = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-fwd-left");
    settle(&mut ui, "source/folder");
    click(&mut ui, "sftp-back-left");
    settle(&mut ui, "source");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-item-left-0");
    settle(&mut ui, "target");
    ui.read(|cx| {
        assert!(!shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .can_go_forward())
    });
    click(&mut ui, "sftp-back-left");
    settle(&mut ui, "source");
    open_current_crumb(&mut ui, &shell);
    ui.simulate_keystrokes("f o l d e r");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let field = ui.debug_bounds("sftp-path-edit-left").unwrap();
    let choices = ui.debug_bounds("sftp-path-suggestions-left").unwrap();
    assert_eq!(field.size.height, gpui_kit::px(20.));
    assert_eq!(choices.top() - field.bottom(), gpui_kit::px(4.));
    assert_eq!(choices.left(), field.left());
    assert_eq!(choices.right(), field.right());
    assert!(choices.size.height <= gpui_kit::px(192.));
    click(&mut ui, "sftp-path-choice-left-0");
    settle(&mut ui, "source/folder");
}

#[::core::prelude::v1::test]
fn list_enter_does_not_inherit_double_click_transfer() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-row-left-0");
    ui.simulate_keystrokes("shift-down enter");
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.sftp_state.selected_paths(Left).len(), 2);
        assert!(s.editor_state.file_opener.is_none());
        assert!(s.sftp_state.transfers.is_empty());
    });
    click(&mut ui, "sftp-row-left-1");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.editor_state.file_opener.is_none());
        assert!(s.sftp_state.transfers.is_empty());
        assert!(s.sftp_state.visible_modal().is_none());
        assert!(s
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .current_path
            .ends_with("/source"));
    });
    click(&mut ui, "sftp-row-left-0");
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "Enter on directory", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.current_path.ends_with("/source/folder")
        })
    });
    assert_eq!(
        fs::read(root.path().join("target/report.txt")).unwrap(),
        b"target"
    );
}

#[::core::prelude::v1::test]
fn bookmark_rename_escape_discards_and_enter_and_blur_persist() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-manage-left");
    let label = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).sftp_state.local_bookmarks[0].label.clone())
    };
    let old = label(&mut ui);
    for cancel in ["escape", "enter", "blur"] {
        click(&mut ui, "sftp-bm-rename-left-0");
        ui.run_until_parked();
        assert_eq!(ui.debug_bounds("sftp-bm-editor-left-0").unwrap().size.height, px(24.));
        assert!(ui.debug_bounds("sftp-bm-del-left-0").is_some());
        assert!(ui.debug_bounds("sftp-bm-rename-left-0").is_none());
        assert!(ui.debug_bounds("sftp-bm-save-left").is_none());
        ui.simulate_keystrokes(if cancel == "enter" { "e d i t" } else { "w o r k" });
        ui.run_until_parked();
        match cancel {
            "escape" => ui.simulate_keystrokes("escape"),
            "enter" => ui.simulate_keystrokes("enter"),
            _ => ui.update(|w, cx| w.blur(cx)),
        }
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            label(&mut ui),
            match cancel { "blur" => "work", "enter" => "edit", _ => &old },
            "{cancel}"
        );
        assert!(
            ui.debug_bounds("sftp-bm-rename-left-0").is_some(),
            "{cancel}: {:?}", ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                (state.active_popover.clone(), state.bookmark_menu.clone())
            })
        );
    }
    click(&mut ui, "sftp-bm-rename-left-0");
    ui.run_until_parked();
    ui.simulate_keystrokes("d o n e");
    ui.run_until_parked();
    click(&mut ui, "sftp-bm-manage-left");
    ui.run_until_parked();
    assert_eq!(label(&mut ui), "done");
    let (_app2, shell2, ui2) = fixture(root.path(), false);
    ui2.read(|cx| assert_eq!(shell2.read(cx).sftp_state.local_bookmarks[0].label, "done"));
}

#[::core::prelude::v1::test]
fn navigate_to_selected_and_parent_shortcuts_on_tree_and_list() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        click(&mut ui, "sftp-row-left-0");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        });
        wait(&mut ui, "enter selected folder", |ui| {
            ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
                !tab.loading && tab.current_path.ends_with("/source/folder")
            })
        });
        ui.simulate_keystrokes("backspace");
        wait(&mut ui, "parent folder", |ui| {
            ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
                !tab.loading && tab.current_path.ends_with("/source")
            })
        });
    }
}

#[::core::prelude::v1::test]
fn superseded_navigation_and_midflight_refresh_follow_the_last_confirmed_history_step() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let path = |name| root.path().join(name).to_str().unwrap().to_owned();
    let source = path("source");
    let folder = path("source/folder");
    let target = path("target");
    let submit =
        |ui: &mut VisualTestContext, actions: Vec<SftpAction>, back: bool, forward: bool| {
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    for action in actions {
                        s.handle_sftp_action(action, cx);
                        let tab = s.sftp_state.left.active_tab().unwrap();
                        assert!(tab.loading);
                        assert_eq!((tab.can_go_back(), tab.can_go_forward()), (back, forward));
                    }
                });
            });
            wait(ui, "settled listing", |ui| {
                ui.read(|cx| !shell.read(cx).sftp_state.left.active_tab().unwrap().loading)
            });
            ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().clone())
        };
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.history = vec![source.clone()];
            tab.history_index = 0;
        });
    });
    let go = |name| SftpAction::NavigateTo {
        side: Left,
        path: path(name),
    };
    let refresh = || SftpAction::RefreshPane(Left);
    let tab = submit(
        &mut ui,
        vec![go("missing"), go("source/folder"), refresh()],
        false,
        false,
    );
    assert!(tab.error.is_none());
    assert_eq!(tab.history, [source.clone(), folder.clone()]);
    let tab = submit(&mut ui, vec![go("target")], true, false);
    let history = vec![source.clone(), folder.clone(), target.clone()];
    assert_eq!(tab.history, history);
    let tab = submit(
        &mut ui,
        vec![
            SftpAction::NavigateBack(Left),
            SftpAction::NavigateBack(Left),
            refresh(),
        ],
        true,
        false,
    );
    assert_eq!((tab.current_path, tab.history_index), (folder.clone(), 1));
    let tab = submit(&mut ui, vec![go("missing"), refresh()], true, true);
    assert!(tab.error.is_some());
    assert_eq!(tab.history, history);
    assert_eq!(tab.current_path, folder);
    let tab = submit(
        &mut ui,
        vec![go("missing"), go("source/folder")],
        true,
        true,
    );
    assert_eq!(tab.history, history);
    assert!(tab.can_go_forward());
    let tab = submit(
        &mut ui,
        vec![SftpAction::NavigateForward(Left), refresh()],
        true,
        true,
    );
    assert_eq!((tab.current_path, tab.history_index), (target, 2));
    assert_eq!(tab.history, history);
}

#[::core::prelude::v1::test]
fn refresh_shortcut_restores_selection_on_failure_and_retry_preserves_filter() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("source");
    let moved = root.path().join("moved");
    click(&mut ui, "sftp-row-left-1");
    let before = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.filter_query = "report".into();
            assert!(tab.selected_names.contains("report.txt"));
            cx.notify();
            tab.clone()
        })
    });
    fs::rename(&source, &moved).unwrap();
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-r"
    } else {
        "f5"
    });
    wait(&mut ui, "failed refresh", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.error.is_some()
        })
    });
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert_eq!(tab.selected_names, before.selected_names);
        assert_eq!(tab.filter_query, before.filter_query);
        assert_eq!(tab.keyboard_focus, before.keyboard_focus);
        assert_eq!(tab.history, before.history);
    });
    // Retrying the inline error must not bubble up and clear the saved selection.
    click(&mut ui, "sftp-listing-retry-left");
    wait(&mut ui, "second failed refresh", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.error.is_some()
        })
    });
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert_eq!(tab.selected_names, before.selected_names);
        assert_eq!(tab.keyboard_focus, before.keyboard_focus);
    });
    fs::rename(&moved, &source).unwrap();
    fs::write(source.join("report-2.txt"), b"new").unwrap();
    click(&mut ui, "sftp-refresh-left");
    wait(&mut ui, "successful refresh", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            !tab.loading
                && tab.error.is_none()
                && state.visible_entries_for_tab(tab, &tab.current_path).len() == 2
        })
    });
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert!(state.status_banner.is_none());
        assert!(tab.selected_names.is_empty() && tab.keyboard_focus.is_none());
        assert_eq!(tab.filter_query, before.filter_query);
        assert_eq!(tab.history, before.history);
    });
}

#[::core::prelude::v1::test]
fn path_bar_wrap_escape_and_enter_clear_completion_without_double_navigating() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let tab = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().clone())
    };
    let original = tab(&mut ui);
    open_current_crumb(&mut ui, &shell);
    ui.simulate_keystrokes("backspace up");
    assert_eq!(tab(&mut ui).path_suggestion, Some(7));
    ui.simulate_keystrokes("down");
    assert_eq!(tab(&mut ui).path_suggestion, Some(0));
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    let cancelled = tab(&mut ui);
    assert!(cancelled.path_edit.is_none() && cancelled.path_suggestion.is_none());
    assert_eq!(cancelled.path_input, original.current_path);
    assert_eq!(cancelled.history, original.history);
    open_current_crumb(&mut ui, &shell);
    ui.simulate_keystrokes("f o l d down enter");
    wait(&mut ui, "highlighted path committed", |ui| {
        let t = tab(ui);
        !t.loading && t.current_path.ends_with("/source/folder")
    });
    let committed = tab(&mut ui);
    assert!(committed.path_edit.is_none() && committed.path_suggestion.is_none());
    assert_eq!(committed.history.len(), original.history.len() + 1);
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn pasted_posix_double_slash_survives_enter_parent_and_back() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let parent = format!("/{}/source", root.path().display());
    let child = format!("{parent}/folder");
    let settle = |ui: &mut VisualTestContext, value: &str| {
        wait(ui, "POSIX path preserved", |ui| {
            ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
                !tab.loading
                    && tab.error.is_none()
                    && tab.current_path == value
                    && tab.path_input == value
            })
        });
    };
    open_current_crumb(&mut ui, &shell);
    ui.update(|w, cx| w.input(&format!("\u{feff}  {child}  \u{feff}"), cx));
    ui.simulate_keystrokes("enter");
    settle(&mut ui, &child);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::NavigateUp(Left), cx)
        })
    });
    settle(&mut ui, &parent);
    click(&mut ui, "sftp-back-left");
    settle(&mut ui, &child);
}

#[::core::prelude::v1::test]
fn filter_ignores_late_ime_commit_after_empty_filter_navigation() {
    use crate::ui_bridge::UiInputRegistry;
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let folder = dir
        .path()
        .join("source/folder")
        .to_string_lossy()
        .into_owned();
    click(&mut ui, "sftp-filter-left");
    let bounds = ui.debug_bounds("sftp-filter-left").unwrap();
    let field = ui.update(|w, cx| {
        let input =
            UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx).unwrap();
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, input.clone()), w);
        ime.compose_text(None, "mao", Some(3..3), cx);
        assert!(ime.marked_text_range(cx).is_some());
        input
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::FocusFilter {
                    side: Left,
                    take_focus: true,
                },
                cx,
            );
        });
        w.render_frame(cx);
        assert!(
            field.read(cx).is_composing(),
            "refocus must not discard composition"
        );
        assert_eq!(field.read(cx).value().as_ref(), "mao");
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .filter_query
                .is_empty());
            s.handle_sftp_action(
                SftpAction::NavigateTo {
                    side: Left,
                    path: folder.clone(),
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "navigate with active IME", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            tab.current_path == folder && tab.listing_request.is_none()
        })
    });
    ui.update(|w, cx| {
        w.render_frame(cx);
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.commit_text("猫", cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let current =
            UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx).unwrap();
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert_eq!(
            tab.filter_query, "",
            "late IME event escaped the previous directory"
        );
        assert_eq!(current.read(cx).value().as_ref(), "");
        let mut ime =
            gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, current.clone()), w);
        ime.compose_text(None, "niao", Some(4..4), cx);
        ime.commit_text("鳥", cx);
    });
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell
                .read(cx)
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .filter_query,
            "鳥"
        )
    });
}

#[::core::prelude::v1::test]
fn filter_events_cannot_retarget_another_tab_session_or_closed_filter() {
    use crate::chrome::sftp::state::FilterDirectory;
    let mut state = SftpWorkspaceState::seeded_for_test();
    state.apply(SftpAction::ToggleFilter(Left));
    let original = state.left.active_tab().unwrap().clone();
    let event = SftpAction::SetFilter {
        side: Left,
        directory: FilterDirectory::of(&original),
        query: "旧内容".into(),
    };
    for change in 0..4 {
        let tab = state.left.active_tab_mut().unwrap();
        *tab = original.clone();
        match change {
            0 => tab.current_path.push_str("/different"),
            1 => tab.fs_key.push_str("#replacement"),
            2 => tab.filter_focus = None,
            _ => {
                tab.id = "other".into();
                state.left.active_tab_id = "other".into();
            }
        }
        state.focused_side = Right;
        state.apply(event.clone());
        assert_eq!(state.focused_side, Right);
        assert_eq!(
            state.left.active_tab().unwrap().filter_query,
            original.filter_query
        );
    }
}

#[::core::prelude::v1::test]
fn bookmark_current_removal_closes_menu_and_keeps_original_path_and_scope() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "add-global-sftp-bookmark");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-toggle-left");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert_eq!(state.left.bookmarks.len(), 2);
        assert!(matches!(&state.active_modal, Some(SftpModalState::BookmarkRemoval { bookmark, .. })
            if !bookmark.global && bookmark.path.ends_with("source")));
    });
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_modal.is_none());
        assert_eq!(state.left.bookmarks.len(), 2);
    });
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-toggle-left");
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let state = &mut s.sftp_state;
            let other = state.right.active_tab().unwrap().current_path.clone();
            state.left.active_tab_mut().unwrap().navigate_to(&other);
        });
    });
    click(&mut ui, "sftp-bm-confirm");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_modal.is_none());
        assert!(state.local_bookmarks.is_empty());
        assert_eq!(state.left.bookmarks.len(), 1);
        assert!(state.left.bookmarks[0].global);
    });
}

#[::core::prelude::v1::test]
fn bookmark_removal_restores_keyboard_activation_to_relocated_trigger() {
    use crate::chrome::sftp::state::SftpPopover;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let place = |ui: &mut VisualTestContext, placement: &str| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::SetToolbarLayout(serde_json::json!({"placement":{"bookmark":placement}})),
                    cx,
                );
            });
        });
        ui.run_until_parked();
    };
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "add-global-sftp-bookmark");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-toggle-left");
    place(&mut ui, "collapse");
    assert!(ui.debug_bounds("sftp-bookmarks-left").is_none());
    click(&mut ui, "sftp-bm-cancel");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(shell.read(cx).sftp_state.active_popover, Some(SftpPopover::More(Left)));
    });
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-del-left-0");
    place(&mut ui, "show");
    click(&mut ui, "sftp-bm-confirm");
    ui.run_until_parked();
    ui.simulate_keystrokes("space");
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.active_popover, Some(SftpPopover::Bookmarks(Left)));
        assert_eq!(state.left.bookmarks.len(), 1);
        assert!(state.global_bookmarks.is_empty());
    });
}

#[::core::prelude::v1::test]
fn bookmark_global_works_without_host_and_removal_cannot_cross_tabs() {
    use crate::chrome::sftp::state::SftpPopover;
    let mut state = SftpWorkspaceState::seeded_for_test();
    let remote = state.right.active_tab_mut().unwrap();
    remote.host_id = None;
    remote.current_path.clear();
    state.apply(SftpAction::AddGlobalBookmark(Right));
    assert!(state.global_bookmarks.is_empty());
    state.right.active_tab_mut().unwrap().navigate_to("/opt/services");
    state.apply(SftpAction::AddGlobalBookmark(Right));
    state.apply(SftpAction::AddGlobalBookmark(Right));
    assert_eq!(state.global_bookmarks.len(), 1);
    let bookmark = state.global_bookmarks[0].clone();
    state.apply(SftpAction::TogglePopover(SftpPopover::Bookmarks(Right)));
    state.apply(SftpAction::RequestDeleteBookmark {
        side: Right,
        bookmark: bookmark.clone(),
    });
    assert!(state.active_modal.is_some());
    state.right.active_tab_id = state.right.tabs[1].id.clone();
    state.apply(SftpAction::DeleteBookmark {
        side: Right,
        global: true,
        bookmark_id: bookmark.id.clone(),
    });
    assert!(state.active_modal.is_none());
    assert_eq!(state.global_bookmarks, vec![bookmark]);
}

#[::core::prelude::v1::test]
fn current_crumb_reloads_listing_and_clears_selection_without_losing_forward_or_filter() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("source");
    let forward = source.join("folder").to_string_lossy().into_owned();
    let history = ui.update(|w, cx| {
        let history = shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.history = vec![tab.current_path.clone(), forward.clone()];
            tab.history_index = 0;
            tab.filter_query = "report".into();
            tab.selected_names.insert("report.txt".into());
            tab.keyboard_focus = Some("report.txt".into());
            cx.notify();
            tab.history.clone()
        });
        w.render_frame(cx);
        history
    });
    fs::write(source.join("new-report.txt"), "new").unwrap();
    let crumb = current_crumb_id(&mut ui, &shell);
    click(&mut ui, crumb);
    wait(&mut ui, "current segment reload", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            !tab.loading && state.raw_entries(&tab.fs_key, &tab.current_path)
                .iter().any(|file| file.name == "new-report.txt")
        })
    });
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(tab.selected_names.is_empty() && tab.keyboard_focus.is_none());
        assert_eq!(tab.filter_query, "report");
        assert_eq!(tab.history, history);
        assert!(tab.can_go_forward() && !tab.can_go_back());
        assert!(tab.path_edit.is_none());
    });
    click(&mut ui, "sftp-fwd-left");
    wait(&mut ui, "forward after same directory visit", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.current_path == forward && tab.filter_query.is_empty()
        })
    });
}

#[::core::prelude::v1::test]
fn current_crumb_visit_and_unchanged_path_entry_have_distinct_selection_semantics() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    let path = tab.current_path.clone();
    tab.home_path = path.clone();
    tab.selected_names.insert("report.txt".into());
    state.apply(SftpAction::BeginEditPath(Left));
    let edit = state.left.active_tab().unwrap().path_edit.unwrap();
    state.apply(SftpAction::CommitPathEdit { side: Left, edit, value: path.clone() });
    assert!(state.left.active_tab().unwrap().selected_names.contains("report.txt"));
    for action in [SftpAction::NavigateHome(Left), SftpAction::NavigateBookmark { side: Left, path }] {
        state.apply(action);
        let tab = state.left.active_tab_mut().unwrap();
        assert!(tab.selected_names.is_empty());
        tab.restore_directory();
        assert!(tab.selected_names.contains("report.txt"));
    }
}

#[::core::prelude::v1::test]
fn path_bar_tab_completion_keeps_highlight_for_the_next_arrow() {
    path_bar_complete_then_navigate(false);
}

#[::core::prelude::v1::test]
fn path_bar_shift_tab_completion_keeps_highlight_for_the_next_arrow() {
    path_bar_complete_then_navigate(true);
}

fn path_bar_complete_then_navigate(shift: bool) {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("source");
    for name in ["app", "apps"] {
        fs::create_dir(source.join(name)).unwrap();
    }
    let tab = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().clone())
    };
    let original = tab(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            // Path suggestions use listing order, which differs across filesystems.
            let mut entries = TokioRuntime::handle(cx)
                .block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, &original.current_path))
                .unwrap()
                .as_ref()
                .clone();
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            s.sftp_state.set_directory_entries(LOCAL_FS_KEY, &original.current_path, entries);
            s.handle_sftp_action(SftpAction::BeginEditPath(Left), cx);
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.simulate_keystrokes(if shift { "a p p shift-down shift-tab" } else { "a p p down tab" });
    ui.run_until_parked();
    let filled = tab(&mut ui);
    assert!(filled.path_input.ends_with("/source/app"));
    assert_eq!(filled.path_suggestion, Some(0));
    assert_eq!(filled.history, original.history);
    ui.simulate_keystrokes(if shift { "shift-down" } else { "down" });
    assert_eq!(tab(&mut ui).path_suggestion, Some(1));
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "second prefix match opened", |ui| {
        let t = tab(ui);
        !t.loading && t.current_path.ends_with("/source/apps")
    });
    let opened = tab(&mut ui);
    assert!(opened.path_edit.is_none() && opened.path_suggestion.is_none());
    assert_eq!(opened.history.len(), original.history.len() + 1);
}

#[::core::prelude::v1::test]
fn copy_current_path_waits_for_confirmation_and_reports_clipboard_rejection() {
    use crate::chrome::clipboard::RejectWrites;
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferStatus};

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("source").display().to_string();
    let next = root.path().join("source/folder").display().to_string();
    let hub = ToastHub::global();
    let m = ui.read(|cx| netcatty_ui::i18n::Messages::current(cx));
    let notified = |kind, key| {
        hub.snapshot().iter().any(|t| {
            t.title.as_deref() == Some("SFTP") && t.kind == kind && t.message == m.text(key)
        })
    };
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.handle_sftp_action(SftpAction::NavigateTo { side: Left, path: next.clone() }, cx);
        let tab = s.sftp_state.left.active_tab().unwrap();
        assert!(tab.loading);
        assert_eq!(tab.current_path, next);
        assert_eq!(tab.toolbar_display_path(), source);
        s.handle_sftp_action(SftpAction::CopyCurrentPath(Left), cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text().as_deref(), Some(source.as_str()));
        assert!(notified(ToastKind::Success, "sftp.copyCurrentPath.success"));
    }));
    wait(&mut ui, "confirmed toolbar path", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().toolbar_display_path() == next)
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        cx.set_global(RejectWrites(true));
        s.handle_sftp_action(SftpAction::CopyCurrentPath(Left), cx);
        assert!(notified(ToastKind::Error, "sftp.copyCurrentPath.error"));
        let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
        row.status = SftpTransferStatus::Completed;
        row.direction = SftpTransferDirection::Download;
        row.target_path = format!("{next}/report.txt");
        row.details = Default::default();
        row.details.target_connection_id = Some(LOCAL_FS_KEY.into());
        let id = row.id.clone();
        s.sftp_state.transfers = vec![row];
        s.handle_sftp_action(SftpAction::CopyTransferPath(id), cx);
        assert!(notified(ToastKind::Error, "sftp.transfers.copyTargetPathError"));
        assert!(!notified(ToastKind::Success, "sftp.transfers.copyTargetPathSuccess"));
        assert_eq!(cx.read_from_clipboard().unwrap().text().as_deref(), Some(source.as_str()));
        cx.global_mut::<RejectWrites>().0 = false;
        s.handle_sftp_action(SftpAction::CopyCurrentPath(Left), cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text().as_deref(), Some(next.as_str()));
    }));
}

// GPUI activates an on_click button on key release. simulate_keystrokes
// alone dispatches only the press.
fn activate_bookmark_control(ui: &mut VisualTestContext) {
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    ui.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn bookmark_empty_state_and_keyboard_move_follow_menu_order() {
    use crate::chrome::sftp::state::SftpPopover;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::TogglePopover(SftpPopover::Bookmarks(Left)), cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-bookmarks-empty").is_some());
    assert!(ui.debug_bounds("sftp-bm-manage-left").is_none());
    click(&mut ui, "sftp-bm-toggle-left");
    click(&mut ui, "sftp-bookmarks-right");
    click(&mut ui, "sftp-bm-toggle-right");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-manage-left");
    // From Done, skip the current-path and global actions. The first row's
    // disabled Up control must not intercept focus before Down.
    for _ in 0..3 {
        ui.update(|w, cx| w.focus_next(cx));
        ui.run_until_parked();
    }
    activate_bookmark_control(&mut ui);
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.local_bookmarks[0].label, "target");
        assert_eq!(state.left.bookmarks, state.right.bookmarks);
    });
}

#[::core::prelude::v1::test]
fn bookmark_long_path_wraps_in_browse_and_manage_modes() {
    use crate::chrome::sftp::state::SftpBookmark;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.local_bookmarks.push(SftpBookmark {
                id: "long-path".into(),
                label: "release".into(),
                path: format!("/{}/release", "a".repeat(100)),
                global: false,
            });
            s.sftp_state.refresh_bookmarks();
            cx.notify();
        });
        w.render_frame(cx);
    });
    for action in ["sftp-bookmarks-left", "sftp-bm-manage-left"] {
        click(&mut ui, action);
        let path = ui.debug_bounds("sftp-bm-path-left-0").unwrap();
        assert!(path.size.height > gpui_kit::px(25.), "{action}: {path:?}");
    }
}

#[::core::prelude::v1::test]
fn filter_close_button_clears_the_query_and_restores_hidden_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    click(&mut ui, "sftp-filter-left");
    ui.simulate_input("report");
    ui.run_until_parked();
    let count = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            state.visible_entries_for_tab(tab, &tab.current_path).len()
        })
    };
    assert_eq!(count(&mut ui), 1);
    click(&mut ui, "sftp-filter-close-left");
    assert_eq!(count(&mut ui), 2);
    assert!(ui.debug_bounds("sftp-filter-close-left").is_none());
}

#[::core::prelude::v1::test]
fn failed_pane_retry_redials_only_the_original_host_and_toggles_logs() {
    use crate::chrome::sftp::state::ConnectionStatus;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let host = HostEntry {
        id: "failed-pane".into(),
        label: "Retry fixture".into(),
        hostname: "127.0.0.1".into(),
        username: "test".into(),
        port: listener.local_addr().unwrap().port(),
        protocol: HostProtocol::Ssh,
        group: None,
        companion_rdp: false,
        companion_vnc: false,
        vault_index: 0,
        notes: None,
        avatar: None,
        distro: String::new(),
        domain: None,
        local_shell_name: None,
        tags: Vec::new(),
        created_at: 0,
    };
    let id = ui.update(|w, cx| {
        let id = shell.update(cx, |s, cx| {
            s.ungrouped_hosts.push(host.clone());
            s.sftp_state.apply(SftpAction::OpenHostTab { side: Right, host: host.clone() });
            let key = s.sftp_endpoint_key(&host);
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.fs_key = key;
            tab.loading = false;
            tab.connection_status = ConnectionStatus::Failed;
            tab.error = Some("Connection interrupted".into());
            tab.connection_logs = (0..24).map(|i| format!("connection log {i}")).collect();
            tab.show_error_logs = true;
            cx.notify();
            tab.id.clone()
        });
        w.render_frame(cx);
        id
    });
    let logs = ui.debug_bounds("sftp-error-logs-right").unwrap();
    assert!(logs.size.height <= px(160.));
    for button in ["sftp-error-logs-toggle-right", "sftp-error-retry-right"] {
        assert_eq!(ui.debug_bounds(button).unwrap().size.height, px(28.));
    }
    click(&mut ui, "sftp-error-logs-toggle-right");
    assert!(ui.debug_bounds("sftp-error-logs-right").is_none());
    click(&mut ui, "sftp-error-logs-toggle-right");
    assert!(ui.debug_bounds("sftp-error-logs-right").is_some());
    // A changed vault record must not silently retarget a failed tab.
    ui.update(|_, cx| shell.update(cx, |s, _| {
        s.ungrouped_hosts.last_mut().unwrap().username = "different".into();
    }));
    click(&mut ui, "sftp-error-retry-right");
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.right.active_tab().unwrap();
        assert_eq!(tab.error.as_deref(), Some("sftp.error.connectionLostManual"));
        assert!(tab.connect_request.is_none());
    });
    ui.update(|_, cx| shell.update(cx, |s, _| {
        *s.ungrouped_hosts.last_mut().unwrap() = host;
    }));
    click(&mut ui, "sftp-error-retry-right");
    wait(&mut ui, "retry opens a new local SSH socket", |_| listener.accept().is_ok());
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.right.active_tab_id, id);
        assert_eq!(state.right.tabs.len(), 2);
        assert!(state.left.active_tab().unwrap().is_local);
    });
}

#[::core::prelude::v1::test]
fn navigation_overlay_keeps_previous_rows_and_reconnect_blocks_only_its_own_pane() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let folder = root.path().join("source/folder");
        let path = folder.to_str().unwrap();
        let phase = |ui: &mut VisualTestContext, step: usize| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let tab = s.sftp_state.left.active_tab_mut().unwrap();
                    if step == 0 {
                        tab.navigate_to(path);
                        tab.loading = true;
                        tab.connection_logs = vec!["Opening folder".into()];
                    }
                    tab.source_session_id = Some("fixture".into());
                    tab.connect_request = (step == 1).then(uuid::Uuid::new_v4);
                    tab.reconnecting = step == 2;
                    if step == 3 {
                        tab.loading = false;
                        tab.confirm_directory();
                    }
                    cx.notify();
                });
                w.render_frame(cx);
            });
            ui.run_until_parked();
        };
        // Retained rows and their drag payloads must share the same selection.
        click(&mut ui, "sftp-row-left-1");
        ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.action_paths(Left).len(), 1));
        phase(&mut ui, 0);
        let overlay = ui.debug_bounds("sftp-navigation-loading-left").unwrap();
        let start = if tree { "sftp-col-header-left" } else { "sftp-toolbar-left" };
        assert_eq!(overlay.top(), ui.debug_bounds(start).unwrap().top());
        assert!(overlay.bottom() >= ui.debug_bounds("sftp-file-list-left").unwrap().bottom());
        assert!(ui.debug_bounds("sftp-loading-log-left-0").is_some());
        assert!(ui.debug_bounds("sftp-row-left-1").is_some());
        assert!(ui.debug_bounds("sftp-navigation-loading-right").is_none());
        phase(&mut ui, 1);
        assert!(ui.debug_bounds("sftp-navigation-loading-left").is_none());
        phase(&mut ui, 2);
        assert!(ui.debug_bounds("sftp-loading-log-left-0").is_none());
        assert_eq!(ui.debug_bounds("sftp-reconnecting-left"), Some(overlay));
        let card = ui.debug_bounds("sftp-reconnect-card-left").unwrap();
        assert!((card.center().x - overlay.center().x).abs() <= px(1.));
        assert!((card.center().y - overlay.center().y).abs() <= px(1.));
        let message = ui.debug_bounds("sftp-reconnect-message-left").unwrap();
        let desc = ui.debug_bounds("sftp-reconnect-desc-left").unwrap();
        // 1px border + 24px padding + 32px spinner + 12px gap, then title + gap.
        assert_eq!(message.top() - card.top(), px(69.));
        assert_eq!(desc.top() - message.top(), px(24.));
        assert_eq!(card.bottom() - desc.bottom(), px(25.));
        click(&mut ui, "sftp-row-left-1");
        ui.read(|cx| assert!(shell.read(cx).sftp_state.action_paths(Left).is_empty()));
        click(&mut ui, "sftp-row-right-1");
        ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.action_paths(Right).len(), 1));
        click(&mut ui, "sftp-filter-left");
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            assert_eq!(tab.filter_focus.is_some(), tree);
        });
        let updated = ui.debug_bounds("sftp-reconnecting-left").unwrap();
        assert_eq!(updated.top(), ui.debug_bounds(start).unwrap().top());
        assert_eq!(updated.top() > overlay.top(), tree);
        phase(&mut ui, 3);
        assert!(ui.debug_bounds("sftp-reconnecting-left").is_none());
        assert!(ui.debug_bounds("sftp-row-left-1").is_none());
    }
}

#[::core::prelude::v1::test]
fn cached_listing_error_stays_above_scrolling_rows_and_retries() {
    for count in [42, 81] {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(&source).unwrap();
        for i in 0..count {
            fs::write(source.join(format!("row-{i:02}")), b"").unwrap();
        }
        let (_app, shell, mut ui) = fixture(root.path(), false);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.left.active_tab_mut().unwrap().error = Some("Listing unavailable".into());
                cx.notify();
            });
            w.render_frame(cx);
        });
        let list = ui.debug_bounds("sftp-file-list-left").unwrap();
        let retry = ui.debug_bounds("sftp-listing-retry-left").unwrap();
        assert_eq!(retry.size.height, px(24.));
        assert_eq!(ui.debug_bounds("sftp-list-virtual-left").is_some(), count > 50);
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-640.))),
            ..Default::default()
        });
        wait(&mut ui, "scroll past first row", |ui| {
            ui.debug_bounds("sftp-row-left-1").is_none_or(|row| row.bottom() < list.top())
        });
        assert_eq!(ui.debug_bounds("sftp-listing-retry-left"), Some(retry));
        click(&mut ui, "sftp-listing-retry-left");
        wait(&mut ui, "successful retry", |ui| {
            ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
                !tab.loading && tab.error.is_none()
            })
        });
    }
}

#[::core::prelude::v1::test]
fn tree_empty_error_uses_compact_retry_while_cached_tree_keeps_rows() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    for empty in [false, true] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                tab.error = Some("Listing unavailable".into());
                tab.connection_logs = vec!["Connecting".into()];
                tab.show_error_logs = true;
                if empty {
                    let path = tab.current_path.clone();
                    s.sftp_state.set_directory_entries(LOCAL_FS_KEY, &path, vec![]);
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-listing-retry-left").is_none());
        assert!(ui.debug_bounds("sftp-error-logs-left").is_none());
        assert_eq!(ui.debug_bounds("sftp-row-left-1").is_some(), !empty);
        assert_eq!(ui.debug_bounds("sftp-error-left").is_some(), empty);
    }
    click(&mut ui, "sftp-error-retry-left");
    wait(&mut ui, "tree refreshed", |ui| ui.debug_bounds("sftp-row-left-1").is_some());
}

#[::core::prelude::v1::test]
fn typeahead_ignores_multi_unit_keys_and_bom_before_selecting_a_file() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        click(&mut ui, "sftp-row-left-0");
        for value in ["😀", "\u{feff}", "e\u{301}", "r"] {
            let stroke = Keystroke {
                modifiers: Default::default(),
                key: value.into(),
                key_char: Some(value.into()),
            };
            ui.simulate_event(KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            ui.simulate_event(KeyUpEvent { keystroke: stroke });
        }
        ui.run_until_parked();
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.selected_paths(Left), [root.path().join("source/report.txt").to_str().unwrap()]);
        });
    }
}

#[::core::prelude::v1::test]
fn sftp_search_secondary_binding_from_path_and_filter_respects_the_active_pane() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let mut prefs = netcatty_domain::models::AppSettings::default();
    prefs.extras.insert("hotkeyScheme".into(), "pc".into());
    prefs.custom_key_bindings.insert(
        "search-terminal".into(),
        serde_json::from_value(serde_json::json!({"pc":"Ctrl + G","extra":[{"pc":"Ctrl + F8"}]})).unwrap(),
    );
    ui.update(|w, cx| {
        w.activate_window();
        crate::chrome::settings::font_zoom::publish(Some(&prefs), cx);
    });
    click(&mut ui, "sftp-row-right-1");
    open_current_crumb(&mut ui, &shell);
    ui.simulate_keystrokes("ctrl-f");
    ui.read(|cx| assert!(shell.read(cx).sftp_state.left.active_tab().unwrap().filter_focus.is_none()));
    ui.simulate_keystrokes("ctrl-f8");
    wait(&mut ui, "filter from path", |ui| ui.debug_bounds("sftp-filter-close-left").is_some());
    ui.simulate_input("port");
    wait(&mut ui, "filter value", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().filter_query == "port")
    });
    ui.simulate_keystrokes("ctrl-g");
    ui.run_until_parked();
    ui.simulate_input(".txt");
    wait(&mut ui, "filter caret preserved on refocus", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.left.active_tab().unwrap().filter_query == "port.txt")
    });
    ui.read(|cx| assert!(shell.read(cx).sftp_state.right.active_tab().unwrap().filter_focus.is_none()));
}

#[::core::prelude::v1::test]
fn bookmark_overflow_stays_open_until_leaf_and_supports_keyboard_navigation() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::SetToolbarLayout(serde_json::json!({"placement":{"bookmark":"collapse"}})),
                cx,
            );
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-more-left");
    click(&mut ui, "sftp-bookmarks-left");
    assert!(ui.debug_bounds("sftp-bookmarks-left").is_none());
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.local_bookmarks.len(), 1));

    click(&mut ui, "sftp-more-right");
    click(&mut ui, "sftp-bookmarks-right");
    let more = ui.debug_bounds("sftp-bookmarks-right").unwrap();
    let panel = ui.debug_bounds("sftp-bm-panel-right").unwrap();
    assert!(panel.right() <= more.left() - px(6.), "{panel:?} {more:?}");
    assert_eq!(panel.size.width, px(318.));
    let manage = ui.debug_bounds("sftp-bm-manage-right").unwrap();
    assert_eq!(manage.size.height, px(24.));
    assert_eq!(manage.top() - panel.top(), px(8.));
    click(&mut ui, "sftp-bm-manage-right");
    let delete = ui.debug_bounds("sftp-bm-del-right-0").unwrap();
    assert_eq!(delete.size, size(px(20.), px(20.)));
    assert!(ui.debug_bounds("sftp-bookmarks-right").is_some());
    click(&mut ui, "sftp-bm-manage-right");
    // From Manage, skip Add and Add global and activate the saved path.
    for _ in 0..3 {
        ui.update(|w, cx| w.focus_next(cx));
        ui.run_until_parked();
    }
    activate_bookmark_control(&mut ui);
    wait(&mut ui, "keyboard bookmark navigation", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.active_popover.is_none()
                && state.right.active_tab().unwrap().current_path == state.local_bookmarks[0].path
        })
    });
    assert!(ui.debug_bounds("sftp-bookmarks-right").is_none());
    assert!(ui.debug_bounds("sftp-bm-panel-right").is_none());
}

#[::core::prelude::v1::test]
fn overflow_copy_skips_empty_path_and_refresh_tracks_listing() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::SetToolbarLayout(serde_json::json!({
                    "placement":{"copyPath":"collapse", "refresh":"collapse"}
                })),
                cx,
            );
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.current_path.clear();
            tab.loading = true;
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-more-left");
    assert!(ui.debug_bounds("sftp-refresh-spinning").is_some());
    click(&mut ui, "sftp-copy-path-left");
    assert!(ui.debug_bounds("sftp-refresh-left").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.left.active_tab_mut().unwrap().reconnecting = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-refresh-spinning").is_none());
}

#[path = "bookmark_identity_tests.rs"]
mod bookmark_identity;
