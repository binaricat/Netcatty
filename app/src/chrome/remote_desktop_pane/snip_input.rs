use super::*;
use gpui_kit::test::TestWindowExt;
use crate::chrome::side_panel::ai_chat::desktop_frame::encoded_snip;

const ID: &str = "synthetic-ruler";
struct Overlay {
    id: &'static str,
    protocol: HostProtocol,
    tokens: NetcattyTokens,
    ruler: RenderImage,
    images: Vec<Vec<u8>>,
    trace: Vec<Edge>,
    pointers: Vec<(u16, u16, u8)>,
    wheels: Vec<(u8, bool, i16)>,
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = ensure_session_ui(self.id, self.protocol.clone(), "", None, cx);
        div().flex().flex_col().w(px(512.)).h(px(320.)).child(render_remote_desktop_canvas(
            &self.tokens, &to_ui_tokens(&self.tokens), self.id, self.protocol.clone(),
            SessionStatus::Connected, None, "Lab", "localhost", 3389, "Lab", 512., None,
            (2048, 1024), &state, &RemoteDesktopAiControlState::default(), None, None, None,
            |view: &mut Self, action, _, cx| match action {
                RemoteDesktopAction::RdpWheel { buttons, vertical, units, .. } => view.wheels.push((buttons, vertical, units)),
                RemoteDesktopAction::KeyPress { keysym, pressed } => view.trace.push(Edge::Key(keysym, pressed)),
                RemoteDesktopAction::PointerEvent { x, y, buttons } => {
                    if buttons != 0 { view.trace.push(Edge::Pointer(buttons)); }
                    remember_pointer(view.id, x, y, cx);
                    view.pointers.push((x, y, buttons));
                }
                RemoteDesktopAction::AttachScreenToAi { session_id, crop: Some(rect) } => {
                    assert_eq!(session_id, ID);
                    view.images.push(encoded_snip(&view.ruler, rect));
                }
                _ => {}
            }, cx,
        ))
        .when(state.is_fullscreen, |pane| pane.child(fullscreen::floating(
            self.id.into(), div().w(px(200.)).h(px(40.)), &state,
        )))
    }
}

