use super::*;

fn endpoint_caption(protocol: HostProtocol, endpoint: &str, tokens: &NetcattyTokens) -> impl IntoElement {
    let caption = format!("{} {}", protocol.badge_label(), endpoint);
    div()
        .id("rd-overlay-endpoint")
        .role(Role::Label)
        .aria_label(caption.clone())
        .line_height(px(16.5))
        .font_family(if cfg!(target_os = "macos") { "Menlo" } else { MONO_FONT_FAMILY })
        .text_size(px(11.0))
        .text_color(tokens.muted_foreground)
        .truncate()
        .child(caption)
        .test_support()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_connecting_overlay<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    distro: Option<&str>,
    host_title: &str,
    endpoint_label: &str,
    tunneled: bool,
    stage_message: &str,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let close_id = session_id.to_owned();
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let active_step = resolve_progress_step_index(stage_message, false, tunneled);
    let weak_cancel = cx.weak_entity();
    let step_labels = [
        if tunneled { rd_messages.text("remoteDesktop.step.bastion") } else { rd_messages.text("remoteDesktop.step.network") },
        "TLS",
        if is_rdp { rd_messages.text("remoteDesktop.step.nla") } else { rd_messages.text("remoteDesktop.step.rfb") },
        rd_messages.text("remoteDesktop.step.desktop"),
    ];
    let step_node = |idx: usize, icon: AnyElement, label: &'static str| {
        let is_done = idx < active_step;
        let is_active = idx == active_step;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .flex_shrink_0()
                    .rounded(px(RADIUS_MD))
                    .bg(if is_done {
                        tokens.primary.alpha(0.15)
                    } else if is_active {
                        tokens.primary
                    } else {
                        tokens.muted.alpha(0.70)
                    })
                    .text_color(if is_done {
                        tokens.primary
                    } else if is_active {
                        tokens.primary_foreground
                    } else {
                        tokens.muted_foreground
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if is_done {
                        Icon::new(IconName::Check)
                            .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                            .into_any_element()
                    } else {
                        icon
                    }),
            )
            .child(
                div()
                    .text_size(px(10.0)).line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_done || is_active {
                        tokens.foreground
                    } else {
                        tokens.muted_foreground
                    })
                    .child(label),
            )
    };
    let step_bar = |idx: usize| {
        let is_done = idx < active_step;
        let is_active = idx == active_step;
        div()
            .mx(px(8.0))
            .mb(px(20.0))
            .h(px(4.0))
            .flex_1()
            .rounded(px(2.0))
            .bg(tokens.border.alpha(0.60))
            .when(is_done, |this| {
                this.child(div().w_full().h_full().rounded(px(2.0)).bg(tokens.primary))
            })
            .when(is_active, |this| {
                this.child(div().w_1_2().h_full().rounded(px(2.0)).bg(tokens.primary))
            })
    };

    div()
        .id("remote-desktop-connecting-overlay")
        .absolute()
        .inset_0()
        .bg(tokens.background.alpha(0.85))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(460.0))
                .max_w(relative(0.90))
                .min_w_0()
                .shadow(vec![
                    BoxShadow::new(px(0.), px(20.), gpui_kit::black().opacity(0.10)).blur_radius(px(12.5)).spread_radius(px(-5.)),
                    BoxShadow::new(px(0.), px(8.), gpui_kit::black().opacity(0.10)).blur_radius(px(5.)).spread_radius(px(-6.)),
                ])
                .rounded(px(RADIUS_XL))
                .border_1()
                .border_color(tokens.border.alpha(0.70))
                .bg(tokens.card.alpha(0.95))
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(render_distro_badge(distro, AvatarSize::Md))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(14.0)).line_height(px(20.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(tokens.foreground)
                                                        .truncate()
                                                        .child(host_title.to_string()),
                                                )
                                                .when(tunneled, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.0)).line_height(px(15.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(EMERALD_400))
                                                            .child("SSH"),
                                                    )
                                                }),
                                        )
                                        .child(endpoint_caption(protocol, endpoint_label, tokens)),
                                ),
                        )
                        .child(
                            NcButton::new("rd-conn-cancel-btn", ui_tokens)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::DialogSm).font_size(px(12.))
                                .accessibility_label(rd_messages.text("common.cancel"))
                                .label(rd_messages.text("common.cancel"))
                                .on_click(move |_, w, cx| {
                                    let _ = weak_cancel.update(cx, |v, cx| {
                                        on_action(v, RemoteDesktopAction::CloseSession(close_id.clone()), w, cx);
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .pt(px(4.))
                        .child(step_node(
                            0,
                            Icon::new(IconName::Plug)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .into_any_element(),
                            step_labels[0],
                        ))
                        .child(step_bar(0))
                        .child(step_node(
                            1,
                            Icon::new(IconName::ShieldCheck)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .into_any_element(),
                            step_labels[1],
                        ))
                        .child(step_bar(1))
                        .child(step_node(
                            2,
                            Icon::new(IconName::KeyRound)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .into_any_element(),
                            step_labels[2],
                        ))
                        .child(step_bar(2))
                        .child(step_node(
                            3,
                            render_protocol_icon(
                                protocol,
                                REMOTE_DESKTOP_OVERLAY_ICON_PX,
                                tokens.muted_foreground,
                            ),
                            step_labels[3],
                        )),
                )
                .child(
                    div()
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(tokens.border.alpha(0.50))
                        .bg(tokens.background.alpha(0.60))
                        .px(px(12.0))
                        .py(px(8.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0)).line_height(px(16.))
                        .text_color(tokens.muted_foreground)
                        .child(
                            Icon::new(IconName::LoaderCircle)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .text_color(tokens.primary),
                        )
                        .child(stage_message.to_string()),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_disconnected_overlay<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    distro: Option<&str>,
    host_title: &str,
    endpoint_label: &str,
    pane_width: f32,
    last_error: Option<&str>,
    auth_cancelled: bool,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let close_id = session_id.to_owned();
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let display_error = if auth_cancelled {
        Some(rd_messages.text("remoteDesktop.auth.cancelled").to_string())
    } else {
        sanitize_remote_desktop_error(last_error)
            .map(|error| desktop_error_hint(error, &rd_messages))
    };
    let has_error = display_error.is_some();
    // Keep the actions inside a 90% card on split panes. Longer translations
    // can still wrap the system-client action onto its own line.
    let compact = pane_width < 440.;
    let action_size = if compact { NcButtonSize::Xs } else { NcButtonSize::Sm };
    let action_font = px(if compact { 11. } else { 12. });
    let action_gap = px(if compact { 4. } else { 8. });

    let weak_close = cx.weak_entity();
    let weak_auth = cx.weak_entity();
    let weak_reconn = cx.weak_entity();
    let sid_auth = session_id.to_string();
    let on_close = on_action.clone();
    let on_system=on_action.clone();
    let on_reconn = on_action;

    let node_bg = if has_error {
        tokens.destructive.alpha(0.15)
    } else {
        tokens.muted.alpha(0.70)
    };
    let node_fg = if has_error {
        tokens.destructive
    } else {
        tokens.muted_foreground
    };
    let bar_bg = if has_error {
        tokens.destructive.alpha(0.80)
    } else {
        tokens.muted_foreground.alpha(0.30)
    };

    let node_box = |icon: AnyElement| {
        div()
            .w(px(28.0))
            .h(px(28.0))
            .flex_shrink_0()
            .rounded(px(RADIUS_MD))
            .bg(node_bg)
            .text_color(node_fg)
            .flex()
            .items_center()
            .justify_center()
            .child(icon)
    };
    let bar = || {
        div()
            .h(px(4.0))
            .flex_1()
            .rounded(px(2.0))
            .bg(bar_bg)
    };

    div()
        .id("remote-desktop-disconnected-overlay")
        .absolute()
        .inset_0()
        .bg(tokens.background.alpha(0.85))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(460.0))
                .max_w(relative(0.90))
                .min_w_0()
                .shadow(vec![
                    BoxShadow::new(px(0.), px(20.), gpui_kit::black().opacity(0.10)).blur_radius(px(12.5)).spread_radius(px(-5.)),
                    BoxShadow::new(px(0.), px(8.), gpui_kit::black().opacity(0.10)).blur_radius(px(5.)).spread_radius(px(-6.)),
                ])
                .rounded(px(RADIUS_XL))
                .border_1()
                .border_color(tokens.border.alpha(0.70))
                .bg(tokens.card.alpha(0.95))
                .p(px(20.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                // Header with X close button (no invented "Offline" badge)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(render_distro_badge(distro, AvatarSize::Md))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(14.0)).line_height(px(20.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(tokens.foreground)
                                                .truncate()
                                                .child(host_title.to_string()),
                                        )
                                        .child(endpoint_caption(protocol, endpoint_label, tokens)),
                                ),
                        )
                        .child(
                            NcButton::new("rd-disc-close-btn", ui_tokens)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .accessibility_label(rd_messages.text("common.close"))
                                .text_colors(tokens.muted_foreground, tokens.foreground)
                                .icon(IconName::X)
                                .on_click(move |_, w, cx| {
                                    let _ = weak_close.update(cx, |v, cx| {
                                        on_close(v, RemoteDesktopAction::CloseSession(close_id.clone()), w, cx);
                                    });
                                }),
                        ),
                )
                // 3-node status bar (turns destructive red on error)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(node_box(
                            Icon::new(IconName::Plug)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .into_any_element(),
                        ))
                        .child(bar())
                        .child(node_box(
                            Icon::new(IconName::ShieldCheck)
                                .size(px(REMOTE_DESKTOP_OVERLAY_ICON_PX))
                                .into_any_element(),
                        ))
                        .child(bar())
                        .child(node_box(render_protocol_icon(
                            protocol,
                            REMOTE_DESKTOP_OVERLAY_ICON_PX,
                            node_fg,
                        ))),
                )
                // Sanitized status / error box
                .child(
                    div()
                        .when(auth_cancelled, |status| status.debug_selector(|| "rd-auth-cancelled".into()))
                        .rounded(px(RADIUS_LG))
                        .border_1()
                        .border_color(tokens.border.alpha(0.50))
                        .bg(tokens.background.alpha(0.60))
                        .px(px(12.0))
                        .py(px(10.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(12.0))
                        .text_color(if has_error {
                            tokens.destructive
                        } else {
                            tokens.muted_foreground
                        })
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .flex_shrink_0()
                                .rounded(px(3.0))
                                .bg(if has_error {
                                    tokens.destructive
                                } else {
                                    tokens.muted_foreground.alpha(0.60)
                                }),
                        )
                        .child(
                            div().flex_1().min_w_0().whitespace_normal().line_height(px(17.))
                                .child(display_error.unwrap_or_else(|| {
                                    rd_messages.text("remoteDesktop.disconnected.title").to_string()
                                })),
                        ),
                )
                // Footer actions: Open in System Client + Credentials + Reconnect
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(action_gap)
                        .child(
                            NcButton::new("rd-disc-system-client-btn", ui_tokens)
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::Xs)
                                .height(px(32.))
                                .font_size(action_font)
                                .text_colors(tokens.muted_foreground, tokens.foreground)
                                .content(div().flex().items_center().gap(px(6.))
                                    .child(render_protocol_icon(protocol, 13., if is_rdp { rgb(BLUE_500).into() } else { rgb(TEAL_500).into() }))
                                    .child(rd_messages.text(if is_rdp {
                                        "remoteDesktop.toolbar.openSystemRdp"
                                    } else {
                                        "remoteDesktop.toolbar.openSystemVnc"
                                    })))
                                .on_click(cx.listener(move |v,_,w,cx|on_system(v,RemoteDesktopAction::OpenSystem,w,cx))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(action_gap)
                                .child(
                                    NcButton::new("rd-disc-auth-btn", ui_tokens)
                                        .variant(NcButtonVariant::Outline)
                                        .size(action_size)
                                        .height(px(32.))
                                        .font_size(action_font)
                                        .icon_size(px(13.))
                                        .gap_px(px(if compact { 4. } else { 6. }))
                                        .icon(IconName::KeyRound)
                                        .label(rd_messages.text("remoteDesktop.auth.reenter"))
                                        .on_click(move |_, _, cx| {
                                            prompt_credentials(&sid_auth, None, cx);
                                            let _ = weak_auth.update(cx, |_, cx| cx.notify());
                                        }),
                                )
                                .child(
                                    NcButton::new("rd-disc-reconnect-btn", ui_tokens)
                                        .variant(NcButtonVariant::Default)
                                        .size(action_size)
                                        .height(px(32.))
                                        .font_size(action_font)
                                        .icon_size(px(13.))
                                        .gap_px(px(if compact { 4. } else { 6. }))
                                        .icon(IconName::RefreshCw)
                                        .label(rd_messages.text("remoteDesktop.toolbar.reconnect"))
                                        .on_click(move |_, w, cx| {
                                            let _ = weak_reconn.update(cx, |v, cx| {
                                                on_reconn(
                                                    v,
                                                    RemoteDesktopAction::Reconnect,
                                                    w,
                                                    cx,
                                                );
                                            });
                                        }),
                                ),
                        ),
                ),
        )
}

