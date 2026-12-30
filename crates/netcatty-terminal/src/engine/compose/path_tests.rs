use super::*;

#[test]
fn file_path_prompt_retains_only_confirmed_idle_left_prompt() {
    let engine = TerminalEngine::new(80, 8, 10);
    engine.feed_bytes(b"user@host:~$ \x1b[53Cmain  12:34:56\x1b[14G");
    assert!(engine.is_idle_ready_for_command_injection(true, 0));
    assert_eq!(engine.file_path_prompt(false).as_deref(), Some("user@host:~$ "));

    for (cols, paint) in [
        (40, "$                  true; printf INJECTED\x1b[3G"),
        (40, "$ echo hi\x1b[23C12:34:56\x1b[3G"),
        (12, "$           echo hi\x1b[A\x1b[3G"),
        (40, "$ echo $\x1b[24C12:34:56\x1b[9G"),
    ] {
        let engine = TerminalEngine::new(cols, 8, 10);
        engine.feed_bytes(paint.as_bytes());
        assert!(engine.file_path_prompt(false).is_none(), "{paint:?}");
    }
}

#[cfg(feature = "ui-tests")]
#[test]
fn file_path_insertion_tracks_partial_echo_but_never_submits_over_pending_input() {
    use gpui_kit::{AppContext, TestAppContext};

    #[derive(Default)]
    struct Sink(Mutex<Vec<Bytes>>);
    impl TerminalByteSink for Sink {
        fn send_bytes(&self, data: Bytes) { self.0.lock().push(data); }
        fn shell_foreground(&self) -> bool { true }
        fn write_compose(&self, _: Bytes, _: bool) -> async_channel::Receiver<bool> { unreachable!() }
        fn send_interrupt(&self) { unreachable!() }
        fn resize(&self, _: u16, _: u16) {}
        fn close(&self) {}
    }

    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        for (typed, echo, expected) in [
            ("cat ", "", FilePathOutcome::Sent),
            ("cat ", "ca", FilePathOutcome::Sent),
            ("cat \"", "cat ", FilePathOutcome::UnsafeDraft),
            ("echo '", "echo  ", FilePathOutcome::UnsafeDraft),
            ("cat $((", "cat ", FilePathOutcome::UnsafeDraft),
            ("cat 'a' ", "cat 'a", FilePathOutcome::Sent),
        ] {
            let sink = Arc::new(Sink::default());
            let term = cx.new(|cx| TerminalSessionEntity::new(
                "path", "host", "localhost", "ssh", sink.clone(),
                None, None, TerminalConfig::default(), cx,
            ));
            term.update(cx, |s, cx| {
                s.set_status(SessionStatus::Connected, cx);
                s.engine.feed_bytes(b"user@host:~$ ");
                s.note_typed_input(typed.as_bytes(), cx);
                s.engine.feed_bytes(echo.as_bytes());
                assert_eq!(s.send_file_path("/tmp", true, cx), FilePathOutcome::Unavailable);
                assert_eq!(s.send_file_path("/a b", false, cx), expected, "{typed:?} {echo:?}");
                let sent = sink.0.lock();
                if expected == FilePathOutcome::Sent {
                    assert_eq!(&sent[..], &[Bytes::from_static(b"'/a b' ")]);
                } else {
                    assert!(sent.is_empty());
                }
                s.note_typed_input(b"\r", cx);
                assert!(s.pending_path_draft.is_none());
                s.engine.set_explicit_sensitive_input(true);
                s.note_typed_input(b"private", cx);
                assert!(s.pending_path_draft.is_none());
            });
        }
    });
}
