use super::*;
use crate::compose_snippets::{Library, RunOptions};
use crate::{ComposeSnippet, RecordingByteSink, TerminalConfig};
use gpui_kit::test::TestWindowExt;
use gpui_kit::TestAppContext;

fn accepted(line: &'static str, label: &str) -> String {
    accept_broadcast(line, label, "sample-value", false)
}

fn accept_broadcast(line: &'static str, label: &str, command: &str, stale: bool) -> String {
    let paced = command.contains('\n');
    let mut app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let peer = RecordingByteSink::new();
    let late = RecordingByteSink::new();
    let private = RecordingByteSink::new();
    let bus = crate::BroadcastBus::new();
    bus.set_scope(crate::BroadcastScope::Global);
    let snippet = ComposeSnippet {
        id: "demo".into(),
        label: label.into(),
        command: command.into(),
        package: None,
    };
    let [session, receiver, newcomer, protected] = app.update(|cx| {
        gpui_kit::init(cx);
        let mut library = Library::default();
        library.snippets.push(snippet.clone());
        library.options.insert(
            "demo".into(),
            RunOptions {
                no_auto_run: !paced,
                line_delay: paced,
                ..Default::default()
            },
        );
        cx.set_global(library);
        [("source", &sink), ("receiver", &peer), ("late", &late), ("protected", &private)]
            .map(|(id, output)| cx.new(|cx| {
                let mut s = TerminalSessionEntity::new(
                    id, id, "local", "local", output.clone(), None, None, TerminalConfig::default(), cx,
                );
                s.set_status(SessionStatus::Connected, cx);
                s.completion_os = "linux";
                s.engine.feed_bytes(b"user@host:~$ ");
                if id != "late" { s.attach_broadcast(bus.clone()); }
                s
            }))
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(session.clone(), Default::default(), cx));
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.read(cx).focus_handle.clone().focus(w, cx);
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            v.session.update(cx, |s, cx| {
                s.send_composition_text(line, cx);
                s.engine.feed_bytes(line.as_bytes());
            });
            receiver.read(cx).engine.feed_bytes(line.as_bytes());
            protected.read(cx).engine.feed_bytes(line.as_bytes());
            protected.read(cx).engine.set_explicit_sensitive_input(true);
            // An identical draft typed independently must not be erased or submitted.
            newcomer.update(cx, |s, cx| {
                s.send_input_local_only(Bytes::from_static(line.as_bytes()), cx);
                s.engine.feed_bytes(line.as_bytes());
                s.attach_broadcast(bus.clone());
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
    if paced {
        app.run_until_parked();
        app.background_executor.advance_clock(Duration::from_millis(251));
        app.run_until_parked();
        // After a paced submit the next prefix belongs to the new prompt.
        app.update(|cx| {
            receiver.update(cx, |s, cx| {
                s.engine.feed_bytes(b"\r\nuser@host:~$ ");
                s.send_input_local_only(Bytes::from_static(b"next"), cx);
                s.engine.feed_bytes(b"next");
                assert_eq!(s.engine.completion_line().unwrap().0, "next");
            });
        });
    }
    assert_eq!(late.written_utf8(), line);
    assert_eq!(private.written_utf8(), line);
    assert_eq!(peer.written_utf8(), sink.written_utf8() + if paced { "next" } else { "" });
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
        accept_broadcast("git pull use", "user name", "sample-value", true),
        "git pull use"
    );
}

#[::core::prelude::v1::test]
fn snippet_completion_paces_only_to_verified_recipients() {
    assert_eq!(
        accept_broadcast("demo", "demo script", "echo one\necho two", false),
        "demo\x15echo one\recho two\r"
    );
}
