use super::*;

const DATA: &str = "open-editor;v=1;editor=zed;kind=file;path_b64=6aG555uuL015IGZpbGUucnM";
fn wrap(osc: &str) -> String {
    format!("\x1bPtmux;{}\x1b\\", osc.replace('\x1b', "\x1b\x1b"))
}

#[::core::prelude::v1::test]
fn osc7337_tmux_waits_for_st_across_every_split_and_preserves_neighboring_text() {
    let frame = wrap(&format!("\x1b]7337;{DATA}\x07"));
    for frame in [frame.clone(), wrap(&frame)] {
        for cut in 0..frame.len() {
            let e = TerminalEngine::new(20, 4, 10);
            e.feed_bytes(b"before");
            e.feed_bytes(&frame.as_bytes()[..cut]);
            assert!(e.drain_side_events().is_empty());
            e.feed_bytes(&frame.as_bytes()[cut..]);
            e.feed_bytes(b"after");
            let events = e.drain_side_events();
            assert!(
                matches!(&events[..],[TerminalSideEvent::Osc7337ExternalEditor{payload}] if payload == DATA),
                "split {cut}: {events:?}"
            );
            let snap = e.snapshot(false);
            assert_eq!(
                snap.visible_rows[0]
                    .cells
                    .iter()
                    .take(11)
                    .map(|c| c.c)
                    .collect::<String>(),
                "beforeafter"
            );
        }
    }
}

#[::core::prelude::v1::test]
fn osc7337_tmux_payload_boundary_is_byte_based_for_both_envelopes() {
    for size in [4096, 4097] {
        let prefix = "open-editor;path=/文";
        let n = size - prefix.len();
        let path = format!("{prefix}{}{}", "%41".repeat(n / 3), "x".repeat(n % 3));
        assert_eq!(osc7337::parse(&path, None).is_some(), size == 4096);
        let single = wrap(&format!("\x1b]7337;{path}\x07"));
        for frame in [single.clone(), wrap(&single)] {
            let e = TerminalEngine::new(20, 4, 10);
            for b in frame.bytes() {
                e.feed_bytes(&[b]);
            }
            let events = e.drain_side_events();
            if size == 4096 {
                assert!(
                    matches!(&events[..],[TerminalSideEvent::Osc7337ExternalEditor{payload}] if payload == &path)
                );
            } else {
                assert!(events.is_empty());
            }
        }
    }
}

#[::core::prelude::v1::test]
fn osc7337_tmux_rejects_excess_nesting_mixed_overlong_and_unescaped_frames() {
    let plain = format!("\x1b]7337;{DATA}\x07");
    let single = wrap(&plain);
    let double = wrap(&single);
    for frame in [
        wrap(&double),
        wrap(&wrap(&double)),
        wrap(&format!("{single}{single}")),
        wrap(&format!("{single}{plain}")),
        wrap(&wrap(&format!("{plain}\x1b]52;c;eA==\x07"))),
        double.replace("\x1b\x1b\x1b\x1b]", "\x1b\x1b]"),
        double.replace("Ptmux;\x1b\x1b\x1b\x1b]", "Pother;\x1b\x1b\x1b\x1b]"),
        double.replace("\x07\x1b\x1b\\", "\x07"),
        double.replace("\x07\x1b\x1b\\", "\x07\x1b\\"),
        format!("\x1bPother;{double}\x1b\\"),
        double.replacen("Ptmux;", "Pouter;", 1),
        wrap(&format!("{plain}{plain}")),
        wrap(&format!("{plain}\x1b]52;c;eA==\x07")),
        wrap("\x1b]52;c;eA==\x07"),
        wrap("\x1b]7;file:///tmp\x07"),
        wrap(&format!("\x1b]7337;{DATA}{}\x07", ";".repeat(4096))),
        format!("\x1bPtmux;{plain}\x1b\\"),
        format!("\x1bPouter;{}\x1b\\", wrap(&plain)),
    ] {
        let e = TerminalEngine::new(20, 4, 10);
        for chunk in frame.as_bytes().chunks(3) {
            e.feed_bytes(chunk);
        }
        assert!(e.drain_side_events().is_empty());
        e.feed_bytes(plain.as_bytes());
        assert!(matches!(
            e.drain_side_events().as_slice(),
            [TerminalSideEvent::Osc7337ExternalEditor { .. }]
        ));
    }
}

#[cfg(feature = "ui-tests")]
#[::core::prelude::v1::test]
fn osc7337_tmux_only_dispatches_valid_requests_to_connected_ssh_without_prompts() {
    use crate::backend::RecordingByteSink;
    use gpui_kit::{AppContext as _, TestAppContext};
    TestAppContext::single().update(|cx| {
        let (tx, rx) = std::sync::mpsc::channel();
        let sink = RecordingByteSink::new();
        let session = cx.new(|cx| {
            let mut s = TerminalSessionEntity::new(
                "fake",
                "test",
                "fixture",
                "ssh",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            );
            s.set_status(SessionStatus::Connected, cx);
            s.cwd = Some("/work".into());
            s.on_osc7337 = Some(Arc::new(move |_, _, _, target, _| tx.send(target).unwrap()));
            s
        });
        session.update(cx, |s, cx| {
            let frame = wrap(&format!("\x1b]7337;{DATA}\x07"));
            for frame in [frame.clone(), wrap(&frame)] {
                for b in frame.as_bytes() {
                    s.engine.feed_bytes(&[*b]);
                    s.drain_engine_side_events(cx);
                }
                assert_eq!(
                    rx.try_recv().unwrap(),
                    Osc7337Target {
                        path: "/work/项目/My file.rs".into(),
                        editor: Some("zed"),
                        kind: "file"
                    }
                );
                assert!(rx.try_recv().is_err());
            }
            let frame = wrap(&frame);
            for bad in [
                frame.replace("editor=zed", "editor=invalid"),
                frame.replace("kind=file", "kind=file;argv=bad"),
                frame.replace("path_b64=", "path=%00;path_b64="),
            ] {
                s.engine.feed_bytes(bad.as_bytes());
                s.drain_engine_side_events(cx);
            }
            s.osc7337_confirm = Some(Osc7337ExternalEditorRequest {
                editor_label: "Fixture".into(),
                remote_path: "/dev/null".into(),
                host_label: "Mock".into(),
                origin: None,
            });
            s.engine.feed_bytes(frame.as_bytes());
            s.drain_engine_side_events(cx);
            s.osc7337_confirm = None;
            for protocol in ["local", "plugin:mock", "telnet"] {
                s.protocol = protocol.into();
                s.engine.feed_bytes(frame.as_bytes());
                s.drain_engine_side_events(cx);
            }
            s.protocol = "ssh".into();
            s.set_status(SessionStatus::Disconnected, cx);
            s.engine.feed_bytes(frame.as_bytes());
            s.drain_engine_side_events(cx);
        });
        assert!(rx.try_recv().is_err());
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn osc7337_tmux_disconnect_drops_partial_request_and_direct_osc_still_works() {
    let plain = format!("\x1b]7337;{DATA}\x07");
    let frame = wrap(&plain);
    let e = TerminalEngine::new(20, 4, 10);
    e.feed_bytes(&frame.as_bytes()[..frame.len() - 2]);
    e.prepare_reconnect();
    e.feed_bytes(b"\x1b\\");
    assert!(e.drain_side_events().is_empty());
    e.feed_bytes(format!("{plain}{frame}{plain}").as_bytes());
    assert_eq!(e.drain_side_events().iter().filter(|ev| matches!(ev,TerminalSideEvent::Osc7337ExternalEditor{payload} if payload == DATA)).count(), 3);
}
