use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as SavedProtocol};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

pub(in crate::shell) fn vnc() -> (u16, std::sync::mpsc::Sender<()>) {
    vnc_fixture(|_| {})
}

pub(in crate::shell) fn vnc_fixture(after_frame: impl FnOnce(&mut std::net::TcpStream) + Send + 'static)
    -> (u16, std::sync::mpsc::Sender<()>)
{
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        socket.write_all(b"RFB 003.008\n").unwrap();
        let mut greeting = [0; 12];
        socket.read_exact(&mut greeting).unwrap();
        socket.write_all(&[1, 1]).unwrap();
        let mut choice = [0];
        socket.read_exact(&mut choice).unwrap();
        assert_eq!(choice, [1]);
        socket.write_all(&[0; 4]).unwrap();
        socket.read_exact(&mut choice).unwrap();
        let mut init = [0; 24];
        init[1] = 32;
        init[3] = 16;
        init[4..8].copy_from_slice(&[32, 24, 0, 1]);
        socket.write_all(&init).unwrap();
        let mut config = [0; 20];
        socket.read_exact(&mut config).unwrap();
        let mut encodings = [0; 4];
        socket.read_exact(&mut encodings).unwrap();
        let formats = u16::from_be_bytes([encodings[2], encodings[3]]) as usize;
        socket.read_exact(&mut vec![0u8; formats * 4]).unwrap();
        socket.read_exact(&mut [0u8; 10]).unwrap();
        let mut frame = vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 32, 0, 16, 0, 0, 0, 0];
        for _ in 0..(32 * 16) {
            frame.extend_from_slice(&[240, 24, 12, 255]);
        }
        socket.write_all(&frame).unwrap();
        after_frame(&mut socket);
        let _ = done.recv_timeout(Duration::from_secs(70));
    });
    (port, stop)
}
fn save_vnc_fixture(root: &std::path::Path) -> std::sync::mpsc::Sender<()> {
    save_vnc_endpoint(root, vnc())
}
fn save_vnc_endpoint(root:&std::path::Path, (port,stop):(u16,std::sync::mpsc::Sender<()>))->std::sync::mpsc::Sender<()> {
    let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    let mut data = vault.payload().clone();
    data.hosts = vec![Host {
        id: "desktop-fixture".into(),
        label: "Lab Display".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
        ..Default::default()
    }];
    vault.replace_payload(data).unwrap();
    stop
}

fn wait(
    ui: &mut VisualTestContext,
    message: &str,
    mut check: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if check(ui) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{message}");
        std::thread::sleep(Duration::from_millis(15));
    }
}
fn dynamic(ui: &mut VisualTestContext, id: String) {
    click(ui, Box::leak(id.into_boxed_str()));
}