// ============================================================================
// Snip Overlay (`RemoteDesktopSnipOverlay.tsx`)
// ============================================================================

pub(super) fn render_snip_overlay<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    fb_dims: (u16, u16),
    session_ui: &RemoteDesktopSessionUi,
    on_action: impl Fn(&mut V,RemoteDesktopAction,&mut Window,&mut Context<V>)+Clone+'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let slice=monitors::viewport(&session_ui.monitors,session_ui.active_monitor_index,fb_dims);
    let fb_dims=slice.map(|r|(r.width as u16,r.height as u16)).unwrap_or(fb_dims);
    let messages=netcatty_ui::i18n::Messages::current(cx);
    let sid_right=session_id.to_owned();
    let bounds_rc = Rc::clone(&session_ui.canvas_bounds);
    let sid_down = session_id.to_string();
    let sid_move = session_id.to_string();
    let sid_up = session_id.to_string();
    let sid_cancel = session_id.to_string();
    let weak_down = cx.weak_entity();
    let weak_move = cx.weak_entity();
    let weak_cancel = cx.weak_entity();

    let b = bounds_rc.get();
    let overlay_rect = SnipClientRect {
        left: b.origin.x.into(),
        top: b.origin.y.into(),
        width: b.size.width.into(),
        height: b.size.height.into(),
    };
    let display_rect=|viewport:SnipClientRect|{
        let fw=f32::from(fb_dims.0.max(1));let fh=f32::from(fb_dims.1.max(1));
        let scale=match session_ui.scaling_mode {
            ScalingMode::Fit|ScalingMode::DynamicResize=>(viewport.width/fw).min(viewport.height/fh),
            ScalingMode::ActualSize=>1.,
            ScalingMode::Stretch=>return viewport,
        };
        let width=fw*scale;let height=fh*scale;
        SnipClientRect{left:viewport.left+(viewport.width-width)/2.,top:viewport.top+(viewport.height-height)/2.,width,height}
    };
    let content_rect=display_rect(overlay_rect);
    let active_sel = session_ui
        .snip_drag_start
        .zip(session_ui.snip_drag_current)
        .and_then(|(s, c)| {
            compute_snip_selection_rect(
                s,
                c,
                overlay_rect,
                content_rect,
                u32::from(fb_dims.0),
                u32::from(fb_dims.1),
            )
        });

    // Outside releases run in capture phase. Only consume a drag started by this overlay.
    let finish = move |view: &mut V, ev: &MouseUpEvent, w: &mut Window, cx: &mut Context<V>| {
        let Some(start) = cx.try_global::<RemoteDesktopUiGlobal>()
            .and_then(|g| g.sessions.get(&sid_up))
            .and_then(|s| s.snip_drag_start) else { return; };
        cx.stop_propagation();
        let selection = compute_snip_selection_rect(
            start, (ev.position.x.into(), ev.position.y.into()), overlay_rect, content_rect,
            u32::from(fb_dims.0), u32::from(fb_dims.1),
        );
        mutate_session_ui(&sid_up, cx, |s| {
            s.snip_drag_start = None;
            s.snip_drag_current = None;
            s.snip_open = selection.is_none();
        });
        if let Some(mut sel) = selection {
            if let Some(slice)=slice {sel.pixels.x+=slice.left;sel.pixels.y+=slice.top;}
            on_action(view, RemoteDesktopAction::AttachScreenToAi {
                session_id: sid_up.clone(), crop: Some(sel.pixels),
            }, w, cx);
        }
        cx.notify();
    };

    div()
        .id("remote-desktop-snip-overlay").debug_selector(||"remote-desktop-snip-overlay".into())
        .absolute()
        .inset_0()
        .role(Role::Region).aria_label(messages.text("ai.vision.snip.ariaLabel"))
        .when(active_sel.is_none(),|el|el.bg(rgb(0x000000).alpha(0.45)))
        .when_some(active_sel, |el, sel| {
            let r=sel.display_rect;
            let shade=||div().absolute().bg(rgb(0x000000).alpha(0.5));
            el.child(shade().left_0().right_0().top_0().h(px(r.top)))
                .child(shade().left_0().right_0().bottom_0().top(px(r.top+r.height)))
                .child(shade().left_0().w(px(r.left)).top(px(r.top)).h(px(r.height)))
                .child(shade().left(px(r.left+r.width)).right_0().top(px(r.top)).h(px(r.height)))
        })
        .on_mouse_down(MouseButton::Right,cx.listener(move|_,_,_,cx|{
            cx.stop_propagation();
            mutate_session_ui(&sid_right,cx,|s|{
                s.snip_open=false;
                s.snip_drag_start=None;
                s.snip_drag_current=None;
            });
            cx.notify();
        }))
        .cursor_crosshair()
        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let px_x: f32 = ev.position.x.into();
            let px_y: f32 = ev.position.y.into();
            mutate_session_ui(&sid_down, cx, |s| {
                s.snip_drag_start = Some((px_x, px_y));
                s.snip_drag_current = Some((px_x, px_y));
            });
            let _ = weak_down.update(cx, |_, cx| cx.notify());
        })
        .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
            let px_x: f32 = ev.position.x.into();
            let px_y: f32 = ev.position.y.into();
            mutate_session_ui(&sid_move, cx, |s| {
                if s.snip_drag_start.is_some() {
                    s.snip_drag_current = Some((px_x, px_y));
                }
            });
            let _ = weak_move.update(cx, |_, cx| cx.notify());
        })
        .on_mouse_up(MouseButton::Left, cx.listener(finish.clone()))
        .on_mouse_up_out(MouseButton::Left, cx.listener(finish))
        // Top instruction pill (`Drag to snip region for AI · Esc to cancel`)
        .child(
            div()
                .w_full()
                .pt(px(12.0))
                .flex()
                .justify_center()
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_FULL))
                        .border_1()
                        .border_color(rgb(0xffffff).alpha(0.15))
                        .bg(rgb(0x09090b).alpha(0.88))
                        .text_size(px(12.))
                        .text_color(rgb(0xffffff).alpha(0.90))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(messages.text("ai.vision.snip.hint"))
                        .child(
                            NcButton::new("rd-snip-cancel-btn", ui_tokens)
                                .accessibility_label(messages.text("ai.vision.snip.cancel"))
                                .height(px(20.)).width(px(20.))
                                .text_colors(rgb(0xffffff).alpha(0.70).into(),rgb(0xffffff).into())
                                .variant(NcButtonVariant::Ghost)
                                .size(NcButtonSize::IconXs)
                                .icon(IconName::X)
                                .on_click(move |_, _, cx| {
                                    mutate_session_ui(&sid_cancel, cx, |s| {
                                        s.snip_open = false;
                                        s.snip_drag_start = None;
                                        s.snip_drag_current = None;
                                    });
                                    let _ = weak_cancel.update(cx, |_, cx| cx.notify());
                                }),
                        ),
                ),
        )
        // Selection rectangle + live pixel dimensions
        .when_some(active_sel, |this, sel| {
            let r = sel.display_rect;
            let n = sel.normalized_rect;
            this.child(
                div()
                    .absolute()
                    .left(px(r.left))
                    .top(px(r.top))
                    .w(px(r.width))
                    .h(px(r.height))
                    .border_1()
                    .border_color(tokens.primary)

                    .child(
                        div()
                            .absolute()
                            .left(px(if r.top<32.{6.}else{0.}))
                            .top(px(if r.top<32.{6.}else{-28.}))
                            .whitespace_nowrap()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(rgb(0x09090b).alpha(0.88))
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.))
                            .text_color(rgb(0xffffff).alpha(0.90))
                            .child(format!("{} × {} px",n.pixel_width,n.pixel_height)),
                    ),
            )
        })
}

