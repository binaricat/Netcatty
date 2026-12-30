use super::*;
use crate::compose_context::ComposeContext;
use gpui_kit::{AppContext, TestAppContext};

struct Request {
    cwd: Option<String>,
    dirs: bool,
    reply: async_channel::Sender<ComposeContext>,
}

#[derive(Default)]
struct ContextSink(Mutex<Vec<Request>>);

impl TerminalByteSink for ContextSink {
    fn send_bytes(&self, _: bytes::Bytes) { unreachable!() }
    fn write_compose(&self, _: bytes::Bytes, _: bool) -> async_channel::Receiver<bool> { unreachable!() }
    fn send_interrupt(&self) { unreachable!() }
    fn resize(&self, _: u16, _: u16) {}
    fn close(&self) {}

    fn request_git_branches(&self, _: String, _: String) -> Option<async_channel::Receiver<Option<Vec<String>>>> { panic!("unexpected Git branches") }
    fn request_git_changes(&self, _: String, _: String) -> Option<async_channel::Receiver<Option<(usize, usize, usize)>>> { panic!("unexpected Git changes") }

    fn change_powershell_directory(&self, target: String, current: crate::compose_context::CurrentPrompt) -> Option<async_channel::Receiver<bool>> {
        assert!(current());
        assert_eq!(target, r"C:\Lab\Child A");
        let (tx, rx) = async_channel::bounded(1);
        tx.try_send(true).unwrap();
        Some(rx)
    }

    fn request_compose_context(&self, cwd: Option<String>, dirs: bool) -> Option<async_channel::Receiver<ComposeContext>> {
        let (reply, rx) = async_channel::bounded(1);
        self.0.lock().push(Request { cwd, dirs, reply });
        Some(rx)
    }
}

#[test]
fn win32_cwd_picker_revalidates_and_relists() {
    use crate::chrome::{directory_picker::DirectoryNavigation, TerminalChromeAction};
    let app = TestAppContext::single();
    let sink = Arc::new(ContextSink::default());
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        cx.new(|cx| TerminalSessionEntity::new("test", "Local", "local", "local", sink.clone(), None, None, TerminalConfig::default(), cx))
    });
    let request = || app.update(|cx| session.update(cx, |s, cx| {
        s.status = SessionStatus::Connected;
        s.compose.context_chips_enabled = true;
        s.refresh_compose_context(true, cx);
        sink.0.lock().last().unwrap().reply.clone()
    }));
    let first = request();
    first.try_send(ComposeContext::default()).unwrap();
    app.run_until_parked();
    let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let listing = || {
        let flag = live.clone();
        ComposeContext {
            cwd: Some(r"C:\Lab".into()),
            win32_current: Some(Arc::new(move || flag.load(Ordering::Acquire))),
            directories: Some(vec![ComposeDirectoryEntry { name: "Child A".into(), path: r"C:\Lab\Child A".into(), hidden: false }]),
            ..Default::default()
        }
    };
    request().try_send(listing()).unwrap();
    app.run_until_parked();
    app.update(|cx| session.update(cx, |s, cx| {
        assert!(s.cwd.is_none());
        assert_eq!(s.compose_cwd(), Some(r"C:\Lab"));
        s.engine.feed_bytes(b"PS C:\\Lab> ");
        let mut picker = DirectoryNavigation::default();
        picker.update(&s.compose, s.compose_cwd(), "Child");
        let Some(TerminalChromeAction::SelectComposeDirectory(path)) = picker.select() else { panic!("no child") };
        assert!(s.choose_directory(r"C:\Other", false, cx).is_none());
        assert!(s.choose_directory(&path, false, cx).is_some());
    }));
    app.run_until_parked();
    live.store(false, Ordering::Release);
    app.background_executor.advance_clock(Duration::from_millis(200));
    app.run_until_parked();
    let requests = sink.0.lock();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].dirs);
    requests[2].reply.try_send(ComposeContext {
        win32_current: Some(Arc::new(|| true)), cwd: Some(r"C:\Lab\Child A".into()),
        directories: Some(vec![]), ..Default::default()
    }).unwrap();
    drop(requests);
    app.run_until_parked();
    app.update(|cx| assert_eq!(session.read(cx).compose_cwd(), Some(r"C:\Lab\Child A")));
    request().try_send(listing()).unwrap();
    app.run_until_parked();
    app.update(|cx| session.update(cx, |s, cx| {
        assert!(s.compose_cwd().is_none() && s.compose.directory_entries.is_empty());
        s.apply_backend_event(TerminalByteEvent::Cwd(r"C:\Lab".into()), cx);
        assert!(s.choose_directory(r"C:\Lab\Child A", false, cx).is_none());
    }));
}

