use super::desktop_playback::tests::vnc;
use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::remote_desktop_pane::{
    keyboard_grab_active, remote_key_held, remote_pane_has_focus, resolve_keystroke_wire_code,
    toolbar_popover_open,
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Keystroke, KeyDownEvent, KeyUpEvent};
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as SavedProtocol};
use std::time::{Duration, Instant};

struct BlankWindow;

impl Render for BlankWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn settle_until(
    ui: &mut VisualTestContext,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if done(ui) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {label}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn connected_vnc(
    root: &std::path::Path,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext, String, std::sync::mpsc::Sender<()>) {
    connected_vnc_at(root, vnc())
}

fn connected_vnc_at(
    root: &std::path::Path,
    (port, stop): (u16, std::sync::mpsc::Sender<()>),
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext, String, std::sync::mpsc::Sender<()>) {
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.hosts = vec![Host {
        id: "grab-screen".into(),
        label: "Grab screen".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
        ..Default::default()
    }];
    vault.replace_payload(data).unwrap();
    let (app, shell, mut ui) = window(root);
    ui.update(|_, cx| super::bind_global_keybindings(cx));
    click(&mut ui, "vault-host-card-grab-screen");
    settle_until(&mut ui, "VNC session connects", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.rdp_vnc_controller
                .snapshot(&s.active_tab_id)
                .is_some_and(|p| p.status == SessionStatus::Connected && p.render_image.is_some())
        })
    });
    let sid = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    (app, shell, ui, sid, stop)
}

#[::core::prelude::v1::test]
fn keyboard_grab_suppresses_host_shortcuts_and_releases_on_blur_and_tab_switch() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui, sid, _stop) = connected_vnc(root.path());
    let grab = |ui: &mut VisualTestContext| ui.update(|_, cx| keyboard_grab_active(&sid, cx));
    let tab_count = |ui: &mut VisualTestContext| ui.update(|_, cx| shell.read(cx).tabs.len());
    let new_tab = if cfg!(target_os = "macos") { "cmd-t" } else { "ctrl-t" };

    click(&mut ui, "remote-desktop-canvas-area");
    settle_until(&mut ui, "remote canvas holds keyboard focus", |ui| {
        ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx))
    });
    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "keyboard grab turns on", |ui| grab(ui));
    settle_until(&mut ui, "remote canvas still holds keyboard focus", |ui| {
        ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx))
    });

    let before = tab_count(&mut ui);
    let active = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-1" } else { "ctrl-1" });
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), active);
    ui.simulate_keystrokes(new_tab);
    ui.run_until_parked();
    assert_eq!(tab_count(&mut ui), before, "{new_tab} opened a host tab while the grab held the keyboard");
    assert!(grab(&mut ui), "a suppressed host shortcut must leave the grab on");

    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "toggle releases the grab", |ui| !grab(ui));
    assert!(ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx)), "focus left the remote canvas after toggling off");

    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "grab re-arms before window blur", |ui| grab(ui));

    let other = ui.cx.open_window(size(px(320.), px(240.)), |_, _| BlankWindow);
    other.update(&mut ui.cx, |_, w, _| w.activate_window()).unwrap();
    settle_until(&mut ui, "window blur releases the grab", |ui| !grab(ui));
    assert!(!ui.update(|w, _| w.is_window_active()));

    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    settle_until(&mut ui, "shell window active again", |ui| ui.update(|w, _| w.is_window_active()));
    settle_until(&mut ui, "focus restores the suspended grab", |ui| grab(ui));
    ui.simulate_keystrokes(new_tab);
    ui.run_until_parked();
    assert_eq!(tab_count(&mut ui), before, "restored grab must suppress host shortcuts");

    other.update(&mut ui.cx, |_, w, _| w.activate_window()).unwrap();
    settle_until(&mut ui, "suspend before hiding", |ui| !grab(ui));
    ui.simulate_visibility_change(gpui_kit::WindowVisibility::Hidden);
    ui.run_until_parked();
    ui.update(|w, _| w.activate_window());
    ui.simulate_visibility_change(gpui_kit::WindowVisibility::Visible);
    ui.run_until_parked();
    assert!(!grab(&mut ui), "hiding cancels a suspended grab");
    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "grab re-arms before tab switch", |ui| grab(ui));

    ui.update(|_, cx| shell.update(cx, |s, _| s.set_active_tab_id(VAULT_TAB_ID.to_owned())));
    settle_until(&mut ui, "leaving the remote tab releases the grab", |ui| !grab(ui));
    ui.update(|_, cx| shell.update(cx, |s, _| s.set_active_tab_id(sid.clone())));
    settle_until(&mut ui, "returning to the remote tab keeps the grab released", |ui| !grab(ui));
}

