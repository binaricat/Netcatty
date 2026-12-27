use super::paste_tests::with_window;
use super::*;
use gpui_kit::{Modifiers, test::TestWindowExt};
#[::core::prelude::v1::test]
fn archive_click_rechecks_session_and_inserts_bracketed_draft_only() {
    with_window(|ui, view, session, sink| {
        let bus = crate::backend::BroadcastBus::new();
        let at = ui.update(|w, cx| {
            session.update(cx, |s, _| {
                s.config.link_modifier = LinkModifier::None;
                s.archive_links_eligible = false;
                s.broadcast = Some(bus.clone());
                s.engine
                    .feed_bytes(b"\x1b[?2004h/tmp/a.zip\r\nuser@host:~$ ");
            });
            w.render_frame(cx);
            view.read(cx).metrics.lock().cell_bounds(2, 0).center()
        });
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        ui.simulate_mouse_down(at, MouseButton::Left, ctrl);
        ui.simulate_mouse_up(at, MouseButton::Left, ctrl);
        assert_eq!(sink.written_utf8(), "");
        ui.update(|_, cx| session.update(cx, |s, _| s.archive_links_eligible = true));
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_down(at, MouseButton::Left, ctrl);
        bus.set_scope(BroadcastScope::Workspace);
        ui.simulate_mouse_up(at, MouseButton::Left, ctrl);
        assert_eq!(sink.written_utf8(), "");
        bus.set_scope(BroadcastScope::Off);
        ui.simulate_mouse_down(at, MouseButton::Left, ctrl);
        ui.simulate_mouse_up(at, MouseButton::Left, ctrl);
        assert_eq!(
            sink.written_utf8(),
            "\x1b[200~unzip '/tmp/a.zip' -d '/tmp'\x1b[201~"
        );
    })
}

#[::core::prelude::v1::test]
fn archive_alt_rejects_stale_output_and_sensitive_prompt_then_resolves_relative_path() {
    with_window(|ui, view, session, sink| {
        let at=ui.update(|w,cx|{
            session.update(cx,|s,_|{
                s.config.link_modifier=LinkModifier::Alt;
                s.archive_links_eligible=true;
                s.engine.feed_bytes(b"\x1b]7;/work\x07user@host:~$ ls\r\nx.tar note\r\n\x1b]7;/work\x07user@host:~$ ");
            });
            w.render_frame(cx);
            view.read(cx).metrics.lock().cell_bounds(2,1).center()
        });
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        let cmd = Modifiers {
            platform: true,
            ..Default::default()
        };
        ui.simulate_mouse_down(at, MouseButton::Left, cmd);
        ui.simulate_mouse_up(at, MouseButton::Left, cmd);
        assert_eq!(sink.written_utf8(), "");
        ui.simulate_mouse_down(at, MouseButton::Left, alt);
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b7\x1b[2;7Hdone\x1b8")
        });
        ui.simulate_mouse_up(at, MouseButton::Left, alt);
        assert_eq!(sink.written_utf8(), "");
        ui.simulate_mouse_down(at, MouseButton::Left, alt);
        ui.update(|_, cx| session.read(cx).engine.set_explicit_sensitive_input(true));
        ui.simulate_mouse_up(at, MouseButton::Left, alt);
        assert_eq!(sink.written_utf8(), "");
        ui.update(|_, cx| session.read(cx).engine.set_explicit_sensitive_input(false));
        ui.simulate_mouse_down(at, MouseButton::Left, alt);
        ui.simulate_mouse_up(at, MouseButton::Left, alt);
        assert_eq!(sink.written_utf8(), "tar -xvf '/work/x.tar' -C '/work'");
    })
}
