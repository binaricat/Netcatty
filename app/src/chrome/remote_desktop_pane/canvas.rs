use super::*;
mod cursor;
#[cfg(windows)]
mod windows_pointer;

fn is_sync_lock(key: &str) -> bool {
    (cfg!(any(windows, target_os = "macos")) && key.eq_ignore_ascii_case("capslock"))
        || (cfg!(windows) && (key.eq_ignore_ascii_case("numlock") || key.eq_ignore_ascii_case("scrolllock")))
}

pub(super) fn render_toolbar_divider(color: Hsla) -> impl IntoElement {
    div()
        .w(px(1.0))
        .h(px(14.0))
        .mx(px(2.0))
        .flex_shrink_0()
        .bg(color)
}

// ============================================================================
// Canvas, Input Handling & Overlays (`RdpCanvasView` / `VncCanvasView` / Overlays)
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn render_remote_desktop_canvas<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    status: SessionStatus,
    distro: Option<&str>,
    host_title: &str,
    hostname: &str,
    port: u16,
    endpoint_label: &str,
    pane_width: f32,
    last_error: Option<&str>,
    fb_dims: (u16, u16),
    session_ui: &RemoteDesktopSessionUi,
    ai_state: &RemoteDesktopAiControlState,
    live_frame: Option<Arc<DesktopSurface>>,
    pending_cert: Option<&PendingCertificatePrompt>,
    previous_fingerprint: Option<&str>,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let spec = remote_desktop_canvas_spec(status);
    let (fb_w, fb_h) = fb_dims;
    let mode = session_ui.scaling_mode;
    let viewport=monitors::viewport(&session_ui.monitors,session_ui.active_monitor_index,fb_dims);
    let view=viewport.unwrap_or(MonitorVirtualRect{left:0,top:0,width:fb_w.into(),height:fb_h.into()});
    let view_dims=(view.width as u16,view.height as u16);
    let high_dpi=session_ui.high_dpi;
    let layout_selected=session_ui.layout_selected;
    let multi=session_ui.multi_monitor_mode;
    let requested=session_ui.requested_monitors.clone();
    // A pane-local prompt can receive bubbled input over the canvas.
    let view_only = session_ui.view_only || session_ui.auth_dialog_open || pending_cert.is_some();
    let snipping = session_ui.snip_open && status == SessionStatus::Connected;
    let map_cmd_to_ctrl = session_ui.map_cmd_to_ctrl;
    let keys_grabbed = session_ui.grab.active();

    let initial_display = session_ui.initial_display.clone();
    let bounds_canvas = Rc::clone(&session_ui.canvas_bounds);
    let bounds_down_l = Rc::clone(&session_ui.canvas_bounds);
    let bounds_up_l = Rc::clone(&session_ui.canvas_bounds);
    let bounds_down_m = Rc::clone(&session_ui.canvas_bounds);
    let bounds_up_m = Rc::clone(&session_ui.canvas_bounds);
    let bounds_down_r = Rc::clone(&session_ui.canvas_bounds);
    let bounds_up_r = Rc::clone(&session_ui.canvas_bounds);
    let bounds_move = Rc::clone(&session_ui.canvas_bounds);
    let bounds_wheel = Rc::clone(&session_ui.canvas_bounds);

    let mask_down_l = Rc::clone(&session_ui.buttons_mask);
    let mask_up_l = Rc::clone(&session_ui.buttons_mask);
    let mask_down_m = Rc::clone(&session_ui.buttons_mask);
    let mask_up_m = Rc::clone(&session_ui.buttons_mask);
    let mask_down_r = Rc::clone(&session_ui.buttons_mask);
    let mask_up_r = Rc::clone(&session_ui.buttons_mask);
    let mask_move = Rc::clone(&session_ui.buttons_mask);
    let mask_wheel = Rc::clone(&session_ui.buttons_mask);
    let wheel_acc_y = Rc::clone(&session_ui.wheel_accum_y);
    let wheel_acc_x = Rc::clone(&session_ui.wheel_accum_x);

    let sid_down_l = session_id.to_string();
    let sid_down_m = session_id.to_string();
    let sid_down_r = session_id.to_string();
    let sid_wheel = session_id.to_string();
    let sid_kd = session_id.to_string();
    let sid_ku = session_id.to_string();

    let on_down_l = on_action.clone();
    let on_up_l = on_action.clone();
    let on_down_m = on_action.clone();
    let on_up_m = on_action.clone();
    let on_down_r = on_action.clone();
    let on_up_r = on_action.clone();
    let on_move = on_action.clone();
    let on_wheel = on_action.clone();
    let on_kd = on_action.clone();
    let on_ku = on_action.clone();
    let on_conn_cancel = on_action.clone();
    let on_disc_action = on_action.clone();
    let on_cert_action = on_action.clone();
    let on_ai_preempt = on_action.clone();

    let map_pt = move |pos: Point<Pixels>, b: Bounds<Pixels>| -> Option<(u16, u16)> {
        let px_x: f32 = pos.x.into();
        let px_y: f32 = pos.y.into();
        let ox: f32 = b.origin.x.into();
        let oy: f32 = b.origin.y.into();
        let bw: f32 = b.size.width.into();
        let bh: f32 = b.size.height.into();
        map_pointer_to_remote_framebuffer(px_x, px_y, ox, oy, bw, bh, view_dims.0, view_dims.1, mode)
            .map(|(x,y)|(x+view.left as u16,y+view.top as u16))
    };

    let canvas_focus = session_ui
        .canvas_focus
        .clone()
        .unwrap_or_else(|| cx.focus_handle());
    let canvas_focus_l = canvas_focus.clone();
    let canvas_focus_m = canvas_focus.clone();
    let canvas_focus_r = canvas_focus.clone();
    let snip_action = on_action.clone();
    let canvas_bounds_snap = session_ui.canvas_bounds.get();
    let layout_request=session_ui.last_layout_request.clone();
    let vnc = protocol == HostProtocol::Vnc;
    let can_resize = !vnc || (session_ui.supports_dynamic_resize && !session_ui.view_only);
    let pending = session_ui.pending_vnc_resize.clone();
    let layout_id = session_id.to_owned();
    let layout_view=cx.weak_entity();
    let resize_action=on_action.clone();
    let allow_auto_clipboard_push = session_ui.should_push_local_clipboard(false);
    let modifiers_view=on_action.clone();
    let modifiers_tab=session_id.to_owned();
    let modifiers_focus=canvas_focus.clone();
    let focus_clip=on_action.clone();
    let drop_files = on_action.clone();

    // An outside mouse-up runs in capture phase. Release only the button
    // owned by this drag, without moving the remote pointer into a corner.
    let sid_outside = session_id.to_string();
    let send_outside = on_action.clone();
    let release_outside = move |v: &mut V, ev: &MouseUpEvent, w: &mut Window, cx: &mut Context<V>| {
        let bit = match ev.button {
            MouseButton::Left => 1,
            MouseButton::Middle => 2,
            MouseButton::Right => 4,
            _ => return,
        };
        let Some(state) = cx.try_global::<RemoteDesktopUiGlobal>()
            .and_then(|g| g.sessions.get(&sid_outside)) else { return };
        let held = state.buttons_mask.get();
        if held & bit == 0 { return; }
        let buttons = held & !bit;
        state.buttons_mask.set(buttons);
        if let Some((x, y)) = state.last_pointer {
            send_outside(v, RemoteDesktopAction::PointerEvent { x, y, buttons }, w, cx);
        }
    };


    let remote_cursor = session_ui.remote_cursor.clone().filter(|_| {
        vnc && session_ui.show_remote_cursor && !snipping && session_ui.open_popover.is_none()
    });
    let hide_pointer = cfg!(windows) && protocol == HostProtocol::Rdp && session_ui.rdp_pointer_hidden
        && !view_only && !snipping && session_ui.open_popover.is_none();
    let track_cursor = remote_cursor.is_some() || hide_pointer;
    let base = div()
        .id("remote-desktop-canvas-area")
        .debug_selector(|| "remote-desktop-canvas-area".into())
        .when(track_cursor, |el| el.on_hover(|_, w, _| w.refresh()))
        .key_context("RemoteDesktopCanvas")
        .when(protocol == HostProtocol::Rdp && session_ui.clipboard_files_enabled && !view_only
            && !snipping && status == SessionStatus::Connected, |surface| {
            surface.on_drop(cx.listener(move |v, files: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                drop_files(v, RemoteDesktopAction::OfferClipboardFiles(Some(files.0.to_vec())), w, cx);
            }))
        })
        .track_focus(&canvas_focus)
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(rgb(spec.framebuffer_bg_hex))
        .overflow_hidden()
        // Live canvas bounds capture for exact `map_viewport_to_framebuffer` mapping
        .child(
            canvas(
                move |bounds, window, cx| {
                    bounds_canvas.set(bounds);
                    if !vnc && bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                        if let Some(tx) = initial_display.take() {
                            let dpi = if high_dpi { window.scale_factor() } else { 1. };
                            let _ = tx.try_send(monitors::initial(bounds.size.width.as_f32(), bounds.size.height.as_f32(), dpi));
                        }
                    }
                    if !can_resize || status != SessionStatus::Connected ||
                       (mode != ScalingMode::DynamicResize && !(layout_selected && !vnc)) {
                        layout_request.set(None);
                        pending.set(None);
                        requested.borrow_mut().clear();
                        return;
                    }
                    let request = if vnc {
                        let width=bounds.size.width.as_f32().floor().clamp(320.,8192.) as u16;
                        let height=bounds.size.height.as_f32().floor().clamp(240.,8192.) as u16;
                        if width.abs_diff(fb_w) <= 8 && height.abs_diff(fb_h) <= 8 {
                            layout_request.set(None);
                            pending.set(None);
                            return;
                        }
                        if layout_request.replace(Some((width,height))) == Some((width,height)) {return;}
                        RemoteDesktopAction::VncAutoResize(layout_id.clone(),width,height)
                    }else{
                        let scale=if high_dpi {window.scale_factor()}else{1.};
                        let entries=if multi!=RdpMultiMonitorMode::Single || mode!=ScalingMode::DynamicResize {
                            monitors::layout(multi,bounds.size,scale,cx)
                        }else{
                            vec![monitors::dynamic(bounds.size.width.as_f32(),bounds.size.height.as_f32(),scale)]
                        };
                        if *requested.borrow()==entries{return;}
                        let close=entries.len()==1 && entries[0].width.abs_diff(fb_w.into())<=8
                            && entries[0].height.abs_diff(fb_h.into())<=8
                            && requested.borrow().first().is_some_and(|old|old.scale_factor==entries[0].scale_factor);
                        *requested.borrow_mut()=entries.clone();
                        if close {pending.set(None); return;}
                        RemoteDesktopAction::SetLayout(layout_id.clone(),entries)
                    };
                    // A new layout or closing the session supersedes the previous resize.
                    let stamp = Instant::now();
                    pending.set(Some(stamp));
                    let timer = cx.background_executor().timer(Duration::from_millis(if vnc {250}else{200}));
                    window.spawn(cx, async move |cx| {
                        timer.await;
                        let _ = cx.update(|w,cx| {
                            if pending.get() != Some(stamp) {
                                return;
                            }
                            pending.set(None);
                            if get_live_settings(&layout_id).is_some_and(|s| if vnc {!s.view_only && s.scaling_mode==ScalingMode::DynamicResize} else {s.multi_monitor_mode==multi && s.high_dpi==high_dpi && s.scaling_mode==mode}) {
                                let _ = layout_view.update(cx, |v,cx| resize_action(v,request,w,cx));
                            }
                        });
                    }).detach();
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .when(!snipping, |canvas| canvas
        // Left mouse button (bit 0 = 1) with focus acquisition, bitmask preservation & AI human preemption
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if allow_auto_clipboard_push && !canvas_focus_l.is_focused(w) {
                    focus_clip(v,RemoteDesktopAction::SyncClipboardOnFocus,w,cx);
                }
                w.focus(&canvas_focus_l, cx);
                if preempt_remote_desktop_control(&sid_down_l, "pointer") {
                    release_all_inputs(&sid_down_l, v, w, cx, &on_down_l);
                    cx.notify();
                }
                if view_only {
                    return;
                }
                let next = mask_down_l.get() | 1;
                mask_down_l.set(next);
                if let Some((x, y)) = map_pt(ev.position, bounds_down_l.get()) {
                    if canvas_focus_l.is_focused(w) {
                        for action in reconcile_canvas_modifiers(&sid_down_l, ev.modifiers, cx) {
                            on_down_l(v, action, w, cx);
                        }
                    }
                    on_down_l(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |v, ev: &MouseUpEvent, w, cx| {
                let next = mask_up_l.get() & !1;
                mask_up_l.set(next);
                if view_only {
                    return;
                }
                if let Some((x, y)) = map_pt(ev.position, bounds_up_l.get()) {
                    on_up_l(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        // Middle mouse button (bit 1 = 2) (`rdplug-048` / `rdplug-061`)
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                w.focus(&canvas_focus_m, cx);
                if preempt_remote_desktop_control(&sid_down_m, "pointer") {
                    release_all_inputs(&sid_down_m, v, w, cx, &on_down_m);
                    cx.notify();
                }
                if view_only {
                    return;
                }
                let next = mask_down_m.get() | 2;
                mask_down_m.set(next);
                if let Some((x, y)) = map_pt(ev.position, bounds_down_m.get()) {
                    if canvas_focus_m.is_focused(w) {
                        for action in reconcile_canvas_modifiers(&sid_down_m, ev.modifiers, cx) {
                            on_down_m(v, action, w, cx);
                        }
                    }
                    on_down_m(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(move |v, ev: &MouseUpEvent, w, cx| {
                let next = mask_up_m.get() & !2;
                mask_up_m.set(next);
                if view_only {
                    return;
                }
                if let Some((x, y)) = map_pt(ev.position, bounds_up_m.get()) {
                    on_up_m(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        // Right mouse button (bit 2 = 4)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |v, ev: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                w.focus(&canvas_focus_r, cx);
                if preempt_remote_desktop_control(&sid_down_r, "pointer") {
                    release_all_inputs(&sid_down_r, v, w, cx, &on_down_r);
                    cx.notify();
                }
                if view_only {
                    return;
                }
                let next = mask_down_r.get() | 4;
                mask_down_r.set(next);
                if let Some((x, y)) = map_pt(ev.position, bounds_down_r.get()) {
                    if canvas_focus_r.is_focused(w) {
                        for action in reconcile_canvas_modifiers(&sid_down_r, ev.modifiers, cx) {
                            on_down_r(v, action, w, cx);
                        }
                    }
                    on_down_r(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(move |v, ev: &MouseUpEvent, w, cx| {
                let next = mask_up_r.get() & !4;
                mask_up_r.set(next);
                if view_only {
                    return;
                }
                if let Some((x, y)) = map_pt(ev.position, bounds_up_r.get()) {
                    on_up_r(v, RemoteDesktopAction::PointerEvent { x, y, buttons: next }, w, cx);
                }
            }),
        )
        .on_mouse_up_out(MouseButton::Left, cx.listener(release_outside.clone()))
        .on_mouse_up_out(MouseButton::Middle, cx.listener(release_outside.clone()))
        .on_mouse_up_out(MouseButton::Right, cx.listener(release_outside))
        .on_mouse_move(cx.listener(move |v, ev: &MouseMoveEvent, w, cx| {
            if track_cursor { w.refresh(); }
            if view_only {
                return;
            }
            if let Some((x, y)) = map_pt(ev.position, bounds_move.get()) {
                // The OS may deliver no mouse-up at all after leaving the window.
                if ev.pressed_button.is_none() {
                    mask_move.set(0);
                }
                let buttons = mask_move.get();
                on_move(v, RemoteDesktopAction::PointerEvent { x, y, buttons }, w, cx);
            }
        }))
        // RDP sends rotations directly. VNC emits paired button events.
        .on_scroll(cx.listener(move |v, ev: &ScrollEvent, w, cx| {
            if preempt_remote_desktop_control(&sid_wheel, "wheel") {
                release_all_inputs(&sid_wheel, v, w, cx, &on_wheel);
                cx.notify();
            }
            if view_only {
                return;
            }
            if let Some((x, y)) = map_pt(ev.position, bounds_wheel.get()) {
                let delta = ev.delta.pixel_delta(px(1.));
                let dy: f32 = delta.y.into();
                let dx: f32 = delta.x.into();
                let vertical = dy.abs() >= dx.abs();
                let (amount, accum) = if vertical { (dy, &wheel_acc_y) } else { (dx, &wheel_acc_x) };
                if !amount.is_finite() || amount == 0. { return; }
                let held = mask_wheel.get();
                if !vnc {
                    // DOM delta signs are opposite to GPUI. IronRDP's web
                    // adapter converts one line to 50 rotation units.
                    let raw = if vertical { amount } else { -amount };
                    let units = if ev.delta.precise() {
                        raw.signum() * raw.abs().round().clamp(1., 120.)
                    } else {
                        (raw + 0.5).floor() * 50.
                    } as i16;
                    if units != 0 {
                        on_wheel(v, RemoteDesktopAction::RdpWheel {
                            x, y, buttons: held, vertical, units,
                        }, w, cx);
                    }
                    return;
                }
                let ticks = if ev.delta.precise() {
                    let total = accum.get() + amount;
                    accum.set(total % REMOTE_DESKTOP_WHEEL_THRESHOLD_PX);
                    (total / REMOTE_DESKTOP_WHEEL_THRESHOLD_PX).trunc().clamp(-5., 5.)
                } else {
                    amount.signum()
                };
                let bit = if vertical {
                    if ticks > 0. { 8 } else { 16 }
                } else if ticks > 0. { 32 } else { 64 };
                for _ in 0..ticks.abs() as u8 {
                    on_wheel(v, RemoteDesktopAction::PointerEvent { x, y, buttons: held | bit }, w, cx);
                    on_wheel(v, RemoteDesktopAction::PointerEvent { x, y, buttons: held }, w, cx);
                }
            }
        }))
        )
        .on_modifiers_changed(cx.listener(move |v, event: &ModifiersChangedEvent, w, cx| {
            if view_only || !modifiers_focus.is_focused(w) {
                return;
            }
            let m = event.modifiers;
            if !vnc && status == SessionStatus::Connected && !(m.control || m.alt || m.platform) {
                if let Some(action) = sync_canvas_locks(&modifiers_tab, w, cx) {
                    modifiers_view(v, action, w, cx);
                }
            }
            for action in reconcile_canvas_modifiers(&modifiers_tab, event.modifiers, cx) {
                modifiers_view(v, action, w, cx);
            }
        }))
        // Bidirectional keyboard input: BOTH `on_key_down` (pressed: true) AND `on_key_up` (pressed: false)!
        .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, w, cx| {
            if preempt_remote_desktop_control(&sid_kd, "keydown") {
                release_all_inputs(&sid_kd, v, w, cx, &on_kd);
                cx.notify();
            }
            if view_only {
                return;
            }
            let m = ev.keystroke.modifiers;
            if !vnc && status == SessionStatus::Connected {
                let lock = is_sync_lock(&ev.keystroke.key);
                if !lock || !(m.control || m.alt || m.platform) {
                    if let Some(action) = sync_canvas_locks(&sid_kd, w, cx) {
                        on_kd(v, action, w, cx);
                    }
                    // Bare lock keys use Synchronize only. Sending their scan
                    // codes too would toggle the state a second time.
                    if lock { return; }
                }
            }
            if allow_auto_clipboard_push && (m.control || m.platform) && ev.keystroke.key.eq_ignore_ascii_case("v") {
                on_kd(v, RemoteDesktopAction::SyncClipboardOnFocus, w, cx);
            }
            if keys_grabbed
                && is_remote_desktop_grab_release_chord(
                    m.control,
                    m.alt,
                    m.shift,
                    m.platform,
                    ev.keystroke.key.as_str(),
                )
            {
                mutate_session_ui(&sid_kd, cx, |s| s.grab = KeyboardGrab::Local);
                release_all_inputs(&sid_kd, v, w, cx, &on_kd);
                cx.notify();
                return;
            }
            if keys_grabbed && ev.keystroke.key.eq_ignore_ascii_case("altright") {
                let mut released = false;
                let now = Instant::now();
                mutate_session_ui(&sid_kd, cx, |s| {
                    if let Some(prev) = s.last_alt_right_tap {
                        if now.duration_since(prev)
                            < Duration::from_millis(REMOTE_DESKTOP_ALT_RIGHT_RELEASE_WINDOW_MS as u64)
                        {
                            s.grab = KeyboardGrab::Local;
                            s.last_alt_right_tap = None;
                            released = true;
                            return;
                        }
                    }
                    s.last_alt_right_tap = Some(now);
                });
                if released {
                    release_all_inputs(&sid_kd, v, w, cx, &on_kd);
                    cx.notify();
                    return;
                }
            }
            if let Some(mut code) = resolve_keystroke_wire_code(
                protocol,
                ev.keystroke.key.as_str(),
                ev.keystroke.key_char.as_deref(),
                m.shift,
                m.platform,
                map_cmd_to_ctrl,
                keys_grabbed,
            ) {
                mutate_session_ui(&sid_kd, cx, |s| {
                    if protocol == HostProtocol::Vnc {
                        code = s.press_vnc_key(&ev.keystroke.key, code);
                    } else {
                        s.pressed_keys.insert(code);
                    }
                });
                on_kd(
                    v,
                    RemoteDesktopAction::KeyPress {
                        keysym: code,
                        pressed: true,
                    },
                    w,
                    cx,
                );
            }
        }))
        .on_key_up(cx.listener(move |v, ev: &KeyUpEvent, w, cx| {
            if view_only {
                return;
            }
            let m = ev.keystroke.modifiers;
            let mut release = None;
            if protocol == HostProtocol::Vnc {
                mutate_session_ui(&sid_ku, cx, |s| {
                    release = s.release_vnc_key(&ev.keystroke.key);
                });
            } else {
                release = resolve_keystroke_wire_code(
                    protocol,
                    ev.keystroke.key.as_str(),
                    ev.keystroke.key_char.as_deref(),
                    m.shift,
                    m.platform,
                    map_cmd_to_ctrl,
                    keys_grabbed,
                );
                if let Some(code) = release {
                    // Only a modified lock-key chord has a press to release.
                    if is_sync_lock(&ev.keystroke.key) && !remote_key_held(&sid_ku, code, cx) {
                        if status == SessionStatus::Connected {
                            if let Some(action) = sync_canvas_locks(&sid_ku, w, cx) {
                                on_ku(v, action, w, cx);
                            }
                        }
                        return;
                    }
                    mutate_session_ui(&sid_ku, cx, |s| {
                        s.pressed_keys.remove(&code);
                    });
                }
            }
            if let Some(code) = release {
                on_ku(
                    v,
                    RemoteDesktopAction::KeyPress {
                        keysym: code,
                        pressed: false,
                    },
                    w,
                    cx,
                );
            }
        }));

    let with_content = match spec.kind {
        RemoteDesktopCanvasKind::Framebuffer => base.when_some(live_frame, |this, frame| {
            #[cfg(windows)]
            let this = this.when(hide_pointer, |el| {
                let id = SharedString::from(format!("rdp-pointer-{session_id}"));
                el.child(canvas(
                    |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hit, w, cx| {
                        // Keyboard modality suppresses GPUI hover styling, not the
                        // pointer. Use the current frame's hit list under occluders.
                        let over_canvas = hit.is_hovered(w)
                            || (w.last_input_was_keyboard() && hit.should_handle_scroll(w));
                        if over_canvas && map_pt(w.mouse_position(), bounds).is_some() {
                            windows_pointer::hide(id, w, cx);
                        }
                    },
                ).absolute().inset_0())
            });
            this.child(tiles::DesktopCanvas {
                id: SharedString::from(format!("desktop-frame-{session_id}")),
                frame,
                viewport,
                mode,
            }).when_some(remote_cursor, |el, cursor| {
                el.child(cursor::CursorLayer {
                    id: SharedString::from(format!("desktop-cursor-{session_id}")),
                    cursor,
                    mode,
                    viewport: view,
                })
            })
        }),
        RemoteDesktopCanvasKind::ConnectingOverlay => {
            if session_ui.auth_dialog_open || pending_cert.is_some() {
                base
            } else {
                base.child(render_connecting_overlay(
                    tokens,
                    ui_tokens,
                    session_id,
                    protocol,
                    distro,
                    host_title,
                    endpoint_label,
                    session_ui.tunneled,
                    &session_ui.stage_message,
                    on_conn_cancel,
                    cx,
                ))
            }
        }
        RemoteDesktopCanvasKind::DisconnectedOverlay => {
            if session_ui.auth_dialog_open || pending_cert.is_some() {
                base
            } else {
                base.child(render_disconnected_overlay(
                    tokens,
                    ui_tokens,
                    session_id,
                    protocol,
                    distro,
                    host_title,
                    endpoint_label,
                    pane_width,
                    last_error,
                    session_ui.connection_intent == ConnectionIntent::Idle,
                    on_disc_action,
                    cx,
                ))
            }
        }
    };

    // Layering order matching `RemoteDesktopPane.tsx:1954-2307`:
    // Canvas < SnipOverlay < AiOverlay < CertDialog
    with_content
        // AI Vision Shutter Pulse & Viewing Pill
        .when(ai_state.shutter_pulse_active, |this| {
            this.child(
                div()
                    .id("remote-desktop-ai-shutter")
                    .absolute()
                    .inset_0()
                    .border_2()
                    .border_color(tokens.primary.alpha(0.90)),
            )
        })
        .when(ai_state.viewing_badge_visible, |this| {
            this.child(
                div()
                    .id("remote-desktop-ai-viewing-badge")
                    .absolute()
                    .right(px(12.0))
                    .top(px(12.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_FULL))
                    .border_1()
                    .border_color(rgb(SKY_400).alpha(0.35))
                    .bg(rgb(0x09090b).alpha(0.88))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(SKY_400))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(Icon::new(IconName::Sparkles).size(px(12.0)))
                    .child(rd_messages.text("ai.vision.viewingScreen")),
            )
        })
        // Region Snip Overlay (`RemoteDesktopSnipOverlay.tsx`)
        .when(snipping, |this| {
            this.child(render_snip_overlay(
                tokens,
                ui_tokens,
                session_id,
                fb_dims,
                session_ui,
                snip_action.clone(),
                cx,
            ))
        })
        // AI Computer Use Visual Feedback & Preemption Overlay (`RemoteDesktopAiOverlay.tsx`)
        .when(
            ai_state.ai_controlling
                || ai_state.cursor_permille.is_some()
                || ai_state.crop_highlight.is_some()
                || ai_state.last_action_summary.is_some(),
            |this| {
                this.child(render_ai_overlay(
                    tokens,
                    ui_tokens,
                    session_id,
                    ai_state,
                    canvas_bounds_snap,
                    on_ai_preempt,
                    cx,
                ))
            },
        )
        // 3-Way TOFU Certificate Dialog (`RemoteDesktopCertDialog.tsx`)
        .when_some(pending_cert, |this, cert| {
            this.child(render_cert_dialog(
                &tokens.security_surface(),
                &ui_tokens.security_surface(),
                session_id,
                protocol,
                hostname,
                port,
                cert,
                previous_fingerprint,
                session_ui.cert_copied,
                on_cert_action,
                cx,
            ))
        })
}

// ============================================================================
// 3-Way TOFU Certificate Dialog (`RemoteDesktopCertDialog.tsx`)
// ============================================================================
