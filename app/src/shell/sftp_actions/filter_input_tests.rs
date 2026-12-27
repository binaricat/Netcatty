use super::*;
use crate::ui_bridge::UiInputRegistry;
use gpui_kit::test::TestInput;

#[::core::prelude::v1::test]
fn filter_external_query_supersedes_marked_text_even_on_refocus() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-filter-left");
    let bounds = ui.debug_bounds("sftp-filter-left").unwrap();
    for replacement in ["report", ""] {
        let old = ui.update(|w, cx| {
            let field =
                UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx)
                    .unwrap();
            let mut ime = TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
            ime.compose_text(None, "mao", Some(3..3), cx);
            assert!(ime.marked_text_range(cx).is_some());
            field
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tab = s.sftp_state.left.active_tab().unwrap();
                assert_ne!(tab.filter_query, replacement);
                let directory = crate::chrome::sftp::state::FilterDirectory::of(tab);
                s.handle_sftp_action(
                    SftpAction::SetFilter {
                        side: Left,
                        directory,
                        query: replacement.into(),
                    },
                    cx,
                );
                s.handle_sftp_action(
                    SftpAction::FocusFilter {
                        side: Left,
                        take_focus: true,
                    },
                    cx,
                );
            });
            w.render_frame(cx);
            let mut ime = TestInput::new(ElementInputHandler::new(bounds, old.clone()), w);
            ime.commit_text("猫", cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let field =
                UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx)
                    .unwrap();
            assert_ne!(field.entity_id(), old.entity_id());
            assert_eq!(field.read(cx).value().as_ref(), replacement);
            assert_eq!(
                shell
                    .read(cx)
                    .sftp_state
                    .left
                    .active_tab()
                    .unwrap()
                    .filter_query,
                replacement
            );
        });
    }
    ui.simulate_input("新");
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
            "新"
        )
    });
}

#[::core::prelude::v1::test]
fn filter_escape_and_reopen_do_not_reuse_a_background_composition() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::FocusFilter {
                        side: Left,
                        take_focus: false,
                    },
                    cx,
                );
            });
            w.render_frame(cx);
        });
    };
    open(&mut ui);
    let bounds = ui.debug_bounds("sftp-filter-left").unwrap();
    let old = ui.update(|w, cx| {
        let field =
            UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx).unwrap();
        field.update(cx, |input, cx| input.focus(w, cx));
        let mut ime = TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.compose_text(None, "mao", Some(3..3), cx);
        field
    });
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .filter_focus
            .is_some())
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::DismissFilter(Left), cx)
        });
        w.render_frame(cx);
    });
    open(&mut ui);
    ui.update(|w, cx| {
        let field =
            UiInputRegistry::input(w.window_handle().window_id(), "sftp.filter.left", cx).unwrap();
        assert_ne!(field.entity_id(), old.entity_id());
        let mut ime = TestInput::new(ElementInputHandler::new(bounds, old), w);
        ime.commit_text("猫", cx);
        field.update(cx, |input, cx| input.focus(w, cx));
    });
    ui.simulate_input("report");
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
            "report"
        )
    });
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(tab.filter_query.is_empty());
        assert!(tab.filter_focus.is_some());
    });
    ui.simulate_keystrokes("escape");
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .filter_focus
            .is_none())
    });
}
