//! Only the native toolbar and its popover. No transport or desktop content.
use super::*;
use gpui_kit::test::TestWindowExt;
struct Fixture {
    drives: Option<netcatty_transport::remote_desktop::DriveControl>,
    tokens: NetcattyTokens,
    popup: Option<RemoteDesktopToolbarPopover>,
    width: f32,
    fullscreen: bool,
    audit: bool,
    xvp: bool,
    resize: bool,
    protocol: HostProtocol,
}

impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = to_ui_tokens(&self.tokens);
        let mut session = ensure_session_ui("fixture", self.protocol, "", None, cx);
        session.supports_dynamic_resize = self.resize;
        session.supports_xvp = self.xvp;
        session.is_fullscreen = self.fullscreen;
        session.fullscreen_hover_reveal = self.fullscreen;
        session.open_popover = self.popup;
        session.scaling_mode = if self.resize { ScalingMode::DynamicResize } else { ScalingMode::Fit };
        session.clipboard_sync = true;
        let telemetry = if self.popup == Some(RemoteDesktopToolbarPopover::Telemetry) {
            session.tunneled = true;
            session.encrypted = true;
            RemoteDesktopTelemetry {
                rtt_ms: Some(58.), rx_bps: 1_572_864., tx_bps: 24_576.,
                total_rx_bytes: 50_331_648, total_tx_bytes: 3_145_728, fps: 24.,
                ssh_tunnel: true, tls: true,
            }
        } else {
            RemoteDesktopTelemetry::default()
        };
        let ai = RemoteDesktopAiControlState::default();
        div()
            .relative()
            .size_full()
            .bg(rgb(0x152539))
            .text_color(self.tokens.foreground)
            .child(render_remote_desktop_toolbar(
                &self.tokens,
                &ui,
                "fixture",
                "fixture",
                self.protocol,
                "win11-prod",
                "lab.invalid",
                3389,
                SessionStatus::Connected,
                "1920×1080",
                self.width,
                false,
                false,
                "",
                &session,
                &telemetry,
                self.drives.as_ref().map_or(0, |drive| drive.folder_count()),
                &ai,
                0,
                |_, _, _, _| {},
                cx,
            ))
            .when(self.audit, |el| el.child(render_audit_dialog(
                window.window_handle().window_id(), &self.tokens, &ui, "fixture", "win11-prod", &session, cx,
            )))
            .when_some(self.popup, |el, popup| {
                el.child(render_toolbar_popover(
                    &self.tokens,
                    &ui,
                    "fixture",
                    "fixture",
                    self.protocol,
                    "win11-prod",
                    "lab.invalid",
                    3389,
                    "1920×1080",
                    popup,
                    SessionStatus::Connected,
                    false,
                    false,
                    &session,
                    &telemetry,
                    self.drives.clone(),
                    &ai,
                    0,
                    Some(Arc::new(DesktopSurface {
                        width: 128,
                        height: 128,
                        tiles: vec![crate::runtime::rdp_vnc_runtime::surface::Tile {
                            x: 0,
                            y: 0,
                            w: 128,
                            h: 128,
                            image: Arc::new(RenderImage::new(vec![image::Frame::new(
                                image::RgbaImage::from_pixel(
                                    130,
                                    130,
                                    image::Rgba([57, 37, 21, 255]),
                                ),
                            )])),
                        }],
                    })),
                    |_, _, _, _| {},
                    cx,
                ))
            })
    }
}