#[::core::prelude::v1::test]
fn desktop_scaling_and_empty_rdp_auth_stay_in_the_selected_tab() {
    use crate::chrome::remote_desktop_pane as pane;
    use netcatty_transport::remote_desktop::ScalingMode;
    let root = tempfile::tempdir().unwrap();
    let stop = save_vnc_endpoint(root.path(),vnc_fixture(resize::advertise));
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true).unwrap().upsert_host(Host {
        id: "empty-rdp".into(), label: "RDP Lab".into(), hostname: "127.0.0.1".into(),
        port: Some(listener.local_addr().unwrap().port()),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
        ..Default::default()
    }).unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    let vnc = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    wait(&mut ui, "VNC frame", |ui| ui.read(|cx| shell.read(cx).rdp_vnc_controller
        .snapshot(&vnc).is_some_and(|p| p.render_image.is_some())));
    let live = ui.read(|cx| shell.read(cx).rdp_vnc_controller.clone());
    crate::shell::ai_context::exercise_desktop_audit(&live, &vnc);
    let rows = pane::list_remote_desktop_audit_entries(Some(&vnc));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].chat_session_id.as_deref(), Some("audit-chat"));
    assert_eq!(rows[0].completed_actions, 1);
    assert_eq!(pane::filter_audit_entries(&rows, pane::AuditOutcomeFilter::Preempted, "écran").len(), 1);
    click(&mut ui, "remote-desktop-ask-ai-menu");
    click(&mut ui, "rd-ai-audit-log");
    click(&mut ui, "rd-audit-flt-issues");
    assert!(ui.debug_bounds("rd-audit-empty").is_some());
    click(&mut ui, "rd-audit-flt-preempted");
    assert!(ui.debug_bounds("rd-audit-empty").is_none());
    // Copy and clear follow the session scope even when its only row is filtered out.
    click(&mut ui, "rd-audit-flt-ok");
    assert!(ui.debug_bounds("rd-audit-empty").is_some());
    click(&mut ui, "rd-audit-copy-json");
    let copied = ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())).unwrap();
    let export: serde_json::Value = serde_json::from_str(&copied).unwrap();
    assert_eq!(export["version"], 1);
    assert_eq!(export["sessionId"], vnc);
    assert_eq!(export["entries"][0]["completedActions"], 1);
    assert_eq!(export["entries"][0]["actions"][1]["type"], "wait");
    chrono::DateTime::parse_from_rfc3339(export["exportedAt"].as_str().unwrap()).unwrap();
    click(&mut ui, "rd-audit-clear");
    assert!(pane::list_remote_desktop_audit_entries(Some(&vnc)).is_empty());
    click(&mut ui, "rd-audit-close");
    ui.simulate_resize(size(px(496.), px(680.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-display-mode").is_some());
    click(&mut ui, "rd-overflow-btn");
    assert!(ui.debug_bounds("rd-ov-grab").is_some());
    click(&mut ui, "rd-ov-viewonly");
    assert!(pane::get_live_settings(&vnc).unwrap().view_only);
    click(&mut ui, "rd-ov-viewonly");
    assert!(!pane::get_live_settings(&vnc).unwrap().view_only);
    click(&mut ui, "rd-overflow-btn");
    assert!(ui.debug_bounds("rd-ov-grab").is_none());
    ui.simulate_resize(size(px(1100.), px(800.)));
    ui.update(|w, cx| w.render_frame(cx));
    wait(&mut ui, "VNC ExtendedDesktopSize", |ui| ui.read(|cx| shell.read(cx).rdp_vnc_controller
        .snapshot(&vnc).is_some_and(|p| p.supports_dynamic_resize)));
    for mode in [ScalingMode::Stretch, ScalingMode::ActualSize, ScalingMode::Fit, ScalingMode::DynamicResize] {
        click(&mut ui, "rd-display-mode");
        dynamic(&mut ui, format!("rd-scale-{}", pane::scaling_mode_label(mode)));
        assert_eq!(pane::get_live_settings(&vnc).unwrap().scaling_mode, mode);
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.activate_vault_host("empty-rdp".into(), w, cx));
        w.render_frame(cx);
    });
    let rdp = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    assert_ne!(rdp, vnc);
    let auth_input = ui.read(|cx| {
        crate::ui_bridge::UiInputRegistry::input(
            shell.read(cx).input_owner, &format!("rd.auth.{rdp}.password"), cx,
        ).unwrap().downgrade()
    });
    ui.simulate_input("demo");
    ui.read(|cx| assert_eq!(crate::ui_bridge::UiInputRegistry::value(
        shell.read(cx).input_owner, &format!("rd.auth.{rdp}.username"), cx,
    ), "demo"));
    ui.simulate_keystrokes(crate::shell::ui_test_support::SELECT_ALL);
    ui.simulate_keystrokes("backspace");
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| assert_eq!(crate::ui_bridge::UiInputRegistry::value(
        shell.read(cx).input_owner, &format!("rd.auth.{rdp}.username"), cx,
    ), ""));
    click(&mut ui, "rd-auth-submit");
    click(&mut ui, "rd-auth-cancel");
    assert!(ui.debug_bounds("rd-auth-submit").is_none());
    assert!(pane::peek_runtime_credentials(&rdp).is_none());
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    click(&mut ui, "rd-display-mode");
    click(&mut ui, "rd-scale-Fit to Pane");
    assert_eq!(pane::get_live_settings(&rdp).unwrap().scaling_mode, ScalingMode::Fit);
    click(&mut ui, "rdp-shared-folders-btn");
    // Cancelling auth never establishes the TLS drive channel. The native
    // panel must offer reconnection and must not expose any folder grant.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        assert!(ui.debug_bounds("rd-enable-folders").is_some());
        assert!(ui.debug_bounds("rd-sf-add-btn").is_none());
        click(&mut ui, "rd-enable-folders");
        assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert!(ui.debug_bounds("rd-auth-submit").is_none());
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    assert!(ui.debug_bounds("rd-sf-add-btn").is_some());
    assert_eq!(pane::get_live_settings(&vnc).unwrap().scaling_mode, ScalingMode::DynamicResize);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.close_tab(&rdp, cx));
        w.render_frame(cx);
    });
    ui.run_until_parked();
    assert!(auth_input.upgrade().is_none(), "closed desktop retained its password field");
    let controller = ui.read(|cx| shell.read(cx).rdp_vnc_controller.clone());
    drop(shell);
    ui.update(|w, _| w.remove_window());
    ui.run_until_parked();
    assert_eq!(
        (controller.snapshot(&vnc).is_some(), pane::get_live_settings(&vnc).is_some()),
        (false, false),
        "closed window retained the VNC framebuffer or settings"
    );
    let _ = stop.send(());
}