#[test]
fn queued_osc7_cwd_is_discarded_only_on_reconnect() {
    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        for reconnect in [false, true] {
            let session = cx.new(|cx| TerminalSessionEntity::new(
                "test", "SSH", "ssh", "ssh", Arc::new(ContextSink::default()),
                None, None, TerminalConfig::default(), cx,
            ));
            session.update(cx, |s, cx| {
                s.status = SessionStatus::Connected;
                s.engine.feed_bytes(b"\x1b]7;file://localhost/old\x07");
                assert!(s.engine.side_events.lock().iter().any(|event| {
                    matches!(event, TerminalSideEvent::Cwd(path) if path == "/old")
                }));
                assert!(s.cwd.is_none());

                if reconnect {
                    s.replace_sink(Arc::new(ContextSink::default()));
                }
                s.drain_engine_side_events(cx);
                assert_eq!(s.cwd.as_deref(), (!reconnect).then_some("/old"));

                s.engine.feed_bytes(b"\x1b]7;file://localhost/new\x07");
                s.drain_engine_side_events(cx);
                assert_eq!(s.cwd.as_deref(), Some("/new"));
            });
        }
    });
}

#[test]
fn initial_cwd_refreshes_once_after_empty_reply() {
    check_initial_cwd(true);
}

#[test]
fn initial_cwd_preserves_pending_listing_and_rejects_stale_reply() {
    check_initial_cwd(false);
}

fn check_initial_cwd(empty_first: bool) {
    let app = TestAppContext::single();
    let sink = Arc::new(ContextSink::default());
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| TerminalSessionEntity::new(
            "test", "Local", "local", "local", sink.clone(), None, None, TerminalConfig::default(), cx,
        ));
        session.update(cx, |s, cx| {
            s.status = SessionStatus::Connected;
            s.compose.open = true;
            s.compose.context_chips_enabled = true;
            s.refresh_compose_context(!empty_first, cx);
        });
        session
    });
    let first = {
        let requests = sink.0.lock();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].cwd, None);
        requests[0].reply.clone()
    };
    if empty_first {
        first.try_send(ComposeContext::default()).unwrap();
        app.run_until_parked();
        assert_eq!(sink.0.lock().len(), 1);
    }
    app.update(|cx| session.update(cx, |s, cx| {
        for _ in 0..2 {
            s.apply_backend_event(TerminalByteEvent::InitialLocalCwd("/work".into()), cx);
        }
    }));
    let second = {
        let requests = sink.0.lock();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].cwd.as_deref(), Some("/work"));
        assert_eq!(requests[1].dirs, !empty_first);
        requests[1].reply.clone()
    };
    if !empty_first {
        first.try_send(ComposeContext { cwd: Some("/old".into()), home: Some("/stale".into()), ..Default::default() }).unwrap();
        app.run_until_parked();
        app.update(|cx| {
            let s = session.read(cx);
            assert_eq!(s.cwd.as_deref(), Some("/work"));
            assert!(s.compose.cwd_home.is_none());
            assert!(s.compose.directory_loading);
        });
    }
    second.try_send(ComposeContext {
        cwd: Some("/work".into()), home: Some("/home/test".into()),
        directories: (!empty_first).then(Vec::new), ..Default::default()
    }).unwrap();
    app.run_until_parked();
    app.update(|cx| session.update(cx, |s, cx| {
        assert_eq!(s.compose.cwd_home.as_deref(), Some("/home/test"));
        assert_eq!(s.compose.directories_cwd.as_deref(), (!empty_first).then_some("/work"));
        assert!(!s.compose.directory_loading);
        s.apply_backend_event(TerminalByteEvent::Cwd("/work".into()), cx);
    }));
    assert_eq!(sink.0.lock().len(), 2);
}

