use super::*;
use crate::backend::{BroadcastBus, BroadcastScope};
use parking_lot::Mutex;
use std::sync::Arc;

fn fixture(
    ui: &mut VisualTestContext,
    session: &Entity<TerminalSessionEntity>,
    sink: &Arc<RecordingByteSink>,
    draft: bool,
) -> (Arc<RecordingByteSink>, Arc<Mutex<Vec<String>>>) {
    let peer = RecordingByteSink::new();
    let history = Arc::new(Mutex::new(Vec::new()));
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            let log = history.clone();
            s.on_history_command = Some(Arc::new(move |_, _, _, cmd| {
                log.lock().push(cmd.to_owned())
            }));
            s.engine.feed_bytes(b"\x1b[?2004huser@host:~$ ");
            if draft {
                s.send_input(bytes::Bytes::from_static(b"echo "), cx);
                s.engine.feed_bytes(b"echo ");
            }
            let bus = BroadcastBus::new();
            bus.register(s.session_id.clone(), sink.clone());
            bus.register("receiver", peer.clone());
            bus.set_scope(BroadcastScope::Global);
            s.broadcast = Some(bus);
        })
    });
    (peer, history)
}

fn next_line(ui: &mut VisualTestContext) {
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(251));
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn confirmed_lines_preserve_local_prefix_only_in_source_history() {
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, true);
        preview(ui, &session, "one\r\n\rtwo\n");
        click_selector(ui, "connection-action-Send line by line");
        ui.run_until_parked();
        assert_eq!(&*history.lock(), &["echo one"]);
        next_line(ui);
        next_line(ui);
        assert_eq!(sink.written_utf8(), "echo one\r\rtwo\r");
        assert_eq!(peer.written_utf8(), "one\r\rtwo\r");
        assert_eq!(&*history.lock(), &["echo one", "two"]);
    });
}

#[::core::prelude::v1::test]
fn failed_write_neither_publishes_pending_draft_nor_broadcasts() {
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, true);
        *sink.closed.lock() = true;
        ui.update(|_, cx| session.update(cx, |s, cx| s.paste_line_by_line("\nnever", cx)));
        ui.run_until_parked();
        next_line(ui);
        assert_eq!(sink.written_utf8(), "echo ");
        assert!(history.lock().is_empty());
        assert_eq!(peer.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn clearing_history_during_paste_keeps_writes_but_invalidates_old_receipts() {
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, false);
        ui.update(|_, cx| session.update(cx, |s, cx| s.paste_line_by_line("first\nsecond", cx)));
        ui.run_until_parked();
        assert_eq!(&*history.lock(), &["first"]);
        ui.update(|_, cx| session.update(cx, |s, _| s.compose.clear_history()));
        next_line(ui);
        assert_eq!(&*history.lock(), &["first"]);
        assert_eq!(peer.written_utf8(), "first\rsecond\r");
    });
}

#[::core::prelude::v1::test]
fn sensitive_prompt_between_lines_blocks_history_and_peer() {
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, false);
        ui.update(|_, cx| session.update(cx, |s, cx| s.paste_line_by_line("first\nprivate", cx)));
        ui.run_until_parked();
        ui.update(|_, cx| {
            session.update(cx, |s, _| {
                s.engine
                    .sensitive_input
                    .store(true, std::sync::atomic::Ordering::Release)
            })
        });
        next_line(ui);
        assert_eq!(sink.written_utf8(), "first\rprivate\r");
        assert_eq!(&*history.lock(), &["first"]);
        assert_eq!(peer.written_utf8(), "first\r");
    });
}

#[derive(Default)]
struct PaceSink {
    version: std::sync::atomic::AtomicU64,
    lines: Mutex<Vec<(bytes::Bytes, bool)>>,
    pending: Mutex<Vec<async_channel::Sender<bool>>>,
}

