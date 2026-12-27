use super::*;
use crate::compose_snippets::{Library, RunOptions};
use crate::{ComposeSnippet, RecordingByteSink, TerminalConfig};
use gpui_kit::test::TestWindowExt;
use gpui_kit::TestAppContext;

fn accepted(line: &'static str, label: &str) -> String {
    accept_with_refresh(line, label, false)
}

fn accept_with_refresh(line: &'static str, label: &str, stale: bool) -> String {
    let mut app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let snippet = ComposeSnippet {
        id: "demo".into(),
        label: label.into(),
        command: "sample-value".into(),
        package: None,
    };
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        let mut library = Library::default();
        library.snippets.push(snippet.clone());
        library.options.insert(
            "demo".into(),
            RunOptions {
                no_auto_run: true,
                ..Default::default()
            },
        );
        cx.set_global(library);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "a",
                "a",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        session
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(session.clone(), Default::default(), cx));
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).focus_handle.clone().focus(w, cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            v.session.update(cx, |s, cx| {
                s.completion_os = "linux";
                s.engine.feed_bytes(b"user@host:~$ ");
                s.send_input_local_only(Bytes::from_static(line.as_bytes()), cx);
                s.engine.feed_bytes(line.as_bytes());
            });
            assert_eq!(v.session.read(cx).engine.completion_line().unwrap().0, line);
            assert!(v.session.read(cx).can_replace_completion_line());
            assert_eq!(v.completion_input(w, cx).unwrap().0, line);
            let c = &mut v.completion;
            c.visible_line = line.into();
            c.tracker.typed_buffer_reliable = true;
            c.tracker.typed_input_buffer = line.into();
            c.suggestions = suggest(line, "linux", "", &[], &[snippet], &Preferences::default());
            let ix = c
                .suggestions
                .iter()
                .position(|s| s.snippet.is_some())
                .expect("snippet offered");
            if stale {
                v.session.update(cx, |s, _| {
                    s.compose.available_snippets[0].command = "changed".into()
                });
            }
            assert!(v.accept_completion(ix, false, w, cx));
            assert!(!v.is_completion_popup_open());
        });
    });
    sink.written_utf8()
}

#[::core::prelude::v1::test]
fn snippet_completion_keeps_existing_command_and_clears_only_the_argument() {
    assert_eq!(
        accepted("git pull use", "user name"),
        "git pull use\x7f\x7f\x7fsample-value"
    );
}

#[::core::prelude::v1::test]
fn snippet_completion_matches_multi_word_and_pinyin_labels() {
    assert_eq!(
        accepted("echo Check si", "Check size"),
        format!("echo Check si{}sample-value", "\x7f".repeat(8))
    );
    assert_eq!(
        accepted("Check si", "Check size"),
        "Check si\x15sample-value"
    );
    assert_eq!(
        accepted("echo bsfw", "部署服务"),
        format!("echo bsfw{}sample-value", "\x7f".repeat(4))
    );
}

#[::core::prelude::v1::test]
fn snippet_completion_stale_row_preserves_draft_and_consumes_confirm() {
    assert_eq!(
        accept_with_refresh("git pull use", "user name", true),
        "git pull use"
    );
}