#[test]
fn compose_attempt_boundary_rejects_late_replies_even_on_the_same_path() {
    let app = TestAppContext::single();
    app.update(gpui_kit::init);
    for end in [Some(SessionStatus::Disconnected), Some(SessionStatus::Error), None] {
        for next in ["/A", "/B"] {
            let old = Arc::new(ContextSink::default());
            let new = Arc::new(ContextSink::default());
            let session = app.update(|cx| cx.new(|cx| TerminalSessionEntity::new(
                "boundary", "Local", "local", "local", old.clone(), None, None, TerminalConfig::default(), cx,
            )));
            app.update(|cx| session.update(cx, |s, cx| {
                s.status = SessionStatus::Connected;
                s.compose.context_chips_enabled = true;
                s.set_observed_cwd(Some("/A".into()));
                if end.is_none() {
                    s.set_observed_cwd(None);
                    assert_eq!(s.compose.last_confirmed_cwd.as_deref(), Some("/A"));
                }
                s.refresh_compose_context(true, cx);
                assert!(s.compose.directory_loading);
                s.compose.git_branch = Some("old".into());
                s.compose.context_worktree = Some("/A".into());
                s.compose.git_changes_loading = true;
                s.compose.git_dirty_count = 3;
                s.win32_prompt = Some((r"C:\Old".into(), Arc::new(|| true)));
                if let Some(status) = end.clone() {
                    s.set_status(status, cx);
                    s.apply_backend_event(TerminalByteEvent::InitialLocalCwd("/late".into()), cx);
                    s.apply_backend_event(TerminalByteEvent::Cwd("/late".into()), cx);
                } else {
                    s.replace_sink(new.clone());
                }
                assert!(s.compose_cwd().is_none() && s.compose.last_confirmed_cwd.is_none());
                assert!(s.compose.git_branch.is_none() && s.compose.context_worktree.is_none());
                assert!(!s.compose.directory_loading && !s.compose.git_changes_loading);
                assert_eq!(s.compose.git_dirty_count, 0);
                if end.is_some() { s.replace_sink(new.clone()); }
                s.set_status(SessionStatus::Connected, cx);
                s.set_observed_cwd(Some(next.into()));
                s.refresh_compose_context(true, cx);
            }));
            old.0.lock().pop().unwrap().reply.try_send(ComposeContext {
                cwd: Some("/A".into()), home: Some("/stale".into()), ..Default::default()
            }).unwrap();
            app.run_until_parked();
            app.update(|cx| {
                let s = session.read(cx);
                assert_eq!(s.compose_cwd(), Some(next));
                assert!(s.compose.cwd_home.is_none() && s.compose.directory_loading);
            });
            new.0.lock().pop().unwrap().reply.try_send(ComposeContext {
                cwd: Some(next.into()), directories: Some(vec![]), ..Default::default()
            }).unwrap();
            app.run_until_parked();
            app.update(|cx| {
                let s = session.read(cx);
                assert_eq!(s.compose.directories_cwd.as_deref(), Some(next));
                assert!(!s.compose.directory_loading);
            });
        }
    }
}