#[::core::prelude::v1::test]
fn records_live_vnc_and_plays_downloads_seeks_and_removes_individual_clips() {
    let root = tempfile::tempdir().unwrap();
    let stop = save_vnc_fixture(root.path());
    let (mut app, shell, mut ui) = window(root.path());
    app.update(bind_global_keybindings);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    wait(
        &mut ui,
        "the VNC must connect and publish the negotiated framebuffer",
        |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.rdp_vnc_controller
                    .snapshot(&s.active_tab_id)
                    .is_some_and(|p| {
                        p.status == SessionStatus::Connected
                            && p.width == 32
                            && p.height == 16
                            && p.render_image.is_some()
                    })
            })
        },
    );
    let session = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
    for expected in 1..=2 {
        if ui.debug_bounds("desktop-recording-start").is_some() {
            click(&mut ui, "desktop-recording-start");
        } else {
            click(&mut ui, "rd-overflow-btn");
            click(&mut ui, "rd-ov-record");
        }
        wait(&mut ui, "recording starts", |ui| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .rdp_vnc_controller
                    .snapshot(&session)
                    .unwrap()
                    .recording
            })
        });
        std::thread::sleep(Duration::from_millis(460));
        click(&mut ui, "desktop-recording-stop");
        wait(
            &mut ui,
            "the completed clip is in the persistent log",
            |ui| {
                ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .vault_subpages
                        .logs
                        .logs
                        .iter()
                        .any(|l| l.clips.len() == expected)
                })
            },
        );
    }
    let log = ui.update(|_, cx| {
        shell
            .read(cx)
            .vault_subpages
            .logs
            .logs
            .iter()
            .find(|l| l.clips.len() == 2)
            .unwrap()
            .clone()
    });
    assert!(log
        .events
        .iter()
        .any(|e| e.summary == "Negotiating RFB version"));
    let recordings = root.path().join("recordings");
    let latest = log.clips.last().unwrap();
    let first = &log.clips[0];
    assert_ne!(first.id, latest.id);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx)
        });
        w.render_frame(cx);
    });
    dynamic(&mut ui, format!("log-row-{}", log.id));
    wait(&mut ui, "actual decoded frame", |ui| {
        ui.debug_bounds("log-recording-frame").is_some()
    });
    let active = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.log_replays
                .get(&s.active_tab_id)
                .unwrap()
                .playback
                .clone()
        })
    };
    assert_eq!(active(&mut ui).id.as_ref(), Some(&latest.id));
    click(&mut ui, "log-recording-timeline");
    assert!(ui.debug_bounds("log-desktop-events").is_none());
    click(&mut ui, "log-recording-timeline");
    let mark = log
        .events
        .iter()
        .find(|e| e.kind == "recording_started")
        .unwrap();
    dynamic(&mut ui, format!("log-event-{}", mark.id));
    assert!(active(&mut ui).playing, "a cross-clip event starts playback");
    wait(&mut ui, "earlier clip selected from timeline", |ui| {
        active(ui).id.as_ref() == Some(&first.id) && active(ui).frame.is_some()
    });
    click(&mut ui, "log-recording-play");
    assert!(!active(&mut ui).playing);
    click(&mut ui, "log-recording-fullscreen");
    assert!(ui.update(|w, _| w.is_fullscreen()));
    assert!(ui.debug_bounds("log-recording-timeline").is_none());
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "Escape restores the log window", |ui| {
        !ui.update(|w, _| w.is_fullscreen()) && ui.debug_bounds("log-recording-timeline").is_some()
    });
    dynamic(&mut ui, format!("log-event-{}", mark.id));
    assert!(active(&mut ui).playing, "a same-clip event resumes playback");
    wait(&mut ui, "clip plays", |ui| {
        active(ui).position >= 100 && active(ui).status == MediaStatus::Ready
    });
    let ticket = active(&mut ui).ticket;
    dynamic(&mut ui, format!("log-clip-{}", first.id));
    assert_eq!(active(&mut ui).ticket, ticket, "reselecting the playing clip must not restart decoding");
    assert!(active(&mut ui).position >= 100);
    click(&mut ui, "log-recording-seek");
    dynamic(&mut ui, format!("log-clip-{}", latest.id));
    assert!(!active(&mut ui).playing, "switching clips opens paused");
    wait(&mut ui, "select latest clip", |ui| {
        active(ui).id.as_ref() == Some(&latest.id) && active(ui).frame.is_some()
    });
    for chosen in [None, Some(root.path().join("exported.webm"))] {
        click(&mut ui, "log-recording-download");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| chosen.clone());
        wait(&mut ui, "recording export", |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.log_replays
                    .get(&s.active_tab_id)
                    .unwrap()
                    .exporting
                    .is_none()
            })
        });
        if let Some(path) = chosen {
            let bytes = std::fs::read(path).unwrap();
            assert_eq!(
                bytes,
                std::fs::read(recordings.join(format!("{}.webm", latest.id))).unwrap()
            );
            assert_eq!(&bytes[..4], &[0x1a, 0x45, 0xdf, 0xa3]);
        }
    }
    click(&mut ui, "log-recording-delete");
    click(&mut ui, "log-delete-recording-dialog-cancel");
    assert!(recordings.join(format!("{}.webm", latest.id)).is_file());
    click(&mut ui, "log-recording-delete");
    click(&mut ui, "log-delete-recording-dialog-confirm");
    wait(&mut ui, "previous clip after deletion", |ui| {
        active(ui).id.as_ref() == Some(&first.id) && active(ui).frame.is_some()
    });
    assert!(!recordings.join(format!("{}.webm", latest.id)).exists());
    assert!(recordings.join(format!("{}.webm", first.id)).is_file());
    let data = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    assert_eq!(
        data.snapshot()
            .connection_logs
            .iter()
            .find(|l| l.id == log.id)
            .unwrap()
            .recordings
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    click(&mut ui, "log-close");
    dynamic(&mut ui, format!("work-tab-{session}"));
    click(&mut ui, "desktop-recording-start");
    wait(&mut ui, "third recording started", |ui| {
        ui.debug_bounds("desktop-recording-stop").is_some()
    });
    let bridge = ui.read(|cx| shell.read(cx).side_panel_state.ai.read_tools.clone().unwrap());
    let context = |cx: &mut gpui_kit::App| {
        bridge.system_prompt_context(&session, netcatty_transport::types::AiPermissionMode::Observer, cx)
    };
    assert!(app.update(context).is_some());
    let weak = shell.downgrade();
    drop(shell);
    ui.update(|w, _| w.remove_window());
    app.run_until_parked();
    assert!(
        weak.upgrade().is_none(),
        "closing the main window must release its recording owner"
    );
    assert!(app.update(context).is_none());
    let persisted = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let closed = persisted
        .snapshot()
        .connection_logs
        .iter()
        .find(|l| l.id == log.id)
        .unwrap();
    assert!(closed.end_time.is_some());
    let clips = netcatty_domain::session_log::recording_clips(closed);
    assert_eq!(clips.len(), 2, "window close must finalize its active clip");
    assert!(recordings
        .join(format!("{}.webm", clips.last().unwrap().id))
        .is_file());
    let last = &clips.last().unwrap().id;
    assert_ne!(last, &first.id);
    assert_ne!(last, &latest.id);
    let frames = playback::start(playback::clip_path(root.path(), last).unwrap(), 0, true, false);
    assert!(matches!(frames.recv_blocking(), Ok(Decoded::Frame(..))));
    loop {
        match frames.recv_blocking().expect("decoder ended without EOF") {
            Decoded::Frame(..) => continue,
            Decoded::End => break,
            Decoded::Error(error) => panic!("{error}"),
            Decoded::Missing => panic!("closed clip disappeared"),
        }
    }
    let _ = stop.send(());
    let stop = save_vnc_fixture(root.path());
    let (_reopened, next, mut view) = window(root.path());
    view.update(|w, cx| {
        next.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Hosts), w, cx);
        });
        w.render_frame(cx);
    });
    click(&mut view, "vault-host-card-desktop-fixture");
    let session = view.read(|cx| next.read(cx).active_tab_id.clone());
    wait(&mut view, "new VNC frame after closing the recording window", |ui| {
        ui.read(|cx| next.read(cx).rdp_vnc_controller.snapshot(&session)
            .is_some_and(|p| p.render_image.is_some()))
    });
    click(&mut view, "desktop-recording-start");
    wait(&mut view, "recording restarts", |ui| {
        ui.read(|cx| next.read(cx).rdp_vnc_controller.snapshot(&session).unwrap().recording)
    });
    click(&mut view, "desktop-recording-stop");
    wait(&mut view, "new recording persisted separately", |ui| {
        ui.read(|cx| next.read(cx).vault_subpages.logs.logs.iter()
            .any(|item| item.id != log.id && item.clips.len() == 1))
    });
    let _ = stop.send(());
}