#[::core::prelude::v1::test]
fn overlay_drag_encodes_exact_ruler_pixels() {
    let app = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, std::sync::Arc::new(NoopTextSystem));
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let tokens = crate::theme::init_appearance(cx).read(cx).tokens();
        let bgra = image::RgbaImage::from_fn(2048,1024, |x,y| image::Rgba([((x>>8)*4+(y>>8)) as u8,y as u8,x as u8,255]));
        let ruler = RenderImage::new(vec![image::Frame::new(bgra)]);
        ensure_session_ui(ID,HostProtocol::Rdp,"",None,cx);
        mutate_session_ui(ID,cx,|s| {
            s.canvas_bounds.set(Bounds::new(point(px(0.),px(0.)),size(px(512.),px(320.))));
            s.scaling_mode = ScalingMode::Fit;
            s.snip_open = true;
        });
        gpui_kit::open_window(WindowOptions::default(),cx,|_,cx|cx.new(|_|Overlay { id: ID, protocol: HostProtocol::Rdp, tokens,ruler,images:vec![],trace:vec![],pointers:vec![],wheels:vec![] })).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle,&app);
    ui.run_until_parked();
    ui.update(|w,cx|w.render_frame(cx));
    let cancel = ui.debug_bounds("rd-snip-cancel-btn").unwrap().center();
    let check_resume = |ui: &mut VisualTestContext| {
        ui.update(|w,cx| {
            assert!(view.read(cx).pointers.is_empty(), "pointer leaked during snip: {:?}", view.read(cx).pointers);
            w.render_frame(cx);
        });
        ui.simulate_event(MouseMoveEvent { position: point(px(150.), px(90.)), ..Default::default() });
        ui.update(|_,cx| view.update(cx, |v,_| {
            assert_eq!(v.pointers.last(), Some(&(600, 232, 0)));
            v.pointers.clear();
        }));
    };
    ui.simulate_event(MouseMoveEvent { position: point(px(100.), px(200.)), ..Default::default() });
    ui.simulate_event(MouseMoveEvent{position:cancel,..Default::default()});
    ui.simulate_event(MouseDownEvent{position:cancel,button:MouseButton::Left,click_count:1,..Default::default()});
    ui.simulate_event(MouseUpEvent{position:cancel,button:MouseButton::Left,click_count:1,..Default::default()});
    ui.run_until_parked();
    check_resume(&mut ui);
    ui.update(|w,cx| {
        let s = ensure_session_ui(ID,HostProtocol::Rdp,"",None,cx);
        assert!(!s.snip_open && s.snip_drag_start.is_none() && s.snip_drag_current.is_none());
        assert!(view.read(cx).images.is_empty());
        mutate_session_ui(ID,cx,|s|s.snip_open=true);
        view.update(cx,|_,cx|cx.notify());
        w.render_frame(cx);
    });
    // Fit leaves 32 logical pixels above the image. Reverse drag at 4:1,
    // crossing both low-byte boundaries with odd, non-permille edges.
    ui.update(|w,cx|w.drag(point(px(286.5),px(176.5)),point(px(249.25),px(151.75)),cx));
    ui.run_until_parked();
    check_resume(&mut ui);
    ui.read(|cx| {
        let images=&view.read(cx).images;
        assert_eq!(images.len(),1);
        let decoded=image::load_from_memory_with_format(&images[0],image::ImageFormat::Png).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(),(149,99));
        for (x,y,pixel) in decoded.enumerate_pixels() {
            let (col,row)=(997+x,479+y);
            assert_eq!(pixel.0,[col as u8,row as u8,(col/256*4+row/256) as u8],"{x},{y}");
        }
    });
    // The overlay ends at x=512, inside the test window. Release past its right edge.
    let start = point(px(487.), px(57.));
    let end = point(px(530.), px(20.));
    for blur in [true, false] {
        ui.update(|w, cx| {
            mutate_session_ui(ID, cx, |s| s.snip_open = true);
            view.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
        });
        ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
        ui.simulate_event(MouseDownEvent { position: start, button: MouseButton::Left, click_count: 1, ..Default::default() });
        if blur {
            ui.update(|_, cx| { mutate_session_ui(ID, cx, |s| { s.release_inputs(false); }); });
        }
        ui.simulate_event(MouseMoveEvent { position: end, pressed_button: Some(MouseButton::Left), ..Default::default() });
        for _ in 0..2 {
            ui.simulate_event(MouseUpEvent { position: end, button: MouseButton::Left, click_count: 1, ..Default::default() });
        }
        ui.run_until_parked();
        ui.update(|_, cx| {
            let s = ensure_session_ui(ID, HostProtocol::Rdp, "", None, cx);
            assert!(!s.snip_open && s.snip_drag_start.is_none() && s.snip_drag_current.is_none());
            assert_eq!(view.read(cx).images.len(), if blur { 1 } else { 2 });
        });
    }
    ui.read(|cx| {
        let crop = image::load_from_memory(&view.read(cx).images[1]).unwrap().to_rgb8();
        assert_eq!(crop.dimensions(), (100, 100));
        assert_eq!(crop.get_pixel(0, 0).0, [156, 0, 28]);
        assert_eq!(crop.get_pixel(99, 99).0, [255, 99, 28]);
    });
    ui.update(|w,cx|{
        mutate_session_ui(ID,cx,|s|s.snip_open=true);
        view.update(cx,|_,cx|cx.notify());
        w.render_frame(cx);
    });
    ui.simulate_mouse_down(start,MouseButton::Right,Default::default());
    ui.simulate_mouse_up(start,MouseButton::Right,Default::default());
    ui.update(|_,cx|{
        assert!(!ensure_session_ui(ID,HostProtocol::Rdp,"",None,cx).snip_open);
        assert_eq!(view.read(cx).images.len(),2);
    });
}