#[::core::prelude::v1::test]
fn keyboard_grab_forwards_escape_to_the_remote_and_skips_shell_overlay_dismissal() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui, sid, _stop) = connected_vnc(root.path());
    let grab = |ui: &mut VisualTestContext| ui.update(|_, cx| keyboard_grab_active(&sid, cx));
    let shell_escape_bound = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let Some(focus) = w.focused(cx) else { return false };
            !w.bindings_for_action_in(&DismissOverlayAction, &focus).is_empty()
        })
    };
    let escape = resolve_keystroke_wire_code(crate::model::HostProtocol::Vnc, "escape", None, false, false, false, false)
        .expect("escape has a VNC keysym");
    let press_escape = |ui: &mut VisualTestContext| {
        ui.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("escape").unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
    };
    let release_escape = |ui: &mut VisualTestContext| {
        ui.simulate_event(KeyUpEvent { keystroke: Keystroke::parse("escape").unwrap() });
    };

    click(&mut ui, "remote-desktop-canvas-area");
    settle_until(&mut ui, "remote canvas holds keyboard focus", |ui| {
        ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx))
    });
    assert!(!shell_escape_bound(&mut ui), "Escape stays with the focused remote canvas while no grab is active");
    press_escape(&mut ui);
    ui.run_until_parked();
    assert!(ui.update(|_, cx| remote_key_held(&sid, escape, cx)), "Escape reaches the remote canvas without grab, as in Electron");
    release_escape(&mut ui);
    settle_until(&mut ui, "Escape release clears the local-mode remote key", |ui| {
        ui.update(|_, cx| !remote_key_held(&sid, escape, cx))
    });

    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "keyboard grab turns on", |ui| grab(ui));
    assert!(!shell_escape_bound(&mut ui), "Escape must not dismiss shell overlays while the grab holds the keyboard");

    click(&mut ui, "rd-send-keys");
    settle_until(&mut ui, "send-keys popover opens", |ui| {
        ui.update(|_, cx| toolbar_popover_open(&sid, cx))
    });
    click(&mut ui, "remote-desktop-canvas-area");
    settle_until(&mut ui, "canvas regains focus", |ui| {
        ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx))
    });
    press_escape(&mut ui);
    ui.run_until_parked();
    assert!(ui.update(|_, cx| remote_key_held(&sid, escape, cx)), "Escape must reach the remote while the grab holds the keyboard");
    release_escape(&mut ui);
    settle_until(&mut ui, "Escape release clears the remote key", |ui| {
        ui.update(|_, cx| !remote_key_held(&sid, escape, cx))
    });
    settle_until(&mut ui, "Escape closes the pane popover as Radix does in Electron", |ui| {
        ui.update(|_, cx| !toolbar_popover_open(&sid, cx))
    });

    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "grab released", |ui| !grab(ui));
    assert!(!shell_escape_bound(&mut ui), "Escape stays with the focused remote canvas once the grab is released");
    click(&mut ui, "rd-send-keys");
    settle_until(&mut ui, "send-keys popover reopens without grab", |ui| {
        ui.update(|_, cx| toolbar_popover_open(&sid, cx))
    });
    click(&mut ui, "remote-desktop-canvas-area");
    settle_until(&mut ui, "canvas regains focus without grab", |ui| {
        ui.update(|w, cx| remote_pane_has_focus(&sid, w, cx))
    });
    press_escape(&mut ui);
    ui.run_until_parked();
    release_escape(&mut ui);
    settle_until(&mut ui, "Escape closes the popover without grab", |ui| {
        ui.update(|_, cx| !toolbar_popover_open(&sid, cx))
    });
}