#[::core::prelude::v1::test]
fn desktop_recording_settings_apply_live_and_protect_saved_media() {
    use super::super::ui_test_support::scroll_click;
    use crate::runtime::rdp_vnc_runtime::recording_store::{stats, Preferences};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let folder = root.join("recordings");
    std::fs::create_dir(&folder).unwrap();
    let keep = uuid::Uuid::new_v4().to_string();
    let clear = uuid::Uuid::new_v4().to_string();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    for (id, saved) in [(&keep, true), (&clear, false)] {
        let row=serde_json::from_value(serde_json::json!({"id":id,"hostId":"desk","hostLabel":"desk","hostname":"vm","username":"u","protocol":"vnc","localUsername":"local","localHostname":"dev","startTime":1234,"saved":saved,"recordingId":id,"recordingBytes":42,"recordingDurationMs":1000})).unwrap();
        vault.record_connection_log(row).unwrap();
        std::fs::write(folder.join(format!("{id}.webm")), id.as_bytes()).unwrap();
        std::fs::write(folder.join(format!("{id}.jpg")), [42]).unwrap();
    }
    let (app, shell, mut main) = window(root);
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-system");
    scroll_click(&mut ui, "rd-record-auto");
    assert!(Preferences::load(root).auto);
    scroll_click(&mut ui, "rd-record-fps");
    click(&mut ui, "rd-record-fps-popover-option-2");
    assert_eq!(Preferences::load(root).fps, 15);
    scroll_click(&mut ui, "rd-record-audio");
    assert!(!Preferences::load(root).audio);
    scroll_click(&mut ui, "rd-record-clear");
    click(&mut ui, "rd-record-clear-confirm-cancel");
    assert_eq!(stats(root).unwrap().count, 2);
    scroll_click(&mut ui, "rd-record-clear");
    click(&mut ui, "rd-record-clear-confirm-confirm");
    wait(&mut ui, "clear unbookmarked videos", |_| {
        stats(root).unwrap().count == 1
    });
    assert!(folder.join(format!("{keep}.webm")).is_file());
    assert!(folder.join(format!("{keep}.jpg")).is_file());
    assert!(!folder.join(format!("{clear}.jpg")).exists());
}