#[test]
fn compose_attempt_preserves_only_the_restored_local_cwd() {
    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| TerminalSessionEntity::new(
            "restore", "Local", "local", "local", Arc::new(ContextSink::default()), None, None, TerminalConfig::default(), cx,
        ));
        session.update(cx, |s, _| {
            s.restore_disconnected = true;
            s.cwd = Some("/saved".into());
            s.win32_prompt = Some((r"C:\Old".into(), Arc::new(|| true)));
            s.replace_sink(Arc::new(ContextSink::default()));
            assert_eq!(s.compose_cwd(), Some("/saved"));
            assert!(s.local_cwd_probe.source.is_none());
        });
    });
}

#[test]
fn compose_replies_cannot_restore_pre_command_paths_or_overwrite_osc7() {
    let app = TestAppContext::single();
    let sink = Arc::new(ContextSink::default());
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        cx.new(|cx| TerminalSessionEntity::new(
            "cwd", "SSH", "ssh", "ssh", sink.clone(), None, None, TerminalConfig::default(), cx,
        ))
    });
    app.update(|cx| session.update(cx, |s, cx| {
        s.status = SessionStatus::Connected;
        s.set_remote_cwd_probe_policy(|_| Some(false));
        s.compose.context_chips_enabled = true;
        s.refresh_compose_context(true, cx);
        s.note_typed_input(b"cd /shell\r", cx);
    }));
    sink.0.lock().pop().unwrap().reply.try_send(ComposeContext {
        cwd: Some("/old".into()), ..Default::default()
    }).unwrap();
    app.run_until_parked();
    app.update(|cx| session.update(cx, |s, cx| {
        assert!(s.live_cwd().is_none());
        assert!(!s.compose.directory_loading);
        s.engine.feed_bytes(b"\x1b]7;file://localhost/shell\x07");
        s.drain_engine_side_events(cx);
    }));
    for path in [Some("/login"), None, Some("/shell")] {
        app.update(|cx| session.update(cx, |s, cx| s.refresh_compose_context(true, cx)));
        sink.0.lock().pop().unwrap().reply.try_send(ComposeContext {
            cwd: path.map(str::to_owned),
            directories: Some(Vec::new()),
            ..Default::default()
        }).unwrap();
        app.run_until_parked();
        app.update(|cx| {
            let s = session.read(cx);
            assert_eq!(s.renderer_cwd_for_files(), Some("/shell"));
            assert_eq!(s.compose.directories_cwd.as_deref(), path.filter(|p| *p == "/shell"));
            assert!(!s.compose.directory_loading);
        });
    }
}

#[test]
fn picker_change_retires_only_the_directory_seen_at_write_time() {
    let app = TestAppContext::single();
    app.update(gpui_kit::init);
    for early_report in [false, true] {
        let sink = Arc::new(ContextSink::default());
        let (tx, rx) = async_channel::bounded(1);
        let session = app.update(|cx| cx.new(|cx| {
            let mut s = TerminalSessionEntity::new(
                "picker", "SSH", "ssh", "ssh", sink.clone(), None, None, TerminalConfig::default(), cx,
            );
            s.status = SessionStatus::Connected;
            s.compose.context_chips_enabled = true;
            s.observe_osc7_cwd("/old".into(), cx);
            s.compose.directory_change_pending = true;
            let _ = s.track_context_write(rx, false, false, cx);
            if early_report {
                s.observe_osc7_cwd("/new".into(), cx);
            }
            s
        }));
        tx.try_send(true).unwrap();
        app.run_until_parked();
        app.update(|cx| {
            let s = session.read(cx);
            assert_eq!(s.live_cwd(), early_report.then_some("/new"));
        });
        app.background_executor.advance_clock(Duration::from_millis(151));
        app.run_until_parked();
        sink.0.lock().pop().unwrap().reply.try_send(ComposeContext {
            cwd: Some(if early_report { "/login" } else { "/new" }.into()),
            ..Default::default()
        }).unwrap();
        app.run_until_parked();
        app.update(|cx| assert_eq!(session.read(cx).live_cwd(), Some("/new")));
    }
}