#[::core::prelude::v1::test]
fn keyboard_grab_preserves_bounds_and_fullscreen_top_edge_reveal() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui, sid, _stop) = connected_vnc(root.path());
    ui.update(|w, _| w.activate_window());
    settle_until(&mut ui, "fullscreen window active", |ui| ui.update(|w, _| w.is_window_active()));
    let tick = |ui: &mut VisualTestContext, n| {
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_millis(n));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let pointer = |ui: &mut VisualTestContext, y| {
        ui.simulate_mouse_move(point(px(150.), px(y)), None, Default::default());
    };
    let bounds = |ui: &mut VisualTestContext| {
        (ui.debug_bounds("remote-desktop-pane").unwrap(),
         ui.debug_bounds("remote-desktop-canvas-area").unwrap())
    };
    let windowed = bounds(&mut ui);
    for active in [true, false, true] {
        click(&mut ui, "rd-keys-grab");
        assert_eq!(ui.read(|cx| keyboard_grab_active(&sid, cx)), active);
        assert_eq!(bounds(&mut ui), windowed);
    }

    click(&mut ui, "rd-fullscreen-btn");
    tick(&mut ui, 1);
    assert!(ui.update(|w, _| w.is_fullscreen()));
    assert!(ui.read(|cx| keyboard_grab_active(&sid, cx)));
    let fullscreen = bounds(&mut ui);
    assert_eq!(fullscreen.1.origin.y, px(0.));
    for y in [0., 1.] {
        pointer(&mut ui, y);
        tick(&mut ui, 319);
        assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
        tick(&mut ui, 1);
        assert!(ui.debug_bounds("rd-fullscreen-pin").is_some());
        assert_eq!(bounds(&mut ui), fullscreen);
        pointer(&mut ui, 150.);
        tick(&mut ui, 180);
        assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    }

    pointer(&mut ui, 3.);
    tick(&mut ui, 160);
    pointer(&mut ui, 0.);
    tick(&mut ui, 159);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    tick(&mut ui, 1);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_some());
    assert!(ui.read(|cx| keyboard_grab_active(&sid, cx)));
    for active in [false, true] {
        click(&mut ui, "rd-keys-grab");
        assert_eq!(ui.read(|cx| keyboard_grab_active(&sid, cx)), active);
        assert_eq!(bounds(&mut ui), fullscreen);
    }
}