#[::core::prelude::v1::test]
fn unrecorded_desktop_opens_the_last_frame_and_disconnect_events() {
    let root = tempfile::tempdir().unwrap();
    let stop = save_vnc_fixture(root.path());
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    wait(&mut ui, "live VNC frame before disconnect", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.rdp_vnc_controller
                .snapshot(&s.active_tab_id)
                .is_some_and(|r| r.render_image.is_some())
        })
    });
    stop.send(()).unwrap();
    wait(
        &mut ui,
        "unrecorded session's final thumbnail and end time",
        |ui| {
            ui.update(|_, cx| {
                shell.read(cx).vault_subpages.logs.logs.iter().any(|l| {
                    l.end_time.is_some()
                        && l.desktop.as_ref().is_some_and(|m| m.thumbnail_id.is_some())
                })
            })
        },
    );
    let log = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let row = s
                .vault_subpages
                .logs
                .logs
                .iter()
                .find(|l| l.desktop.as_ref().is_some_and(|m| m.thumbnail_id.is_some()))
                .unwrap()
                .clone();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
            row
        })
    });
    assert!(log.clips.is_empty());
    assert!(log.events.iter().any(|e| e.kind == "disconnected"));
    let thumb = log.desktop.unwrap().thumbnail_id.unwrap();
    let image = image::open(root.path().join("recordings").join(format!("{thumb}.jpg")))
        .unwrap()
        .to_rgb8();
    assert_eq!(image.dimensions(), (32, 16));
    let px = image.get_pixel(16, 8);
    assert!(
        px[0] > 180 && px[2] < 75,
        "poster must show the actual remote red frame: {px:?}"
    );
    ui.update(|w, cx| w.render_frame(cx));
    dynamic(&mut ui, format!("log-row-{}", log.id));
    wait(
        &mut ui,
        "unrecorded log displays the saved local poster",
        |ui| ui.debug_bounds("log-session-thumbnail").is_some(),
    );
    assert!(ui.debug_bounds("log-recording-play").is_none());
}