#[::core::prelude::v1::test]
#[ignore = "isolated test profile, macOS Metal and NETCATTY_DESKTOP_CAPTURE"]
fn remote_toolbar_capture() {
    use RemoteDesktopToolbarPopover::*;
    let out = PathBuf::from(std::env::var_os("NETCATTY_DESKTOP_CAPTURE").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::assets::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.allow_parking();
    let tokens = app.update(|cx| {
        gpui_kit::init(cx);
        crate::assets::register_startup_fonts(cx);
        UiInputRegistry::init(cx);
        cx.set_reduce_motion(true);
        let theme = crate::theme::init_appearance(cx);
        cx.set_global(netcatty_ui::i18n::Messages::for_locale("zh-CN"));
        theme.read(cx).tokens()
    });
    for (name, width, popup) in [
        ("audit", 1250., None),
        ("telemetry", 1250., Some(Telemetry)),
        ("audio", 1250., Some(Audio)),
        ("screenshot", 1250., Some(Screenshot)),
        ("ask", 1250., Some(AskAi)),
        ("vnc-options", 1250., Some(Options)),
        ("vnc-overflow", 496., Some(Overflow)),
        ("vnc-keys", 1250., Some(SpecialKeys)),
        ("vnc-xvp", 1250., Some(SpecialKeys)),
        ("bar", 1250., None),
        ("fullscreen", 1250., None),
        ("options", 1250., Some(Options)),
        ("compact", 720., None),
        ("narrow", 496., None),
        ("display", 1250., Some(Display)),
        ("vnc-display", 1250., Some(Display)),
        ("vnc-static", 1250., Some(Display)),
        ("keys", 1250., Some(SpecialKeys)),
        ("clipboard", 1250., Some(Clipboard)),
        ("overflow", 496., Some(Overflow)),
        ("folders", 1250., Some(SharedFolders)),
        ("folders-many", 1250., Some(SharedFolders)),
        ("folders-empty", 1250., Some(SharedFolders)),
    ] {
        if name == "audit" {
            push_remote_desktop_audit_entry(RemoteDesktopAuditEntry {
                id: "audit-1".into(), session_id: "fixture".into(), protocol: Some("rdp".into()),
                host_label: Some("win11-prod".into()), hostname: None, actions: vec![],
                chat_session_id: None, capture_id: None, summary: "Click (500, 300)".into(),
                action_count: 1, completed_actions: 1, duration_ms: Some(42),
                high_risk_chords: vec![], error_code: None, error: None,
                outcome: RemoteDesktopAuditOutcome::Ok, timestamp_ms: 1_700_000_000_000,
            });
        }
        let (drive, _session) = netcatty_transport::remote_desktop::DriveControl::test_session();
        let root = tempfile::tempdir().unwrap();
        if matches!(name,"folders"|"folders-many") {
            drive.use_test_profile(root.path());
            let mut names = vec!["Projects".to_owned(),"Reports".to_owned()];
            if name == "folders-many" {
                names.extend((3..=12).map(|n| format!("Folder {n}")));
            }
            for folder in names {
                let path = root.path().canonicalize().unwrap().join(folder);
                std::fs::create_dir(&path).unwrap();
                drive.grant(&path, true).unwrap();
            }
        }
        let handle = app.update(|cx| {
            let (h, _) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(width), px(610.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|_| Fixture {
                        tokens: tokens.clone(),
                        drives: (popup == Some(SharedFolders)).then(|| drive.clone()),
                        protocol: if name.starts_with("vnc-") {
                            HostProtocol::Vnc
                        } else {
                            HostProtocol::Rdp
                        },
                        popup,
                        fullscreen: name == "fullscreen",
                        audit: name == "audit",
                        xvp: name == "vnc-xvp",
                        resize: name != "vnc-static",
                        width,
                    })
                },
            )
            .unwrap();
            h.into()
        });
        for _ in 0..5 {
            app.run_until_parked();
            app.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            })
            .unwrap();
        }
        app.capture_screenshot(handle)
            .unwrap()
            .save(out.join(format!("g-{name}.png")))
            .unwrap();
        if name == "folders" {
            let row = app.update_window(handle, |_, w, cx| {
                let ui = ensure_session_ui("fixture", HostProtocol::Rdp, "", None, cx);
                let row = ui.overflow.scroll.bounds_for_item(0).unwrap();
                assert!((row.size.height - px(82.)).abs() <= px(1.), "{row:?}");
                assert_eq!(row.size.width, px(278.));
                w.focus(&ui.overflow.handle("rd-folder-first", cx), cx);
                row
            }).unwrap();
            // Compare only the middle of the permissions line. The ordinary
            // read-only switch and focus rings outside this area must not count.
            let idle = app.capture_screenshot(handle).unwrap();
            let scale = idle.width() / width as u32;
            let x = f32::from(row.left()) as u32;
            let y = f32::from(row.bottom()) as u32;
            for mode in ["keyboard", "hover"] {
                app.update_window(handle, |_, w, cx| {
                    if mode == "keyboard" {
                        w.press("tab", cx);
                        w.render_frame(cx);
                        w.press("tab", cx);
                    } else {
                        let ui = ensure_session_ui("fixture", HostProtocol::Rdp, "", None, cx);
                        w.focus(&ui.overflow.handle("rd-folder-first", cx), cx);
                        use gpui_kit::InputEvent as _;
                        w.dispatch_event(MouseMoveEvent {
                            position: point(row.left() + px(30.), row.top() + px(14.)),
                            pressed_button: None,
                            modifiers: Modifiers::default(),
                        }.to_platform_input(), cx);
                    }
                    w.render_frame(cx);
                    w.render_frame(cx);
                }).unwrap();
                let shown = app.capture_screenshot(handle).unwrap();
                let changed = ((y-32)*scale..(y-9)*scale).flat_map(|j| {
                    ((x+45)*scale..(x+214)*scale).map(move |i| (i,j))
                }).filter(|&(i,j)| idle.get_pixel(i,j) != shown.get_pixel(i,j)).count();
                assert!(changed > 100, "{mode} failed to reveal reconnect control at {row:?}");
                assert_eq!(drive.folders()[0].remembered, Some(false));
                eprintln!("folder {mode} revealed reconnect control, {changed} pixels at {row:?}");
            }
            app.update_window(handle, |_, w, cx| {
                let old = drive.folders();
                w.click(SharedString::from(format!("rd-sf-remember-{}", old[0].id)), cx);
                w.render_frame(cx);
                assert_eq!(drive.folders()[0].remembered, Some(true));
                let (reopened, _guard)=netcatty_transport::remote_desktop::DriveControl::test_session();
                reopened.use_test_profile(root.path());
                assert_eq!(reopened.folder_count(),1);
                assert_eq!(reopened.folders()[0].path,old[0].path);
                w.click(SharedString::from(format!("rd-sf-ro-{}", old[0].id)), cx);
                w.render_frame(cx);
                w.render_frame(cx);
                let updated = drive.folders();
                assert!(!updated[0].read_only && updated[1].read_only);
                assert_eq!(old[1].id, updated[1].id);
                w.click(SharedString::from(format!("rd-sf-rm-{}", updated[0].id)), cx);
                w.render_frame(cx);
                assert_eq!(drive.folder_count(), 1);
                assert_eq!(drive.folders()[0].id, old[1].id);
                let (last, _guard)=netcatty_transport::remote_desktop::DriveControl::test_session();
                last.use_test_profile(root.path());
                assert_eq!(last.folder_count(),0);
                eprintln!("two folders: opt-in, reopen, read-only switch, removal and forget verified");
            }).unwrap();
        }
        if name == "folders-many" {
            app.update_window(handle, |_, w, cx| {
                let state = ensure_session_ui("fixture", HostProtocol::Rdp, "", None, cx);
                let first = state.overflow.handle("rd-folder-first",cx);
                let scroll = &state.overflow.scroll;
                let trigger = state.triggers.borrow()[&SharedFolders];
                assert!(trigger.size.width >= px(42.), "two-digit count {trigger:?}");
                for height in [610.,260.] {
                    w.resize(size(px(1250.),px(height)));
                    w.bounds_changed(cx);
                    w.render_frame(cx);
                    w.render_frame(cx);
                    assert_eq!(scroll.bounds().size.height, px(if height > 500. { 192. } else { 86. }));
                    w.focus(&first,cx);
                    for row in 0..12 {
                        let handles = state.overflow.folder_controls(row,cx);
                        for handle in handles {
                            w.press("tab",cx);
                            w.render_frame(cx);
                            w.render_frame(cx);
                            assert!(handle.is_focused(w),"row {row}");
                            let bounds = scroll.bounds_for_item(row).unwrap();
                            let y = scroll.offset().y;
                            assert!(bounds.top()+y >= px(32.) && bounds.bottom()+y <= px(height),
                                "height {height}, row {row}: {bounds:?} at {y:?}");
                        }
                    }
                    assert!(scroll.offset().y < px(-700.));
                    w.press("tab",cx);
                    w.render_frame(cx);
                    assert!(first.is_focused(w));
                    w.press("shift-tab",cx);
                    w.render_frame(cx);
                    assert!(state.overflow.folder_controls(11,cx)[2].is_focused(w));
                }
                w.press("space",cx);
                w.render_frame(cx);
                assert!(!drive.folders()[11].read_only);
                assert!(state.overflow.folder_controls(11,cx)[2].is_focused(w));
                w.press("shift-tab",cx);
                w.press("shift-tab",cx);
                w.press("enter",cx);
                w.render_frame(cx);
                assert_eq!(drive.folder_count(),11);
                assert!(first.is_focused(w));
                eprintln!("12 folders: keyboard traversal, wrap, read-only and delete at both heights verified");
            }).unwrap();
        }
        if popup == Some(Display) {
            app.update_window(handle, |_, w, cx| {
                w.resize(size(px(496.), px(210.)));
                w.bounds_changed(cx);
                w.render_frame(cx);
                w.render_frame(cx);
                let rdp = name == "display";
                let protocol = if rdp { HostProtocol::Rdp } else { HostProtocol::Vnc };
                let state = ensure_session_ui("fixture", protocol, "", None, cx);
                let scroll = &state.overflow.scroll;
                let mut order = Vec::new();
                let add = |id, row| (state.overflow.handle(id, cx), row);
                if name != "vnc-static" { order.push(add("Dynamic Resize", 0)); }
                order.extend([add("Fit to Pane", 1), add("1:1 Actual", 2), add("Stretch", 3)]);
                if name != "vnc-static" {
                    for (i, preset) in RDP_RESOLUTION_PRESETS.iter().enumerate() {
                        order.push(add(preset.label, 6 + i / 2));
                    }
                    for id in ["rd.custom_w.fixture", "rd.custom_h.fixture"] {
                        let field = UiInputRegistry::input(w.window_handle().window_id(), id, cx).unwrap();
                        order.push((field.read(cx).focus_handle(cx), 10));
                    }
                    order.push(add("rd-custom-res-apply", 10));
                }
                if rdp {
                    order.extend([add("rd-hidpi-sw", 12), add("Single", 15), add("Dual", 16), add("All Local", 17)]);
                }
                w.focus(&order[0].0, cx);
                for (i, (focus, row)) in order.iter().enumerate() {
                    assert!(focus.is_focused(w), "{name}: item {i}");
                    let bounds = scroll.bounds_for_item(*row).unwrap();
                    let y = scroll.offset().y;
                    assert!(bounds.top() + y >= px(32.) && bounds.bottom() + y <= px(210.), "{name} item {i}: {bounds:?} at {y:?}");
                    w.press("tab", cx);
                    w.render_frame(cx);
                    w.render_frame(cx);
                }
                assert!(order[0].0.is_focused(w));
                w.press("shift-tab", cx);
                assert!(order.last().unwrap().0.is_focused(w));
                scroll.set_offset(point(px(0.), px(0.)));
                eprintln!("{name} short viewport verified {} controls", order.len());
            }).unwrap();
        }
        if popup == Some(SpecialKeys) {
            app.update_window(handle, |_, w, cx| {
                use vnc_keymap::RemoteDesktopSpecialKeyId as Key;
                w.resize(size(px(496.), px(300.)));
                w.bounds_changed(cx);
                w.render_frame(cx);
                w.render_frame(cx);
                let rdp = name == "keys";
                let protocol = if rdp { HostProtocol::Rdp } else { HostProtocol::Vnc };
                let state = ensure_session_ui("fixture", protocol, "", None, cx);
                let chords = if rdp { &Key::RDP_MENU[..] } else { &Key::VNC_MENU[..] };
                let mut order: Vec<_> = chords.iter().map(|key| key.id_str()).collect();
                let n = order.len();
                order.push("rd-type-clipboard");
                if !rdp { order.extend(Key::LINUX_TTY.map(|key| key.id_str())); }
                if name == "vnc-xvp" {
                    order.extend(["rd-xvp-reboot", "rd-xvp-shutdown", "rd-xvp-reset"]);
                }
                let scroll = &state.overflow.scroll;
                w.focus(&state.overflow.handle(order[0], cx), cx);
                for (i, &id) in order.iter().enumerate() {
                    assert!(state.overflow.handle(id, cx).is_focused(w), "{name}: {id}");
                    let row = if i < n { i + 1 } else if i == n { n + 2 } else if i <= n + 7 { n + 5 } else { n + 8 };
                    let bounds = scroll.bounds_for_item(row).unwrap();
                    let y = scroll.offset().y;
                    assert!(bounds.top() + y >= px(32.) && bounds.bottom() + y <= px(300.), "{id}: {bounds:?} at {y:?}");
                    w.press("tab", cx);
                    w.render_frame(cx);
                    w.render_frame(cx);
                }
                assert!(state.overflow.handle(order[0], cx).is_focused(w));
                w.press("shift-tab", cx);
                assert!(state.overflow.handle(order.last().unwrap(), cx).is_focused(w));
                scroll.set_offset(point(px(0.), px(0.)));
                eprintln!("{name} short viewport verified {} actions", order.len());
            }).unwrap();
        }
        if popup == Some(Overflow) {
            app.update_window(handle, |_, w, cx| {
                w.resize(size(px(496.), px(360.)));
                w.bounds_changed(cx);
                w.render_frame(cx);
                w.render_frame(cx);
                let rdp = name == "overflow";
                let protocol = if rdp { HostProtocol::Rdp } else { HostProtocol::Vnc };
                let state = ensure_session_ui("fixture", protocol, "", None, cx);
                let mut controls = vec!["rd-ov-grab", "rd-ov-clipboard"];
                if rdp { controls.push("rd-ov-audio"); }
                controls.push("rd-ov-viewonly");
                if rdp { controls.push("rd-ov-retina"); }
                if cfg!(target_os = "macos") { controls.push("rd-ov-cmd-ctrl"); }
                if rdp {
                    controls.push("rd-ov-sf");
                } else {
                    controls.push("rd-ov-cursor");
                    controls.extend(RemoteDesktopQuality::ALL.map(|q| q.label()));
                }
                controls.push("rd-ov-push");
                if !rdp { controls.push("rd-ov-refresh"); }
                controls.extend(["rd-ov-copy", "rd-ov-save"]);
                if crate::runtime::rdp_vnc_runtime::recording::supported() {
                    controls.push("rd-ov-record");
                }
                controls.extend(["rd-ov-pop-out", "rd-ov-system"]);
                w.focus(&state.overflow.handle(controls[0], cx), cx);
                let scroll = &state.overflow.scroll;
                let first_command = controls.iter().position(|&key| key == if rdp { "rd-ov-sf" } else { "rd-ov-push" }).unwrap();
                for (i, &id) in controls.iter().enumerate() {
                    assert!(state.overflow.handle(id, cx).is_focused(w), "{name}: {id}");
                    // Five VNC quality options share a row. Commands follow one separator.
                    let row = if i >= first_command {
                        i + 1 - if rdp { 0 } else { 4 }
                    } else if rdp { i } else { i.min(first_command - 5) };
                    let bounds = scroll.bounds_for_item(row).unwrap();
                    let y = scroll.offset().y;
                    assert!(bounds.top() + y >= px(32.) && bounds.bottom() + y <= px(360.), "{id}: {bounds:?} at {y:?}");
                    w.press("tab", cx);
                }
                assert!(state.overflow.handle(controls[0], cx).is_focused(w));
                w.press("shift-tab", cx);
                assert!(state.overflow.handle("rd-ov-system", cx).is_focused(w));
                eprintln!("{name} short viewport verified {} actions", controls.len());
            }).unwrap();
        }
    }
}