#[::core::prelude::v1::test]
fn fullscreen_reveal_does_not_resize_canvas_or_steal_drags() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui, sid, _stop) = connected_vnc(root.path());
    ui.update(|w,_|w.activate_window());
    settle_until(&mut ui,"fullscreen window active",|ui|ui.update(|w,_|w.is_window_active()));
    let tick=|ui:&mut VisualTestContext,n|{
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(Duration::from_millis(n));
        ui.run_until_parked();
        ui.update(|w,cx|w.render_frame(cx));
    };
    let pointer=|ui:&mut VisualTestContext,y,button|{
        ui.simulate_mouse_move(gpui_kit::point(px(150.),px(y)),button,Default::default());
    };
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    assert!(ui.update(|w,_|w.is_fullscreen()));
    let before=ui.debug_bounds("remote-desktop-canvas-area").unwrap();
    assert!(ui.update(|w,_|w.is_window_active()));
    assert_eq!(before.origin.y,px(0.));
    pointer(&mut ui,2.,Some(gpui_kit::MouseButton::Left));
    tick(&mut ui,400);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    pointer(&mut ui,2.,None);
    tick(&mut ui,319);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    tick(&mut ui,1);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_some());
    assert_eq!(ui.debug_bounds("remote-desktop-canvas-area").unwrap(),before);
    pointer(&mut ui,150.,None);
    tick(&mut ui,180);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    pointer(&mut ui,2.,None);
    tick(&mut ui,320);
    click(&mut ui,"rd-fullscreen-pin");
    pointer(&mut ui,150.,None);
    tick(&mut ui,250);
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    assert!(!ui.update(|w,_|w.is_fullscreen()));
    ui.update(|w,_|w.toggle_fullscreen());
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    assert!(ui.update(|w,_|w.is_fullscreen()));
    ui.update(|w,_|w.toggle_fullscreen());
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    assert!(ui.update(|w,_|w.is_fullscreen()));
    ui.update(|w,_|w.toggle_fullscreen());
    tick(&mut ui,1);
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
    click(&mut ui,"rd-options-btn");
    assert!(ui.debug_bounds("rd-options-system").is_some());
    click(&mut ui,"rd-options-btn");
    click(&mut ui,"rd-fullscreen-btn");
    tick(&mut ui,1);
    ui.update(|_,cx|shell.update(cx,|s,_|s.set_active_tab_id(VAULT_TAB_ID.to_owned())));
    tick(&mut ui,1);
    assert!(!ui.update(|w,_|w.is_fullscreen()));
    ui.update(|_,cx|shell.update(cx,|s,_|s.set_active_tab_id(sid.clone())));
    tick(&mut ui,1);
    assert!(ui.debug_bounds("rd-fullscreen-btn").is_some());
    assert!(ui.debug_bounds("rd-fullscreen-pin").is_none());
}