fn with_drag_canvas(id: &'static str, mut check: impl FnMut(&mut VisualTestContext, Entity<Overlay>, HostProtocol)) {
    for protocol in [HostProtocol::Vnc, HostProtocol::Rdp] {
        let app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0), None, std::sync::Arc::new(NoopTextSystem),
        );
        let (handle, view) = app.update(|cx| {
            gpui_kit::init(cx);
            let tokens = crate::theme::init_appearance(cx).read(cx).tokens();
            ensure_session_ui(id, protocol.clone(), "", None, cx);
            mutate_session_ui(id, cx, |s| {
                s.canvas_bounds.set(Bounds::new(point(px(0.), px(0.)), size(px(512.), px(320.))));
                s.scaling_mode = ScalingMode::Fit;
            });
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Overlay {
                id,
                protocol: protocol.clone(),
                tokens,
                ruler: RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]),
                images: vec![],
                trace: vec![],
                pointers: vec![],
                wheels: vec![],
            })).unwrap()
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        check(&mut ui, view, protocol);
    }
}

#[::core::prelude::v1::test]
fn floating_toolbar_blocks_remote_input_only_inside_the_pill() {
    with_drag_canvas(ID, |ui, view, _| {
        ui.update(|w, cx| {
            mutate_session_ui(ID, cx, |s| {
                s.is_fullscreen = true;
                s.fullscreen_pinned = true;
            });
            view.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
        });
        // The 200 px pill starts at x=156. Fit leaves 32 px above the image.
        for (x, remote) in [(155., true), (157., false), (355., false), (357., true)] {
            let pos = point(px(x), px(36.));
            ui.simulate_mouse_move(pos, None, Default::default());
            ui.simulate_mouse_down(pos, MouseButton::Left, Default::default());
            ui.simulate_mouse_up(pos, MouseButton::Left, Default::default());
            ui.update(|_, cx| view.update(cx, |v, _| {
                assert_eq!(!v.pointers.is_empty(), remote, "x={x}");
                assert_eq!(v.trace.contains(&Edge::Pointer(1)), remote, "x={x}");
                v.pointers.clear();
                v.trace.clear();
            }));
        }
    });
}

#[::core::prelude::v1::test]
fn drag_releases_outside_canvas_at_last_remote_position() {
    with_drag_canvas(ID, |ui, view, _| {
        let start = point(px(150.), px(90.));
        let inside = point(px(230.), px(110.));
        let outside = point(px(530.), px(100.));
        for (button, mask) in [(MouseButton::Left, 1), (MouseButton::Middle, 2), (MouseButton::Right, 4)] {
            ui.simulate_mouse_down(start, button, Default::default());
            ui.simulate_event(MouseMoveEvent { position: inside, pressed_button: Some(button), ..Default::default() });
            ui.update(|_, cx| view.update(cx, |v, _| {
                assert_eq!(v.pointers.last(), Some(&(920, 312, mask)));
                v.pointers.clear();
            }));
            for _ in 0..2 {
                ui.simulate_event(MouseUpEvent { position: outside, button, click_count: 1, ..Default::default() });
            }
            ui.read(|cx| assert_eq!(view.read(cx).pointers, [(920, 312, 0)]));
            // A release outside the window may be missed entirely.
            ui.simulate_mouse_down(start, button, Default::default());
            ui.simulate_event(MouseMoveEvent { position: inside, ..Default::default() });
            ui.read(|cx| assert_eq!(view.read(cx).pointers.last(), Some(&(920, 312, 0))));
        }
    });
}

