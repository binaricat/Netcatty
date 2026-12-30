use super::*;
use crate::chrome::remote_desktop_pane as pane;
use netcatty_transport::remote_desktop::ScalingMode;
use std::{net::TcpStream, sync::mpsc};

pub(super) fn advertise(socket: &mut TcpStream) {
    // One 32x16 screen with a nonzero server-assigned ID and flags.
    let mut packet = vec![0, 0, 0, 2, 0, 0, 0, 0, 0, 32, 0, 16];
    packet.extend_from_slice(&(-308i32).to_be_bytes());
    packet.extend_from_slice(&[
        1, 0, 0, 0, 0, 0, 0, 57, 0, 0, 0, 0, 0, 32, 0, 16, 0, 0, 0, 7,
    ]);
    // A resize invalidates the old framebuffer. Repaint in the same update.
    packet.extend_from_slice(&[0, 0, 0, 0, 0, 32, 0, 16, 0, 0, 0, 0]);
    packet.resize(packet.len() + 32 * 16 * 4, 0);
    socket.write_all(&packet).unwrap();
}

#[::core::prelude::v1::test]
fn vnc_display_requires_advertisement_and_preset_reaches_the_server() {
    let root = tempfile::tempdir().unwrap();
    let (release, ready) = mpsc::channel();
    let (send, received) = mpsc::channel();
    let endpoint = vnc_fixture(move |socket| {
        ready.recv_timeout(Duration::from_secs(20)).unwrap();
        advertise(socket);
        // Client may also send framebuffer requests and pointer moves.
        let mut bytes = Vec::new();
        let mut buf = [0; 256];
        while bytes.len() < 16384 {
            let n = socket.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
            while let Some(pos) = bytes.windows(24).position(|m| {
                m[..2] == [251, 0]
                    && m[6..16] == [1, 0, 0, 0, 0, 57, 0, 0, 0, 0]
                    && m[2..6] == m[16..20]
                    && m[20..] == [0, 0, 0, 7]
            }) {
                let packet = &bytes[pos..];
                let dims = (
                    u16::from_be_bytes([packet[2], packet[3]]),
                    u16::from_be_bytes([packet[4], packet[5]]),
                );
                if send.send(dims).is_err() || dims == (800, 600) {
                    return;
                }
                bytes.drain(..pos + 24);
            }
        }
    });
    let stop = save_vnc_endpoint(root.path(), endpoint);
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1150.), px(810.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    wait(&mut ui, "VNC frame", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .rdp_vnc_controller
                .snapshot(&id)
                .is_some_and(|s| s.render_image.is_some())
        })
    });
    click(&mut ui, "rd-display-mode");
    assert!(ui.debug_bounds("rd-dynamic-unsupported").is_some());
    assert!(ui.debug_bounds("rd-res-1280x720").is_none());
    let current = pane::get_live_settings(&id).unwrap().scaling_mode;
    click(&mut ui, "rd-scale-Dynamic Resize");
    assert_eq!(pane::get_live_settings(&id).unwrap().scaling_mode, current);
    assert!(ui.debug_bounds("rd-dynamic-unsupported").is_some());
    release.send(()).unwrap();
    wait(&mut ui, "server enabled client resize", |ui| {
        ui.debug_bounds("rd-res-1280x720").is_some()
    });
    assert!(ui.debug_bounds("rd-dynamic-unsupported").is_none());
    assert!(ui.debug_bounds("rd-hidpi-sw").is_none());
    assert!(ui.debug_bounds("rd-mm-Single").is_none());
    click(&mut ui, "rd-scale-Dynamic Resize");
    assert_eq!(
        pane::get_live_settings(&id).unwrap().scaling_mode,
        ScalingMode::DynamicResize
    );
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(249));
    ui.run_until_parked();
    assert!(received.try_recv().is_err());
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(1));
    wait(&mut ui, "dynamic SetDesktopSize after debounce", |_| {
        received.try_iter().any(|(w, h)| w >= 320 && h >= 240)
    });
    click(&mut ui, "rd-display-mode");
    click(&mut ui, "rd-res-1280x720");
    assert_eq!(
        pane::get_live_settings(&id).unwrap().scaling_mode,
        ScalingMode::Fit
    );
    wait(
        &mut ui,
        "1280x720 SetDesktopSize preserving ID and flags",
        |_| received.try_iter().any(|size| size == (1280, 720)),
    );
    click(&mut ui, "rd-display-mode");
    click(&mut ui, "rd-custom-width");
    let width_key = format!("rd.custom_w.{id}");
    let height_key = format!("rd.custom_h.{id}");
    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(owner, &width_key, cx), "1280");
        assert_eq!(UiInputRegistry::value(owner, &height_key, cx), "720");
        UiInputRegistry::set_value(&width_key, "12", w, cx);
        UiInputRegistry::set_value(&height_key, "9000", w, cx);
    });
    ui.simulate_keystrokes("enter");
    wait(
        &mut ui,
        "custom Enter clamps and sends width and height",
        |_| received.try_iter().any(|size| size == (320, 8192)),
    );
    assert!(ui.debug_bounds("rd-custom-width").is_some());
    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(owner, &width_key, cx), "200");
        assert_eq!(UiInputRegistry::value(owner, &height_key, cx), "8192");
    });
    // Reach both numeric inputs from the keyboard and apply the edited size.
    ui.update(|w, cx| {
        UiInputRegistry::set_value(&width_key, "1280", w, cx);
        UiInputRegistry::set_value(&height_key, "720", w, cx);
    });
    let check = |ui: &mut VisualTestContext, key: &str, expected: &str| {
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            assert!(
                UiInputRegistry::input(owner, key, cx)
                    .unwrap()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(w),
                "{key}"
            );
            assert_eq!(UiInputRegistry::value(owner, key, cx), expected, "{key}");
        });
    };
    let press = |ui: &mut VisualTestContext, keys: &str| {
        for key in keys.split_whitespace() {
            ui.update(|w, cx| w.press(key, cx));
            ui.run_until_parked();
        }
    };
    check(&mut ui, &width_key, "1280");
    press(&mut ui, "up");
    check(&mut ui, &width_key, "1281");
    press(&mut ui, "tab");
    check(&mut ui, &height_key, "720");
    press(&mut ui, "down");
    check(&mut ui, &height_key, "719");
    press(&mut ui, "tab space");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-custom-width").is_none());
    wait(&mut ui, "keyboard Apply sends adjusted dimensions", |_| {
        received.try_iter().any(|size| size == (1281, 719))
    });
    assert!(ui.debug_bounds("rd-custom-width").is_none());
    press(&mut ui, "space");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "rd-custom-width");
    ui.update(|w, cx| UiInputRegistry::set_value(&width_key, "", w, cx));
    press(&mut ui, "enter");
    assert!(ui.debug_bounds("rd-custom-width").is_some());
    press(&mut ui, "tab tab space");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-custom-width").is_none());
    // A final valid submission keeps the fixture reading until after the empty
    // draft. A spurious resize from Enter or Apply would arrive first.
    press(&mut ui, "space");
    click(&mut ui, "rd-custom-width");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(&width_key, "800", w, cx);
        UiInputRegistry::set_value(&height_key, "600", w, cx);
    });
    press(&mut ui, "enter");
    wait(&mut ui, "only the valid draft requests a resize", |_| {
        if let Ok(size) = received.try_recv() {
            assert_eq!(size, (800, 600));
            return true;
        }
        false
    });
    let _ = stop.send(());
}
