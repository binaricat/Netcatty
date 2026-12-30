use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as SavedProtocol};
use std::io::Read;

#[::core::prelude::v1::test]
fn desktop_popup_cancelled_credentials_reenter_and_close_only_the_copy() {
    exercise_copy(true, Close::Button);
}

#[::core::prelude::v1::test]
fn desktop_popup_cancel_pending_vnc_closes_its_socket_and_preserves_source() {
    exercise_copy(false, Close::Button);
}

#[::core::prelude::v1::test]
fn desktop_popup_native_close_and_reopen_does_not_reuse_rdp_credentials() {
    exercise_copy(true, Close::Native);
}

#[::core::prelude::v1::test]
fn desktop_popup_direct_destroy_releases_pending_vnc_socket() {
    exercise_copy(false, Close::Destroy);
}

#[derive(PartialEq)]
enum Close {
    Button,
    Native,
    Destroy,
}

fn exercise_copy(rdp: bool, close: Close) {
    let root = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: "popup-target".into(),
            label: "Popup".into(),
            hostname: "127.0.0.1".into(),
            port: Some(listener.local_addr().unwrap().port()),
            protocol: Some(SavedProtocol::BuiltIn(if rdp {
                BuiltInHostProtocol::Rdp
            } else {
                BuiltInHostProtocol::Vnc
            })),
            ..Default::default()
        })
        .unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-popup-target");
    let mut source_socket = None;
    if !rdp {
        wait(&mut ui, "source awaiting VNC greeting", |_| {
            source_socket = listener.accept().ok();
            source_socket.is_some()
        });
    }
    if !rdp {
        assert!(ui.debug_bounds("remote-desktop-ask-ai-btn").is_some());
        if close == Close::Destroy {
            ui.simulate_resize(size(px(496.), px(360.)));
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("rd-pop-out").is_none());
            click(&mut ui, "rd-overflow-btn");
            let pos = ui.debug_bounds("rd-ov-clipboard").unwrap().center();
            ui.simulate_event(gpui_kit::ScrollEvent {
                position: pos,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-900.))),
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("rd-ov-pop-out").unwrap().bottom() <= px(360.));
            click(&mut ui, "rd-ov-pop-out");
            assert!(ui.debug_bounds("rd-ov-pop-out").is_none());
        } else {
            click(&mut ui, "rd-pop-out");
        }
    }
    let (handle, original, copy) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let source = s.active_work_tab().unwrap().clone();
            if rdp {
                s.copy_desktop_tab(source.clone(), TerminalCopyAction::NewWindow, w, cx);
            }
            assert_eq!(s.terminal_popups.all_handles().len(), 1);
            let handle = s.terminal_popups.all_handles()[0];
            let copy = s
                .desktop_targets
                .keys()
                .find(|k| **k != source.id)
                .unwrap()
                .clone();
            (handle, source.id, copy)
        })
    });
    let mut popup = VisualTestContext::from_window(handle, &app);
    popup.update(|w, cx| w.render_frame(cx));
    for key in [
        "rd-pop-out",
        "remote-desktop-ask-ai-btn",
        "remote-desktop-ask-ai-menu",
    ] {
        assert!(
            popup.debug_bounds(key).is_none(),
            "{key} should be main-window only"
        );
    }
    let mut peer = None;
    if rdp {
        click(&mut popup, "rd-auth-cancel");
        assert!(
            popup.debug_bounds("rd-disc-auth-btn").is_some(),
            "cancelling before dialing should reveal the disconnected card"
        );
        click(&mut popup, "rd-disc-auth-btn");
        popup.simulate_input("operator");
        click(&mut popup, "rd-auth-password-label");
        popup.simulate_input("temporary");
        click(&mut popup, "rd-auth-submit");
    }
    wait(&mut popup, "popup awaiting handshake", |_| {
        peer = listener.accept().ok();
        peer.is_some()
    });
    if close != Close::Button {
        if close == Close::Native {
            // GPUI's test platform invokes the should-close handler only.
            assert!(popup.simulate_close());
        }
        popup.update(|w, _| w.remove_window());
    } else if rdp {
        drop(peer.take());
        wait(&mut popup, "disconnected popup", |ui| {
            ui.debug_bounds("rd-disc-close-btn").is_some()
        });
        click(&mut popup, "rd-disc-close-btn");
    } else {
        click(&mut popup, "rd-conn-cancel-btn");
    }
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(
            s.terminal_popups.is_empty(),
            "closed popup still registered"
        );
        assert!(!s.desktop_targets.contains_key(&copy));
        assert!(s.rdp_vnc_controller.snapshot(&copy).is_none());
        assert!(crate::chrome::remote_desktop_pane::peek_runtime_credentials(&copy).is_none());
        assert_eq!(s.active_tab_id, original);
        assert!(s.desktop_targets.contains_key(&original));
    });
    if let Some((mut socket, _)) = peer {
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        // RDP sends a connection request before waiting for the server.
        // VNC waits for the RFB greeting without sending any bytes.
        let mut request = Vec::new();
        socket.read_to_end(&mut request).unwrap();
        if !rdp {
            assert!(request.is_empty());
        }
    }
    if rdp {
        assert!(ui.debug_bounds("rd-auth-submit").is_some());
    }
    if close == Close::Native {
        let second = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let source = s.active_work_tab().unwrap().clone();
                s.copy_desktop_tab(source, TerminalCopyAction::NewWindow, w, cx);
                let next = s.terminal_popups.all_handles()[0];
                assert_ne!(next.window_id(), handle.window_id());
                assert!(!s.desktop_targets.contains_key(&copy));
                assert_eq!(s.desktop_targets.len(), 2);
                next
            })
        });
        let mut reopened = VisualTestContext::from_window(second, &app);
        reopened.update(|w, cx| w.render_frame(cx));
        assert!(reopened.debug_bounds("rd-auth-submit").is_some());
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(reopened.simulate_close());
        reopened.update(|w, _| w.remove_window());
        ui.run_until_parked();
        ui.read(|cx| {
            let s = shell.read(cx);
            assert!(s.terminal_popups.is_empty());
            assert_eq!(s.desktop_targets.len(), 1);
            assert!(s.desktop_targets.contains_key(&original));
        });
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&original, cx)));
    drop(source_socket);
}