// ============================================================================
// AI Computer Use Overlay (`RemoteDesktopAiOverlay.tsx`)
// ============================================================================

pub(super) fn render_ai_overlay<V: 'static>(
    _tokens: &NetcattyTokens,
    _ui_tokens: &UiTokens,
    session_id: &str,
    ai_state: &RemoteDesktopAiControlState,
    canvas_bounds: Bounds<Pixels>,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &Context<V>,
) -> impl IntoElement {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let sid_stop = session_id.to_string();
    let weak_stop = cx.weak_entity();
    let canvas_w: f32 = canvas_bounds.size.width.into();
    let canvas_h: f32 = canvas_bounds.size.height.into();
    let step_badge = (ai_state.ai_controlling && ai_state.total_actions > 1).then(|| {
        format!(
            "{}/{}",
            (ai_state.current_action_index + 1).min(ai_state.total_actions),
            ai_state.total_actions
        )
    });

    div()
        .id("remote-desktop-ai-overlay")
        .absolute()
        .inset_0()
        // Aurora perimeter border while Catty is controlling
        .when(ai_state.ai_controlling, |this| {
            this.border_2().border_color(rgb(SKY_400).alpha(0.85))
        })
        // Highlighted AI vision crop region (`rdplug-097`)
        .when_some(ai_state.crop_highlight, |this, crop| {
            let (left, top, width, height) = permille_rect_to_canvas_px(
                crop,
                if canvas_w > 1.0 { canvas_w } else { 800.0 },
                if canvas_h > 1.0 { canvas_h } else { 600.0 },
            );
            this.child(
                div()
                    .id("remote-desktop-ai-crop-highlight")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(4.0))
                    .border_2()
                    .border_color(rgb(SKY_400).alpha(0.90))
                    .bg(rgb(SKY_400).alpha(0.10))
                    .child(
                        div()
                            .absolute()
                            .left(px(4.0))
                            .top(px(4.0))
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(rgb(0x09090b).alpha(0.85))
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(9.5))
                            .text_color(rgb(SKY_400))
                            .child(format!("{}×{}", crop.pixel_width, crop.pixel_height)),
                    ),
            )
        })
        // Live AI cursor indicator at 0..1000 permille coordinates (`rdplug-079` / `rdplug-095`)
        .when_some(ai_state.cursor_permille, |this, (cx_p, cy_p)| {
            let (px_x, px_y) = permille_point_to_canvas_px(
                cx_p,
                cy_p,
                if canvas_w > 1.0 { canvas_w } else { 800.0 },
                if canvas_h > 1.0 { canvas_h } else { 600.0 },
            );
            let ring_sz = if ai_state.cursor_pressing { 24.0 } else { 16.0 };
            let half = ring_sz * 0.5;
            this.child(
                div()
                    .id("remote-desktop-ai-cursor")
                    .absolute()
                    .left(px((px_x - half).max(0.0)))
                    .top(px((px_y - half).max(0.0)))
                    .w(px(ring_sz))
                    .h(px(ring_sz))
                    .rounded(px(ring_sz * 0.5))
                    .border_2()
                    .border_color(if ai_state.cursor_pressing {
                        rgb(AMBER_400)
                    } else {
                        rgb(SKY_400)
                    })
                    .bg(if ai_state.cursor_pressing {
                        rgb(AMBER_400).alpha(0.35)
                    } else {
                        rgb(SKY_400).alpha(0.22)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(4.0))
                            .h(px(4.0))
                            .rounded(px(2.0))
                            .bg(rgb(0xffffff)),
                    ),
            )
        })
        // Floating top-center control banner with Stop / Take Control button
        .when(ai_state.ai_controlling, |this| {
            this.child(
                div()
                    .w_full()
                    .pt(px(12.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("remote-desktop-ai-control-banner")
                            .px(px(14.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_FULL))
                            .border_1()
                            .border_color(rgb(SKY_400).alpha(0.45))
                            .bg(rgb(0x09090b).alpha(0.90))
                            .text_size(px(12.0))
                            .text_color(rgb(0xffffff))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(8.0))
                                    .h(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(rgb(SKY_400)),
                            )
                            .child(
                                Icon::new(IconName::Sparkles)
                                    .size(px(13.0))
                                    .text_color(rgb(SKY_400)),
                            )
                            .child(rd_messages.text("remoteDesktop.ai.controllingBanner"))
                            .when_some(step_badge, |el, badge| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(rgb(0xffffff).alpha(0.12))
                                        .font_family(MONO_FONT_FAMILY)
                                        .text_size(px(10.0))
                                        .text_color(rgb(SKY_400))
                                        .child(badge),
                                )
                            })
                            .child(
                                div()
                                    .id("remote-desktop-ai-stop-button")
                                    .px(px(10.0))
                                    .py(px(2.0))
                                    .rounded(px(RADIUS_FULL))
                                    .bg(rgb(ROSE_500))
                                    .cursor_pointer()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xffffff))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        preempt_remote_desktop_control(&sid_stop, "stop-button");
                                        let _ = weak_stop.update(cx, |v, cx| {
                                            release_all_inputs(&sid_stop, v, w, cx, &on_action);
                                            cx.notify();
                                        });
                                    })
                                    .child(Icon::new(IconName::OctagonX).size(px(12.0)))
                                    .child(rd_messages.text("remoteDesktop.ai.stopControl")),
                            ),
                    ),
            )
        })
        // Bottom-center keystroke / action summary chip
        .when_some(ai_state.last_action_summary.clone(), |this, summary| {
            this.child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("remote-desktop-ai-key-chip")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(rgb(0xffffff).alpha(0.15))
                            .bg(rgb(0x09090b).alpha(0.88))
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(px(11.5))
                            .text_color(rgb(SKY_400))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new(IconName::Keyboard).size(px(13.0)))
                            .child(summary),
                    ),
            )
        })
}

// ============================================================================
// AI Computer Use Audit Log Dialog (`RemoteDesktopAuditDialog.tsx`)
// ============================================================================