#[::core::prelude::v1::test]
fn desktop_overflow_short_viewport_scrolls_wraps_and_restores_trigger() {
    use crate::chrome::remote_desktop_pane::get_live_settings;
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui, sid, _stop) = connected_vnc(root.path());
    ui.simulate_resize(size(px(496.), px(360.)));
    ui.update(|w, cx| w.render_frame(cx));
    let press = |ui: &mut VisualTestContext, stroke: &str| {
        ui.update(|w, cx| w.press(stroke, cx));
        ui.run_until_parked();
        ui.update(|w, cx| { w.render_frame(cx); w.render_frame(cx); });
    };
    let visible = |ui: &mut VisualTestContext, id: &'static str| {
        let r = ui.debug_bounds(id).unwrap();
        let trigger = ui.debug_bounds("rd-overflow-btn").unwrap();
        assert!(r.top() >= trigger.bottom() && r.bottom() <= px(360.), "{id}: {r:?}");
    };
    click(&mut ui, "rd-overflow-btn");
    visible(&mut ui, "rd-ov-clipboard");
    let pane = ui.debug_bounds("rd-overflow-scroll").unwrap();
    assert!(pane.bottom() <= px(360.), "{pane:?}");
    click(&mut ui, "rd-ov-clipboard");
    press(&mut ui, "shift-tab");
    press(&mut ui, "shift-tab");
    visible(&mut ui, "rd-ov-system");
    let last = ui.update(|w, cx| w.focused(cx).unwrap());
    press(&mut ui, "tab");
    visible(&mut ui, "rd-ov-grab");
    ui.update(|w, cx| assert_ne!(w.focused(cx).unwrap(), last));
    let high_index = if cfg!(target_os = "macos") { 6 } else { 5 };
    for _ in 0..high_index { press(&mut ui, "tab"); }
    visible(&mut ui, "rd-qual-High");
    press(&mut ui, "space");
    assert_eq!(get_live_settings(&sid).unwrap().quality.label(), "High");
    press(&mut ui, "escape");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    press(&mut ui, "enter");
    visible(&mut ui, "rd-ov-grab");
    let pos = ui.debug_bounds("rd-ov-clipboard").unwrap().center();
    ui.simulate_event(gpui_kit::ScrollEvent {
        position: pos,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-900.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    visible(&mut ui, "rd-ov-system");
    visible(&mut ui, "rd-ov-pop-out");
    ui.simulate_resize(size(px(980.), px(680.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-overflow-btn").is_none());
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    ui.simulate_resize(size(px(496.), px(360.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-ov-clipboard").is_none());
}

#[::core::prelude::v1::test]
fn desktop_special_keys_restore_trigger_and_wrap_to_last_tty() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui, sid, _stop) = connected_vnc(root.path());
    ui.simulate_resize(size(px(496.), px(320.)));
    ui.update(|w, cx| w.render_frame(cx));
    let press = |ui: &mut VisualTestContext, stroke: &str| {
        ui.update(|w, cx| w.press(stroke, cx));
        ui.run_until_parked();
        ui.update(|w, cx| { w.render_frame(cx); w.render_frame(cx); });
    };
    click(&mut ui, "rd-send-keys");
    press(&mut ui, "escape");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    press(&mut ui, "space");
    let panel = ui.debug_bounds("rd-toolbar-scroll").unwrap();
    assert!(ui.debug_bounds("rd-tty-f7").unwrap().bottom() > panel.bottom());
    press(&mut ui, "shift-tab");
    let last = ui.debug_bounds("rd-tty-f7").unwrap();
    assert!(last.top() >= panel.top() && last.bottom() <= panel.bottom(), "{last:?}");
    press(&mut ui, "enter");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    press(&mut ui, "space");
    assert!(ui.read(|cx| toolbar_popover_open(&sid, cx)));
    press(&mut ui, "escape");
    click(&mut ui, "rd-send-keys");
    press(&mut ui, "tab");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    press(&mut ui, "space");
    assert!(ui.debug_bounds("rd-scale-Fit to Pane").is_some());
    // This VNC server did not advertise SetDesktopSize. Dynamic is disabled,
    // so the first focusable mode is Fit, preceded by Stretch on reverse Tab.
    assert!(ui.debug_bounds("rd-dynamic-unsupported").is_some());
    press(&mut ui, "shift-tab");
    press(&mut ui, "enter");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    assert_eq!(
        crate::chrome::remote_desktop_pane::get_live_settings(&sid).unwrap().scaling_mode,
        netcatty_transport::remote_desktop::ScalingMode::Stretch,
    );
    press(&mut ui, "space");
    assert!(ui.debug_bounds("rd-scale-Fit to Pane").is_some());
    press(&mut ui, "enter");
    assert_eq!(
        crate::chrome::remote_desktop_pane::get_live_settings(&sid).unwrap().scaling_mode,
        netcatty_transport::remote_desktop::ScalingMode::Fit,
    );
}

#[::core::prelude::v1::test]
fn desktop_short_window_scrolls_to_last_vnc_tty_without_clipping_the_trigger() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui, sid, _stop) = connected_vnc(root.path());
    ui.simulate_resize(size(px(496.), px(320.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "rd-send-keys");
    let panel = ui.debug_bounds("rd-toolbar-scroll").unwrap();
    assert!(panel.top() >= ui.debug_bounds("rd-send-keys").unwrap().bottom());
    assert!(panel.bottom() <= px(320.));
    let first = ui.debug_bounds("rd-tty-f7").unwrap();
    assert!(first.bottom() > panel.bottom());
    ui.simulate_event(gpui_kit::ScrollEvent {
        position: panel.center(),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-900.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let last = ui.debug_bounds("rd-tty-f7").unwrap();
    assert!(last.top() >= panel.top() && last.bottom() <= panel.bottom(), "{last:?}");
    click(&mut ui, "rd-tty-f7");
    assert!(!ui.read(|cx| toolbar_popover_open(&sid, cx)));
    click(&mut ui, "rd-send-keys");
    assert_eq!(ui.debug_bounds("rd-tty-f7").unwrap(), first);
}

#[::core::prelude::v1::test]
fn keyboard_grab_blur_releases_remote_drag_and_key_in_wire_order() {
    use std::io::Read;
    let root = tempfile::tempdir().unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    let server = super::desktop_playback::tests::vnc_fixture(move |socket| {
        let mut messages = Vec::new();
        let mut dragging = false;
        loop {
            let mut kind = [0; 1];
            if socket.read_exact(&mut kind).is_err() { break; }
            match kind[0] {
                3 => socket.read_exact(&mut [0; 9]).unwrap(),
                4 => {
                    let mut event = [0; 7];
                    socket.read_exact(&mut event).unwrap();
                    messages.push((4, event[0], event[3..].to_vec()));
                }
                5 => {
                    let mut event = [0; 5];
                    socket.read_exact(&mut event).unwrap();
                    if event[0] == 1 { dragging = true; }
                    if dragging {
                        messages.push((5, event[0], event[1..].to_vec()));
                        if event[0] == 0 { break; }
                    }
                }
                6 => {
                    let mut header = [0; 7];
                    socket.read_exact(&mut header).unwrap();
                    let len = u32::from_be_bytes(header[3..].try_into().unwrap());
                    assert!(len < 1_048_576);
                    socket.read_exact(&mut vec![0; len as usize]).unwrap();
                }
                _ => break,
            }
        }
        let _ = send.send(messages);
    });
    let (_app, shell, mut ui, sid, _stop) = connected_vnc_at(root.path(), server);
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "rd-keys-grab");
    settle_until(&mut ui, "keyboard grab active", |ui| ui.read(|cx| keyboard_grab_active(&sid, cx)));
    let center = ui.debug_bounds("remote-desktop-canvas-area").unwrap().center();
    ui.simulate_mouse_down(center, MouseButton::Left, Default::default());
    // Shift can be released before the letter. A second key-up without a
    // matching press must not send a spurious lowercase release to VNC.
    let mut upper = Keystroke::parse("shift-a").unwrap();
    upper.key_char = Some("A".into());
    ui.simulate_event(KeyDownEvent {
        keystroke: upper,
        is_held: false,
        prefer_character_input: false,
    });
    for _ in 0..2 {
        ui.simulate_event(KeyUpEvent { keystroke: Keystroke::parse("a").unwrap() });
    }
    ui.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse("escape").unwrap(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.run_until_parked();
    let other = ui.cx.open_window(size(px(320.), px(240.)), |_, _| BlankWindow);
    other.update(&mut ui.cx, |_, w, _| w.activate_window()).unwrap();
    settle_until(&mut ui, "window blurred", |ui| !ui.read(|cx| keyboard_grab_active(&sid, cx)));
    let events = recv.recv_timeout(Duration::from_secs(4)).unwrap();
    assert_eq!(events.iter().map(|e| (e.0, e.1)).collect::<Vec<_>>(),
        [(5, 1), (4, 1), (4, 0), (4, 1), (4, 0), (5, 0)], "{events:?}");
    assert_eq!(events[0].2, events[5].2);
    assert_eq!(events[1].2, u32::from(b'A').to_be_bytes());
    assert_eq!(events[1].2, events[2].2);
    assert_eq!(events[3].2, events[4].2);
    // A hidden tab must forget the suspended grab even if the user returns before activation.
    for id in [VAULT_TAB_ID, &sid] {
        ui.update(|w, cx| {
            shell.update(cx, |s, _| s.set_active_tab_id(id.to_owned()));
            w.render_frame(cx);
        });
    }
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    assert!(!ui.read(|cx| keyboard_grab_active(&sid, cx)));
}
