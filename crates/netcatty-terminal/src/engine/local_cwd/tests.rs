use super::*;
use gpui_kit::{AppContext, Entity, TestAppContext};

#[derive(Default)]
struct ProbeSink(Mutex<Vec<async_channel::Sender<Option<String>>>>);

impl TerminalByteSink for ProbeSink {
    fn send_bytes(&self, _: bytes::Bytes) {
        unreachable!()
    }
    fn write_compose(&self, _: bytes::Bytes, _: bool) -> async_channel::Receiver<bool> {
        unreachable!()
    }
    fn send_interrupt(&self) {
        unreachable!()
    }
    fn resize(&self, _: u16, _: u16) {}
    fn close(&self) {}
    fn request_local_shell_cwd(&self) -> Option<async_channel::Receiver<Option<String>>> {
        let (tx, rx) = async_channel::bounded(1);
        self.0.lock().push(tx);
        Some(rx)
    }
}

fn terminal(
    app: &TestAppContext,
    protocol: &str,
) -> (Entity<TerminalSessionEntity>, Arc<ProbeSink>) {
    let sink = Arc::new(ProbeSink::default());
    let terminal = app.update(|cx| {
        gpui_kit::init(cx);
        cx.new(|cx| {
            let mut s = TerminalSessionEntity::new(
                "cwd",
                "Host",
                "localhost",
                protocol,
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            );
            if protocol == "local" {
                s.enable_local_cwd_probe(|_| true);
            } else {
                s.set_remote_cwd_probe_policy(|_| Some(true));
            }
            s.set_status(SessionStatus::Connected, cx);
            s
        })
    });
    (terminal, sink)
}

fn tick(app: &TestAppContext, ms: u64) {
    app.run_until_parked();
    app.background_executor
        .advance_clock(Duration::from_millis(ms));
    app.run_until_parked();
}

#[test]
fn ssh_debounces_commands_without_opening_more_channels_at_prompt_return() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "ssh");
    for _ in 0..2 {
        app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"pwd\r", cx)));
        tick(&app, 120);
        assert!(sink.0.lock().is_empty());
    }
    tick(&app, 31);
    assert_eq!(sink.0.lock().len(), 1);
    app.update(|cx| session.update(cx, |s, cx| s.local_command_finished(cx)));
    tick(&app, 151);
    assert_eq!(sink.0.lock().len(), 1);
    sink.0.lock()[0].try_send(Some("/work".into())).unwrap();
    app.run_until_parked();
    app.update(|cx| {
        let s = session.read(cx);
        assert_eq!(s.live_cwd(), Some("/work"));
        assert_eq!(s.renderer_cwd_for_files(), None);
    });
}

#[test]
fn local_prompt_refreshes_slow_command_and_same_path_osc7_wins_over_pending_reply() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "local");
    app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"sleep 1; cd /after\r", cx)));
    tick(&app, 151);
    sink.0.lock()[0].try_send(Some("/before".into())).unwrap();
    tick(&app, 1000);
    app.update(|cx| {
        session.update(cx, |s, cx| {
            assert_eq!(s.live_cwd(), Some("/before"));
            s.local_command_finished(cx);
        })
    });
    tick(&app, 151);
    assert_eq!(sink.0.lock().len(), 2);
    app.update(|cx| {
        session.update(cx, |s, cx| {
            for _ in 0..2 {
                s.engine.feed_bytes(b"\x1b]7;file://localhost/before\x07");
                s.drain_engine_side_events(cx);
            }
        })
    });
    let _ = sink.0.lock()[1].try_send(Some("/stale".into()));
    app.run_until_parked();
    app.update(|cx| {
        let s = session.read(cx);
        assert_eq!(s.renderer_cwd_for_files(), Some("/before"));
        assert_eq!(s.local_cwd_probe.report_revision, 2);
    });
}

