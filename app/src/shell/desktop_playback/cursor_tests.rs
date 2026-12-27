use super::*;
use crate::shell::ui_test_support::offline_window;
use std::sync::{Arc, mpsc};

#[::core::prelude::v1::test]
fn vnc_cursor_switch_uses_latest_shape_without_changing_desktop_pixels() {
    let root = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let endpoint = vnc_fixture(move |socket| {
        for hot in [1, 0] {
            if hot == 0 {
                rx.recv_timeout(Duration::from_secs(20)).unwrap();
            }
            let mut packet = vec![0, 0, 0, 1, 0, hot, 0, 0, 0, 2, 0, 1];
            packet.extend_from_slice(&(-239i32).to_be_bytes());
            packet.extend_from_slice(&[255, 0, 0, 0, 0, 255, 0, 0, 128]);
            socket.write_all(&packet).unwrap();
        }
    });
    let stop = save_vnc_endpoint(root.path(), endpoint);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    let snapshot =
        |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).rdp_vnc_controller.snapshot(&id));
    wait(&mut ui, "VNC cursor", |ui| {
        ui.debug_bounds("rd-vnc-cursor").is_some()
    });
    let first = snapshot(&mut ui).unwrap();
    let cursor = first.cursor.unwrap();
    assert_eq!(cursor.hotspot_x, 1);
    assert_eq!(
        cursor.image.as_ref().unwrap().as_bytes(0).unwrap(),
        &[0, 0, 255, 255, 0, 255, 0, 0]
    );
    let center = ui.debug_bounds("rd-vnc-cursor").unwrap().center();
    ui.simulate_mouse_move(center, None, Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    let toggle = |ui: &mut VisualTestContext| {
        click(ui, "rd-options-btn");
        click(ui, "rd-ov-cursor");
        click(ui, "rd-options-btn");
        assert!(ui.debug_bounds("rd-ov-cursor").is_none());
    };
    toggle(&mut ui);
    assert!(ui.debug_bounds("rd-vnc-cursor").is_none());
    tx.send(()).unwrap();
    wait(&mut ui, "VNC cursor cached while disabled", |ui| {
        snapshot(ui)
            .unwrap()
            .cursor
            .is_some_and(|c| c.hotspot_x == 0)
    });
    assert!(ui.debug_bounds("rd-vnc-cursor").is_none());
    toggle(&mut ui);
    wait(&mut ui, "VNC cursor restored", |ui| {
        ui.debug_bounds("rd-vnc-cursor").is_some()
    });
    let last = snapshot(&mut ui).unwrap();
    assert!(Arc::ptr_eq(
        &first.render_image.unwrap(),
        &last.render_image.unwrap()
    ));
    let _ = stop.send(());
}
