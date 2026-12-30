use super::*;
use crate::backend::{BroadcastBus, BroadcastScope, RecordingByteSink};
use gpui_kit::{AppContext as _, TestAppContext};

#[test]
fn host_backspace_behavior_is_per_recipient_and_only_maps_bare_del() {
    TestAppContext::single().update(|cx| {
        let bus = BroadcastBus::new();
        bus.set_scope(BroadcastScope::Global);
        let mut create = |id: &'static str, ctrl_h| {
            let sink = RecordingByteSink::new();
            let entity = cx.new(|cx| {
                let mut session = TerminalSessionEntity::new(
                    id,
                    id,
                    id,
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                );
                session.set_status(SessionStatus::Connected, cx);
                session.ctrl_h_backspace = ctrl_h;
                session.attach_broadcast(bus.clone());
                session
            });
            (entity, sink)
        };
        let (source, first) = create("source", false);
        let (target, second) = create("target", true);
        for session in [&source, &target] {
            session.update(cx, |s, cx| {
                for key in ["backspace", "alt-backspace"] {
                    let key = Keystroke::parse(key).unwrap();
                    let action =
                        win32::encode(&key, &s.config, KeyEncodingMode::default(), true, None);
                    s.send_keyboard_press(&key, kitty::KeyPhase::Press, action, cx);
                }
            });
        }
        assert_eq!(first.written_utf8(), "\x7f\x1b\x7f".repeat(2));
        assert_eq!(second.written_utf8(), "\x08\x1b\x7f".repeat(2));
    });
}

#[test]
fn win32_mixed_broadcast_reencodes_down_up_ime_and_drops_stale_release() {
    TestAppContext::single().update(|cx| {
        let bus = BroadcastBus::new();
        bus.set_scope(BroadcastScope::Global);
        let mut create = |id: &'static str| {
            let sink = RecordingByteSink::new();
            let entity = cx.new(|cx| {
                let mut session = TerminalSessionEntity::new(
                    id,
                    id,
                    id,
                    id,
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                );
                session.set_status(SessionStatus::Connected, cx);
                session.attach_broadcast(bus.clone());
                session
            });
            (entity, sink)
        };
        let (local, conpty) = create("local");
        let (remote, ssh) = create("ssh");
        local.update(cx, |session, _| {
            session
                .engine
                .inner
                .lock()
                .screen_switch
                .set_win32(Some(false));
            session.push_bytes(b"\x1b[?9001h\x1b[>31u");
        });
        let key = Keystroke::parse("a").unwrap();
        remote.update(cx, |s, cx| {
            let press = |s: &mut TerminalSessionEntity, cx: &mut Context<TerminalSessionEntity>| {
                s.send_keyboard_press(
                    &key,
                    kitty::KeyPhase::Press,
                    EncodedKeyAction::SendBytes(Bytes::from_static(b"a")),
                    cx,
                )
            };
            let received = press(s, cx);
            assert!(received.pending());
            s.send_keyboard_release(&key, received, cx);
            assert_eq!(ssh.written_utf8(), "a");
            assert_eq!(
                conpty.written_utf8(),
                "\x1b[65;30;97;1;0;1_\x1b[65;30;97;0;0;1_"
            );
            s.send_composition_text("中", cx);
            assert_eq!(ssh.written_utf8(), "a中");
            assert!(conpty.written_utf8().ends_with("中"));
            let received = press(s, cx);
            let before = conpty.written_utf8();
            local.update(cx, |other, _| other.push_bytes(b"\x1b[?9001l\x1b[?9001h"));
            s.send_keyboard_release(&key, received, cx);
            assert_eq!(conpty.written_utf8(), before);
        });
        local.update(cx, |s, cx| {
            let action = win32::encode(
                &key,
                &s.config,
                KeyEncodingMode::default(),
                true,
                s.engine.win32_epoch(),
            );
            let received = s.send_keyboard_press(&key, kitty::KeyPhase::Press, action, cx);
            s.send_keyboard_release(&key, received, cx);
            assert_eq!(ssh.written_utf8(), "a中aa");
        });
    });
}