#[test]
fn reconnect_cancels_inflight_probe_and_rejects_submissions_until_connected() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "ssh");
    app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"pwd\r", cx)));
    tick(&app, 151);
    assert_eq!(sink.0.lock().len(), 1);
    app.update(|cx| {
        session.update(cx, |s, cx| {
            s.set_status(SessionStatus::Reconnecting, cx);
            s.set_status(SessionStatus::Connected, cx);
        })
    });
    let _ = sink.0.lock()[0].try_send(Some("/old".into()));
    tick(&app, 151);
    app.update(|cx| {
        session.update(cx, |s, cx| {
            assert_eq!(s.live_cwd(), None);
            s.set_status(SessionStatus::Connecting, cx);
            s.note_typed_input(b"pwd\r", cx);
            s.set_status(SessionStatus::Connected, cx);
        })
    });
    tick(&app, 151);
    assert_eq!(sink.0.lock().len(), 1);
    app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"pwd\r", cx)));
    tick(&app, 151);
    assert_eq!(sink.0.lock().len(), 2);
    app.update(|_| drop(session));
    app.run_until_parked();
    assert!(sink.0.lock()[1].is_closed());
}

#[path = "eligibility_tests.rs"]
mod eligibility_tests;

#[test]
fn backend_samples_do_not_suppress_strict_probe_or_displace_shell_reports() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "ssh");
    let revision = || app.update(|cx| session.read(cx).cwd_observation_revision());
    let initial = revision();
    app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"cd /work\r", cx)));
    assert_ne!(revision(), initial);
    tick(&app, 149);
    assert!(sink.0.lock().is_empty());
    app.update(|cx| session.update(cx, |s, cx| {
        s.apply_backend_event(TerminalByteEvent::Cwd("/work".into()), cx);
        assert_eq!(s.live_cwd(), Some("/work"));
        assert_eq!(s.renderer_cwd_for_files(), None);
        assert_eq!(s.local_cwd_probe.source, Some(CwdSource::Backend));
        assert_eq!(s.trusted_cwd_for_files(), None);
    }));
    let sampled = revision();
    tick(&app, 2);
    assert_eq!(sink.0.lock().len(), 1);
    sink.0.lock()[0].try_send(Some("/work".into())).unwrap();
    app.run_until_parked();
    assert_ne!(revision(), sampled);
    app.update(|cx| session.update(cx, |s, cx| {
        assert_eq!(s.local_cwd_probe.source, Some(CwdSource::BackendStrict));
        assert_eq!(s.trusted_cwd_for_files(), Some("/work"));
        s.apply_backend_event(TerminalByteEvent::Cwd("/login".into()), cx);
        assert_eq!(s.live_cwd(), Some("/work"));
        for _ in 0..2 {
            let before = s.cwd_observation_revision();
            s.engine.feed_bytes(b"\x1b]7;file://localhost/work\x07");
            s.drain_engine_side_events(cx);
            assert_ne!(s.cwd_observation_revision(), before);
        }
        s.apply_backend_event(TerminalByteEvent::Cwd("/login".into()), cx);
        assert_eq!(s.renderer_cwd_for_files(), Some("/work"));
        assert_eq!(s.trusted_cwd_for_files(), Some("/work"));
        let before = s.cwd_observation_revision();
        s.replace_sink(sink.clone());
        assert_ne!(s.cwd_observation_revision(), before);
        assert!(s.live_cwd().is_none());
        let before = s.cwd_observation_revision();
        s.set_transport_protocol("local", cx);
        assert_ne!(s.cwd_observation_revision(), before);
    }));
}

#[test]
fn stale_and_malformed_backend_replies_cannot_publish_a_directory() {
    let app = TestAppContext::single();
    let (session, sink) = terminal(&app, "ssh");
    for _ in 0..2 {
        app.update(|cx| session.update(cx, |s, cx| s.note_typed_input(b"pwd\r", cx)));
        tick(&app, 151);
    }
    assert_eq!(sink.0.lock().len(), 2);
    let _ = sink.0.lock()[0].try_send(Some("/old".into()));
    app.run_until_parked();
    app.update(|cx| session.update(cx, |s, cx| {
        assert!(s.live_cwd().is_none());
        s.apply_backend_event(TerminalByteEvent::Cwd("/ok".into()), cx);
    }));
    sink.0.lock()[1].try_send(Some("  ".into())).unwrap();
    app.run_until_parked();
    app.update(|cx| assert_eq!(session.read(cx).live_cwd(), Some("/ok")));
}
