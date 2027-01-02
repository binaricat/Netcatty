use super::paste_tests::with_window;
use super::wave2_ui_tests::click_selector;
use super::*;
use crate::backend::{BroadcastBus, RecordingByteSink};
use gpui_kit::{point, test::TestWindowExt, VisualTestContext};

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn compose_controls_align_with_first_editor_line() {
    for (draft, height) in [("", 120.), ("echo 你好\nsecond", 220.)] {
        with_window(|ui, view, session, _| {
            session.update(ui, |s, cx| {
                let group = BroadcastBus::new();
                group.register("peer", RecordingByteSink::new());
                s.attach_broadcast(group);
                s.compose.open = true;
                s.compose.height_px = height;
                s.compose.draft = draft.into();
                cx.notify();
            });
            frame(ui);
            let first = ui.read(|cx| {
                let input = view.read(cx).compose_input.as_ref().unwrap().read(cx);
                input.row_bounds(0).unwrap().center().y
            });
            for id in ["compose-send-target", "compose-close"] {
                let center = ui.debug_bounds(id).unwrap().center().y;
                assert!((center - first).abs() <= px(1.), "{id}: {center:?} vs {first:?}");
            }
        });
    }
}

fn open_menu(ui: &mut VisualTestContext) {
    let p = ui.debug_bounds("compose-command-input").unwrap().center();
    ui.simulate_mouse_move(p, None, Default::default());
    ui.simulate_mouse_down(p, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(p, MouseButton::Right, Default::default());
    frame(ui);
    assert!(ui.debug_bounds("compose-context-menu").is_some());
}

fn drag_off(ui: &mut VisualTestContext, id: &'static str) {
    let p = ui.debug_bounds(id).unwrap().center();
    let outside = point(px(3.), px(3.));
    ui.simulate_mouse_move(p, None, Default::default());
    ui.simulate_mouse_down(p, MouseButton::Left, Default::default());
    frame(ui);
    ui.simulate_mouse_move(outside, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(outside, MouseButton::Left, Default::default());
    frame(ui);
}

#[::core::prelude::v1::test]
fn compose_menu_drag_off_cancels_password_opt_in_and_draft_edit() {
    with_window(|ui, view, session, sink| {
        let peer = RecordingByteSink::new();
        ui.update(|w, cx| {
            let group = BroadcastBus::new();
            group.register("peer", peer.clone());
            group.set_scope(BroadcastScope::Workspace);
            session.update(cx, |s, cx| {
                s.attach_broadcast(group);
                s.compose.open = true;
                s.compose.draft = "draft".into();
                cx.notify();
            });
            w.render_frame(cx);
            let input = view.read(cx).compose_input.clone().unwrap();
            input.update(cx, |editor, cx| editor.set_selected_range(1..3, cx));
            input.read(cx).focus_handle(cx).focus(w, cx);
            w.render_frame(cx);
        });
        let allowed = |ui: &mut VisualTestContext| {
            ui.read(|cx| session.read(cx).compose.allow_broadcast_during_password)
        };
        let selected = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                let input = view.read(cx).compose_input.as_ref().unwrap().read(cx);
                assert!(input.focus_handle(cx).is_focused(w));
                input.selected_range()
            })
        };
        assert!(!allowed(ui));
        open_menu(ui);
        drag_off(ui, "compose-broadcast-passwords");
        assert!(
            !allowed(ui),
            "dragging off must not enable password broadcast"
        );
        assert!(ui.debug_bounds("compose-context-menu").is_some());
        drag_off(ui, "compose-edit-all");
        assert_eq!(selected(ui), 1..3);
        click_selector(ui, "compose-edit-all");
        assert_eq!(selected(ui), 0..5);
        assert!(ui.debug_bounds("compose-context-menu").is_none());
        open_menu(ui);
        click_selector(ui, "compose-broadcast-passwords");
        assert!(allowed(ui));
        assert!(ui.debug_bounds("compose-context-menu").is_none());
        assert!(sink.written_utf8().is_empty());
        assert!(peer.written_utf8().is_empty());
    });
}