#[::core::prelude::v1::test]
fn archived_missing_and_invalid_files_show_recovery_and_keep_other_clips() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let dir = root.path().join("recordings");
    std::fs::create_dir_all(&dir).unwrap();
    let missing = uuid::Uuid::new_v4().to_string();
    let invalid = uuid::Uuid::new_v4().to_string();
    let row=serde_json::from_value(serde_json::json!({"id":"unavailable","saved":false,"sessionId":"old","hostId":"display","hostLabel":"Old Desktop","hostname":"vm","username":"user","protocol":"vnc","localUsername":"local","localHostname":"dev","startTime":1234,
        "recordings":[{"id":invalid,"startedAt":1234,"endedAt":2234,"bytes":4,"durationMs":1000,"mimeType":"video/webm","hasAudio":false},{"id":missing,"startedAt":2800,"endedAt":3800,"bytes":10,"durationMs":1000,"mimeType":"video/webm","hasAudio":false}]})).unwrap();
    vault.record_connection_log(row).unwrap();
    std::fs::write(dir.join(format!("{invalid}.webm")), b"not a movie").unwrap();
    std::fs::write(dir.join(format!("{missing}.jpg")), b"old poster").unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx)
        });
        w.render_frame(cx);
    });
    dynamic(&mut ui, "log-row-unavailable".into());
    let state = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.log_replays
                .get(&s.active_tab_id)
                .unwrap()
                .playback
                .status
                .clone()
        })
    };
    wait(&mut ui, "missing media is reported", |ui| {
        state(ui) == MediaStatus::Missing
    });
    click(&mut ui, "log-recording-download");
    assert!(!app.did_prompt_for_new_path());
    click(&mut ui, "log-recording-delete");
    click(&mut ui, "log-delete-recording-dialog-confirm");
    wait(
        &mut ui,
        "corrupt remaining clip is shown as a playback error",
        |ui| matches!(state(ui), MediaStatus::Error(_)),
    );
    assert!(!dir.join(format!("{missing}.jpg")).exists());
    assert!(dir.join(format!("{invalid}.webm")).is_file());
    assert!(ui.debug_bounds("log-recording-play").is_none());
    click(&mut ui, "log-recording-delete");
    click(&mut ui, "log-delete-recording-dialog-confirm");
    wait(
        &mut ui,
        "removing last unavailable clip restores the session summary",
        |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.log_replays
                    .get(&s.active_tab_id)
                    .is_some_and(|r| r.logs[0].clips.is_empty())
            })
        },
    );
    assert!(!dir.join(format!("{invalid}.webm")).exists());
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated xrdp fixture with its native sound endpoint"]
fn window_records_real_xrdp_sound_and_exports_the_remote_tone() {
    use crate::runtime::rdp_vnc_runtime::recording::media_command;
    use netcatty_domain::models::{RdpConfig, RdpResolutionMode, RdpSecurityMode};
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let host = Host {
        id: "sound-desktop".into(),
        label: "Sound Fixture".into(),
        hostname: "127.0.0.1".into(),
        username: std::env::var("NETCATTY_RDP_TEST_USERNAME")
            .unwrap_or_else(|_| "rdpfixture".into()),
        port: Some(
            std::env::var("NETCATTY_RDP_TEST_PORT")
                .unwrap_or_else(|_| "13389".into())
                .parse()
                .unwrap(),
        ),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
        rdp_config: Some(RdpConfig {
            security_mode: Some(RdpSecurityMode::Tls),
            resolution_mode: Some(RdpResolutionMode::Fit),
            width: Some(800),
            height: Some(600),
            ..Default::default()
        }),
        ..Default::default()
    };
    vault.upsert_host(host).unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .store_secret(
                "host:password:sound-desktop",
                &std::env::var("NETCATTY_RDP_TEST_PASSWORD").unwrap(),
            )
            .unwrap()
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-sound-desktop");
    wait(&mut ui, "xrdp requests certificate validation", |u| {
        u.debug_bounds("rd-cert-accept-once").is_some()
    });
    click(&mut ui, "rd-cert-accept-once");
    wait(&mut ui, "live xrdp framebuffer", |u| {
        u.update(|_, cx| {
            let s = shell.read(cx);
            s.rdp_vnc_controller
                .snapshot(&s.active_tab_id)
                .is_some_and(|p| p.status == SessionStatus::Connected && p.render_image.is_some())
        })
    });
    click(&mut ui, "desktop-recording-start");
    wait(&mut ui, "real xrdp recording started", |u| {
        u.debug_bounds("desktop-recording-stop").is_some()
    });
    let mut audio = if let Some(root) = std::env::var_os("NETCATTY_RDP_SOUND_FIXTURE") {
        let root = std::path::PathBuf::from(root);
        // The disposable guest restricts this key to playing the bundled tone.
        std::process::Command::new("ssh")
            .args(["-F", "/dev/null", "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none",
                   "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o"])
            .arg(format!("UserKnownHostsFile={}", root.join("known_hosts").display()))
            .arg("-i").arg(root.join("bootstrap"))
            .args(["-p", "22222", "rdpfixture@127.0.0.1", "tone"])
            .spawn().unwrap()
    } else {
        std::process::Command::new("docker")
        .args([
            "exec",
            "--user",
            "rdpfixture",
            "netcatty-rdp-recheck",
            "python3",
            "-c",
            include_str!("../../../../scripts/test-lab/xrdp_sound.py"),
        ])
        .spawn()
        .unwrap()
    };
    wait(
        &mut ui,
        "xrdp's own sound endpoint plays the fixture tone",
        |_| audio.try_wait().unwrap().is_some_and(|s| s.success()),
    );
    click(&mut ui, "desktop-recording-stop");
    wait(&mut ui, "RDP log contains the encoded sound track", |u| {
        u.update(|_, cx| {
            shell
                .read(cx)
                .vault_subpages
                .logs
                .logs
                .iter()
                .any(|l| l.clips.iter().any(|c| c.has_audio))
        })
    });
    let log = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let row = s
                .vault_subpages
                .logs
                .logs
                .iter()
                .find(|l| l.clips.iter().any(|c| c.has_audio))
                .unwrap()
                .clone();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
            row
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    dynamic(&mut ui, format!("log-row-{}", log.id));
    wait(&mut ui, "RDP archive displays an actual video frame", |u| {
        u.debug_bounds("log-recording-frame").is_some()
    });
    click(&mut ui, "log-recording-download");
    let export = root.path().join("recorded-xrdp.webm");
    app.simulate_new_path_selection(|_| Some(export.clone()));
    wait(&mut ui, "exported RDP clip", |_| export.is_file());
    let audio = media_command("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&export)
        .args([
            "-map", "0:a:0", "-f", "s16le", "-ac", "1", "-ar", "48000", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        audio.status.success(),
        "{}",
        String::from_utf8_lossy(&audio.stderr)
    );
    let raw = audio
        .stdout
        .chunks_exact(2)
        .map(|s| i16::from_le_bytes([s[0], s[1]]) as f64)
        .collect::<Vec<_>>();
    assert!(raw.len() >= 24000 && raw.iter().any(|v| v.abs() > 1000.));
    let magnitude = |hz: f64| {
        let (mut a, mut b) = (0., 0.);
        for (i, v) in raw.iter().enumerate() {
            let t = i as f64 * std::f64::consts::TAU * hz / 48000.;
            a += v * t.sin();
            b += v * t.cos();
        }
        a.hypot(b)
    };
    assert!(
        magnitude(440.) > magnitude(1500.) * 10.,
        "export must contain the 440 Hz sound from the remote desktop"
    );
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab("tab-sound-desktop", cx)));
}