#[::core::prelude::v1::test]
fn wheel_during_drag_preserves_buttons_and_vnc_trackpad_ticks() {
    with_drag_canvas(ID, |ui, view, protocol| {
        let position = point(px(150.), px(90.));
        ui.simulate_mouse_down(position, MouseButton::Left, Default::default());
        let mut scroll = |delta, expected: &[u8]| {
            ui.update(|_, cx| view.update(cx, |v, _| v.pointers.clear()));
            ui.simulate_event(ScrollEvent { position, delta, ..Default::default() });
            ui.read(|cx| {
                let buttons: Vec<_> = view.read(cx).pointers.iter().map(|p| p.2).collect();
                assert_eq!(buttons, expected);
            });
        };
        let pixels = |x, y| ScrollDelta::Pixels(point(px(x), px(y)));
        if protocol == HostProtocol::Vnc {
            scroll(pixels(0., 16.), &[]);
            scroll(pixels(0., 16.), &[]);
            scroll(pixels(0., 10.), &[9, 1]);
            scroll(pixels(-30., -88.), &[17, 1, 17, 1]);
            scroll(pixels(85., -40.), &[33, 1, 33, 1]);
            scroll(pixels(35., 0.), &[33, 1]);
            scroll(ScrollDelta::Lines(point(-1., 0.)), &[65, 1]);
            scroll(pixels(0., -300.), &[17, 1, 17, 1, 17, 1, 17, 1, 17, 1]);
        } else {
            for (delta, vertical, units) in [
                (ScrollDelta::Lines(point(0., 1.)), true, 50),
                (ScrollDelta::Lines(point(-1., 0.)), false, 50),
                (ScrollDelta::Lines(point(0., -3.)), true, -150),
                (pixels(-14.5, -2.), false, 15),
                (pixels(0., -13.8), true, -14),
                (pixels(0., 0.2), true, 1),
                (pixels(400., 0.), false, -120),
                (pixels(-8., -8.), true, -8),
            ] {
                ui.simulate_event(ScrollEvent { position, delta, ..Default::default() });
                ui.update(|_, cx| view.update(cx, |v, _| {
                    assert_eq!(std::mem::take(&mut v.wheels), [(1, vertical, units)]);
                }));
            }
        }
        ui.simulate_mouse_up(position, MouseButton::Left, Default::default());
        ui.read(|cx| assert_eq!(view.read(cx).pointers.last().unwrap().2, 0));
    });
}

#[derive(Debug, PartialEq, Eq)]
enum Edge {
    Key(u32, bool),
    Pointer(u8),
}

#[::core::prelude::v1::test]
fn modifier_click_order_4922() {
    use Edge::*;
    const SESSION: &str = "modifier-click-4922";
    with_drag_canvas(SESSION, |ui, view, protocol| {
        let (ctrl, shift) = if protocol == HostProtocol::Rdp { (0x1d, 0x2a) } else { (0xffe3, 0xffe1) };
        let start = point(px(100.), px(90.));
        let end = point(px(320.), px(190.));
        let none = Modifiers::default();
        let flags = |modifiers| ModifiersChangedEvent { modifiers, capslock: Default::default() };
        for case in ["normal", "ctrl-shift", "refocus", "missing-flags", "takeover", "stale"] {
            ui.simulate_mouse_move(start, None, none);
            ui.simulate_mouse_down(start, MouseButton::Left, none);
            ui.simulate_mouse_up(start, MouseButton::Left, none);
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(desktop_canvas_focus(SESSION, cx).unwrap().is_focused(w));
                view.update(cx, |v, _| v.trace.clear());
                if case == "refocus" {
                    w.blur(cx);
                    w.render_frame(cx);
                }
            });
            let held = Modifiers { shift: true, control: case == "ctrl-shift", ..none };
            if case == "takeover" {
                set_ai_control_state(SESSION, RemoteDesktopAiControlState {
                    ai_controlling: true, ..Default::default()
                });
            }
            if case != "missing-flags" {
                ui.simulate_event(flags(held));
                ui.simulate_event(flags(held));
            }
            let click = if case == "stale" { none } else { held };
            ui.simulate_mouse_move(end, None, click);
            ui.simulate_mouse_down(end, MouseButton::Left, click);
            ui.simulate_mouse_up(end, MouseButton::Left, click);
            ui.simulate_event(flags(none));
            ui.simulate_event(flags(none));
            ui.run_until_parked();
            if case == "takeover" {
                assert!(!get_ai_control_state(SESSION).ai_controlling);
            }
            let mut expected = vec![];
            if held.control { expected.push(Key(ctrl, true)); }
            if matches!(case, "takeover" | "stale") {
                expected.extend([Key(shift, true), Key(shift, false)]);
            }
            if click.shift { expected.push(Key(shift, true)); }
            expected.push(Pointer(1));
            if held.control { expected.push(Key(ctrl, false)); }
            if click.shift { expected.push(Key(shift, false)); }
            ui.read(|cx| {
                assert_eq!(view.read(cx).trace, expected, "{protocol:?} {case}");
                assert!(!remote_key_held(SESSION, shift, cx) && !remote_key_held(SESSION, ctrl, cx));
            });
        }
    });
}
