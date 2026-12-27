use super::paste_tests::with_window;
use super::*;
use gpui_kit::test::TestWindowExt;
use std::sync::atomic::{AtomicUsize, Ordering};

#[::core::prelude::v1::test]
fn empty_branch_draft_owns_enter_until_cancelled_even_after_disconnect() {
    with_window(|ui, view, session, sink| {
        let requests = Arc::new(AtomicUsize::new(0));
        let record = requests.clone();
        let input = ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = true;
                s.compose.draft = "keep this draft".into();
                s.cwd = Some("/repo".into());
                s.compose.context_worktree = s.cwd.clone();
                s.compose.git_branch = Some("main".into());
                s.compose.git_branches = vec!["main".into(), "topic".into()];
                cx.notify();
            });
            let input = view.update(cx, |v, cx| {
                v.callbacks.on_enter_reconnect = Some(Arc::new(move |_| {
                    record.fetch_add(1, Ordering::SeqCst);
                }));
                let input = v.ensure_compose_input(w, cx);
                input.update(cx, |editor, cx| editor.set_selected_range(5..9, cx));
                v.handle_chrome_action(
                    TerminalChromeAction::StageDeleteGitBranch("topic".into()),
                    w,
                    cx,
                );
                input
            });
            w.render_frame(cx);
            assert!(session.read(cx).compose.staged_branch.is_some());
            input.update(cx, |editor, cx| editor.set_value("", w, cx));
            session.update(cx, |s, cx| s.set_status(SessionStatus::Disconnected, cx));
            w.render_frame(cx);
            assert!(session.read(cx).can_reconnect_on_enter());
            input.read(cx).focus_handle(cx).focus(w, cx);
            input
        });
        ui.update(|w, cx| {
            w.press("enter", cx);
            assert_eq!(
                requests.load(Ordering::SeqCst),
                0,
                "empty Git draft must not reconnect"
            );
            assert!(session.read(cx).compose.staged_branch.is_some());
            w.press("escape", cx);
            w.render_frame(cx);
            assert_eq!(input.read(cx).value().as_str(), "keep this draft");
            assert_eq!(input.read(cx).selected_range(), 5..9);
            input.update(cx, |editor, cx| editor.set_value("", w, cx));
            w.press("ctrl-enter", cx);
            assert_eq!(requests.load(Ordering::SeqCst), 0);
            w.press("enter", cx);
            assert_eq!(requests.load(Ordering::SeqCst), 1);
        });
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn staged_branch_draft_ends_history_walk_before_clear_and_cancel() {
    with_window(|ui, view, session, sink| {
        let input = ui.update(|w, cx| {
            session.update(cx, |s, cx| {
                s.compose.open = true;
                s.compose.draft = "live draft".into();
                s.compose.push_history("echo recalled".into());
                s.cwd = Some("/repo".into());
                s.compose.context_worktree = s.cwd.clone();
                s.compose.git_branch = Some("main".into());
                s.compose.git_branches = vec!["main".into(), "topic".into()];
                cx.notify();
            });
            let input = view.update(cx, |v, cx| v.ensure_compose_input(w, cx));
            w.render_frame(cx);
            input.read(cx).focus_handle(cx).focus(w, cx);
            input
        });
        ui.update(|w, cx| {
            w.press("up", cx);
            assert_eq!(input.read(cx).value().as_str(), "echo recalled");
            assert!(session.read(cx).compose.history_cursor.is_some());
            view.update(cx, |v, cx| {
                v.handle_chrome_action(
                    TerminalChromeAction::StageDeleteGitBranch("topic".into()),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
            let staged = input.read(cx).value().to_string();
            assert!(staged.contains("git branch"));
            session.update(cx, |s, cx| {
                s.compose.clear_history();
                cx.notify();
            });
            w.render_frame(cx);
            assert_eq!(input.read(cx).value().as_str(), staged);
            w.press("escape", cx);
            w.render_frame(cx);
            assert_eq!(input.read(cx).value().as_str(), "echo recalled");
            assert_eq!(input.read(cx).selected_range(), 0..0);
            w.press("down", cx);
            assert_eq!(input.read(cx).value().as_str(), "echo recalled");
        });
        assert!(sink.written_utf8().is_empty());
    });
}