#[path = "resize_tests.rs"]
mod resize;
#[path = "quality_tests.rs"]
mod quality;

#[path = "cursor_tests.rs"]
mod cursor;

#[path = "auth_retry_tests.rs"]
mod auth_retry;

#[path = "auth_keyboard_tests.rs"]
mod auth_keyboard;

#[::core::prelude::v1::test]
fn desktop_screenshot_copy_save_and_cancel_keep_the_session_log() {
    let root = tempfile::tempdir().unwrap();
    let stop = save_vnc_fixture(root.path());
    let (app, shell, mut ui) = window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-desktop-fixture");
    wait(&mut ui, "screenshot frame", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.rdp_vnc_controller
                .snapshot(&s.active_tab_id)
                .is_some_and(|r| r.render_image.is_some())
        })
    });
    let shots = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .vault_subpages
                .logs
                .logs
                .iter()
                .flat_map(|log| log.events.iter())
                .filter(|event| event.kind == "screenshot")
                .map(|event| event.detail.clone())
                .collect::<Vec<_>>()
        })
    };
    click(&mut ui, "rd-screenshot-btn");
    click(&mut ui, "rd-shot-copy-png");
    wait(&mut ui, "screenshot copied", |ui| shots(ui).len() == 1);
    let png = ui.update(|_, cx| {
        let item = cx.read_from_clipboard().unwrap();
        let gpui_kit::ClipboardEntry::Image(image) = &item.entries()[0] else {
            panic!("expected PNG");
        };
        image.bytes.clone()
    });
    let image = image::load_from_memory(&png).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (32, 16));
    assert!(image.get_pixel(16, 8)[0] > 180);
    click(&mut ui, "rd-screenshot-btn");
    click(&mut ui, "rd-shot-save-png");
    assert!(app.did_prompt_for_new_path());
    app.simulate_new_path_selection(|_| None);
    ui.run_until_parked();
    assert_eq!(shots(&mut ui), vec![None]);
    ui.simulate_resize(size(px(496.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "rd-overflow-btn");
    click(&mut ui, "rd-ov-save");
    assert!(app.did_prompt_for_new_path());
    let target = root.path().join("selected.png");
    app.simulate_new_path_selection(|_| Some(target.clone()));
    wait(&mut ui, "screenshot saved", |ui| shots(ui).len() == 2);
    assert_eq!(std::fs::read(target).unwrap(), png);
    assert!(shots(&mut ui)
        .iter()
        .flatten()
        .any(|name| name.starts_with("Lab_Display-vnc-") && name.ends_with(".png")));
    stop.send(()).unwrap();
}