impl crate::backend::TerminalByteSink for PaceSink {
    fn send_bytes(&self, _: bytes::Bytes) {
        panic!("unexpected unclassified write")
    }
    fn send_paced_broadcast_line(&self, bytes: bytes::Bytes, private: bool) {
        self.lines.lock().push((bytes, private));
    }
    fn write_compose(&self, bytes: bytes::Bytes, private: bool) -> async_channel::Receiver<bool> {
        let (tx, rx) = async_channel::bounded(1);
        self.lines.lock().push((bytes, private));
        self.pending.lock().push(tx);
        rx
    }
    fn advance_input_version(&self) -> u64 {
        self.version
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            + 1
    }
    fn input_version(&self) -> u64 {
        self.version.load(std::sync::atomic::Ordering::Acquire)
    }
    fn send_interrupt(&self) {
        unreachable!()
    }
    fn resize(&self, _: u16, _: u16) {}
    fn close(&self) {}
}

#[::core::prelude::v1::test]
fn manual_input_removes_only_that_peer_and_newly_joined_peers_get_no_suffix() {
    use crate::backend::TerminalByteSink;
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, false);
        let busy = Arc::new(PaceSink::default());
        let late = RecordingByteSink::new();
        let bus = ui.update(|_, cx| session.read(cx).broadcast.clone().unwrap());
        bus.register("busy", busy.clone());
        ui.update(|_, cx| session.update(cx, |s, cx| s.paste_line_by_line("first\nnext", cx)));
        ui.run_until_parked();
        busy.advance_input_version();
        bus.register("late", late.clone());
        next_line(ui);
        assert_eq!(
            &*busy.lines.lock(),
            &[(bytes::Bytes::from_static(b"first\r"), false)]
        );
        assert!(busy.pending.lock().is_empty());
        assert_eq!(peer.written_utf8(), "first\rnext\r");
        assert_eq!(late.written_utf8(), "");
        assert_eq!(&*history.lock(), &["first", "next"]);
    });
}

#[::core::prelude::v1::test]
fn delayed_receipt_after_new_input_records_original_but_stops_fanout() {
    use crate::backend::TerminalByteSink;
    with_window(|ui, _, session, sink| {
        let (peer, history) = fixture(ui, &session, &sink, true);
        let source = Arc::new(PaceSink::default());
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.sink = source.clone();
                s.broadcast
                    .as_ref()
                    .unwrap()
                    .register(s.session_id.clone(), source.clone());
                s.paste_line_by_line("old\nnext", cx)
            })
        });
        ui.run_until_parked();
        assert!(history.lock().is_empty());
        assert_eq!(peer.written_utf8(), "");
        source.advance_input_version();
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\r\nuser@host:~$ new"));
        source.pending.lock().pop().unwrap().try_send(true).unwrap();
        ui.run_until_parked();
        next_line(ui);
        assert_eq!(&*history.lock(), &["echo old"]);
        assert_eq!(peer.written_utf8(), "");
        assert_eq!(source.lines.lock().len(), 1);
    });
}

#[::core::prelude::v1::test]
fn sensitive_receipt_never_records_and_opt_in_only_delivers_tagged_payloads() {
    for bypass in [false, true] {
        with_window(|ui, _, session, sink| {
            let (_, history) = fixture(ui, &session, &sink, false);
            let source = Arc::new(PaceSink::default());
            let target = Arc::new(PaceSink::default());
            ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    s.sink = source.clone();
                    s.compose.allow_broadcast_during_password = bypass;
                    let bus = s.broadcast.as_ref().unwrap();
                    bus.register(s.session_id.clone(), source.clone());
                    bus.register("target", target.clone());
                    s.paste_line_by_line("demo", cx);
                })
            });
            ui.run_until_parked();
            assert!(history.lock().is_empty());
            assert!(target.lines.lock().is_empty());
            ui.update(|_, cx| {
                session
                    .read(cx)
                    .engine
                    .sensitive_input
                    .store(true, std::sync::atomic::Ordering::Release)
            });
            source.pending.lock().pop().unwrap().try_send(true).unwrap();
            ui.run_until_parked();
            assert!(history.lock().is_empty());
            if bypass {
                assert_eq!(
                    &*target.lines.lock(),
                    &[(bytes::Bytes::from_static(b"demo\r"), true)]
                );
            } else {
                assert!(target.lines.lock().is_empty());
            }
        });
    }
}
