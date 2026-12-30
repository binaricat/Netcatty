use super::*;
use vnc_keymap::RemoteDesktopSpecialKeyId as Key;

fn key_icon(key: Key, muted: Hsla) -> Icon {
    use Key::*;
    let (name, color) = match key {
        CtrlAltDel => (IconName::ShieldAlert, 0xf59e0b),
        Win => (IconName::AppWindow, 0x3b82f6),
        WinR => (IconName::Terminal, 0x0ea5e9),
        WinE => (IconName::FolderOpen, 0xfbbf24),
        WinD => (IconName::Monitor, 0x14b8a6),
        WinL => return Icon::new(IconName::Lock).size(px(13.)).text_color(muted),
        AltTab => (IconName::Layers, 0x0ea5e9),
        AltF4 => (IconName::CircleX, 0xf43f5e),
        CtrlShiftEsc => (IconName::Activity, 0x10b981),
        PrintScreen => return Icon::new(IconName::Camera).size(px(13.)).text_color(muted),
        CmdSpace => (IconName::Search, 0x8b5cf6),
        _ => (IconName::Terminal, 0x0ea5e9),
    };
    Icon::new(name).size(px(13.)).text_color(rgb(color))
}

pub(super) fn menu<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    session_ui: &RemoteDesktopSessionUi,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (bool, f32, AnyElement) {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = ui_tokens.subtle_hover();
    let items = if is_rdp {
        &vnc_keymap::RemoteDesktopSpecialKeyId::RDP_MENU[..]
    } else {
        &vnc_keymap::RemoteDesktopSpecialKeyId::VNC_MENU[..]
    };
    let sid_type = session_id.to_string();
    let cb_type = on_action.clone();
    let trigger = session_ui.overflow.handle("rd-send-keys", cx);
    let type_trigger = trigger.clone();
    let ring = tokens.ring;
    let mut order = Vec::new();
    let mut control = |name: &'static str, row: usize, cx: &App| {
        let handle = session_ui.overflow.handle(name, cx);
        order.push((handle.clone(), row));
        handle
    };
    let body = div()
        .w(px(242.0))
        .flex()
        .flex_col()
        .line_height(px(16.))
        .child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Icon::new(IconName::Command).size(px(11.)).text_color(muted))
                .child(rd_messages.text("remoteDesktop.toolbar.specialKeys")),
        )
        .children(items.iter().copied().enumerate().map(|(index, combo)| {
            let trigger = trigger.clone();
            let sid = session_id.to_string();
            let cb = on_action.clone();
            div()
                .id(SharedString::from(format!("rd-skey-{}", combo.id_str())))
                .debug_selector(move || format!("rd-skey-{}", combo.id_str()))
                .track_focus(&control(combo.id_str(), index + 1, cx))
                .tab_index(0)
                .role(Role::Button)
                .aria_label(combo.label(is_rdp))
                .focus_visible(move |s| s.bg(ring.alpha(0.16)))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    w.focus(&trigger, cx);
                    mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                    emit_special_key_id(protocol, combo, v, w, cx, &cb);
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(key_icon(combo, muted))
                        .child(combo.label(is_rdp)),
                )
                .when_some(
                    combo.hint().filter(|_| is_rdp || combo != Key::Win),
                    |el, hint| el.child(div().text_size(px(10.0)).text_color(muted).child(hint)),
                )
        }))
        .child(
            div()
                .flex_shrink_0()
                .h(px(1.0))
                .my(px(4.0))
                .bg(tokens.border.alpha(0.55)),
        )
        // Type Clipboard as Keystrokes
        .child(
            div()
                .id("rd-type-clipboard")
                .debug_selector(|| "rd-type-clipboard".into())
                .track_focus(&control("rd-type-clipboard", items.len() + 2, cx))
                .tab_index(0)
                .role(Role::Button)
                .aria_label(rd_messages.text("remoteDesktop.toolbar.typeClipboard"))
                .focus_visible(move |s| s.bg(ring.alpha(0.16)))
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .text_size(px(12.0))
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(move |v, _, w, cx| {
                    cx.stop_propagation();
                    w.focus(&type_trigger, cx);
                    mutate_session_ui(&sid_type, cx, |s| s.open_popover = None);
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        emit_type_text_as_keystrokes(protocol, &text, v, w, cx, &cb_type);
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(IconName::ClipboardCopy)
                        .size(px(13.))
                        .text_color(rgb(0x10b981)),
                )
                .child(rd_messages.text("remoteDesktop.toolbar.typeClipboard")),
        )
        // Linux TTY switcher (Ctrl+Alt+F1..F7)
        .when(!is_rdp, |root| {
            root.child(
                div()
                    .flex_shrink_0()
                    .h(px(1.0))
                    .my(px(4.0))
                    .bg(tokens.border.alpha(0.55)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_size(px(10.0))
                    .line_height(px(13.25))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        Icon::new(IconName::Terminal)
                            .size(px(11.))
                            .text_color(muted),
                    )
                    .child(rd_messages.text("remoteDesktop.toolbar.linuxTty")),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(
                        vnc_keymap::RemoteDesktopSpecialKeyId::LINUX_TTY
                            .into_iter()
                            .enumerate()
                            .map(|(i, combo)| {
                                let sid = session_id.to_string();
                                let cb = on_action.clone();
                                let trigger = trigger.clone();
                                div()
                                    .id(SharedString::from(format!("rd-tty-f{}", i + 1)))
                                    .debug_selector(move || format!("rd-tty-f{}", i + 1))
                                    .track_focus(&control(combo.id_str(), items.len() + 5, cx))
                                    .tab_index(0)
                                    .role(Role::Button)
                                    .aria_label(format!("F{}", i + 1))
                                    .focus_visible(move |s| s.border_color(ring))
                                    .w(px(53.5))
                                    .line_height(px(13.25))
                                    .flex()
                                    .justify_center()
                                    .bg(tokens.secondary.alpha(0.4))
                                    .py(px(2.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(tokens.border.alpha(0.60))
                                    .cursor_pointer()
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(10.))
                                    .text_color(fg)
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        cx.stop_propagation();
                                        w.focus(&trigger, cx);
                                        mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                                        emit_special_key_id(protocol, combo, v, w, cx, &cb);
                                        cx.notify();
                                    }))
                                    .child(format!("F{}", i + 1))
                            }),
                    ),
            )
        })
        // VNC XVP remote power (gated on supports_xvp)
        .when(!is_rdp && session_ui.supports_xvp, |this| {
            this.child(
                div()
                    .flex_shrink_0()
                    .h(px(1.0))
                    .my(px(4.0))
                    .bg(tokens.border.alpha(0.55)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_size(px(10.0))
                    .line_height(px(13.25))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        Icon::new(IconName::Power)
                            .size(px(11.))
                            .text_color(rgb(0xf59e0b)),
                    )
                    .child(rd_messages.text("remoteDesktop.xvp.title")),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .flex()
                    .flex_row()
                    .gap(px(4.0))
                    .children(
                        [
                            XvpPowerAction::Reboot,
                            XvpPowerAction::Shutdown,
                            XvpPowerAction::Reset,
                        ]
                        .into_iter()
                        .map(|act| {
                            let tone: Hsla = match act {
                                XvpPowerAction::Reboot => fg,
                                XvpPowerAction::Shutdown => rgb(0xf59e0b).into(),
                                XvpPowerAction::Reset => ui_tokens.destructive,
                            };
                            let sid = session_id.to_string();
                            let cb = on_action.clone();
                            let trigger = trigger.clone();
                            let id = match act {
                                XvpPowerAction::Reboot => "rd-xvp-reboot",
                                XvpPowerAction::Shutdown => "rd-xvp-shutdown",
                                XvpPowerAction::Reset => "rd-xvp-reset",
                            };
                            div()
                                .id(SharedString::from(format!("rd-xvp-{}", act.rfb_code())))
                                .track_focus(&control(id, items.len() + 8, cx))
                                .tab_index(0)
                                .role(Role::Button)
                                .focus_visible(move |s| s.border_color(ring))
                                .flex_1()
                                .flex()
                                .justify_center()
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .font_weight(FontWeight::MEDIUM)
                                .bg(tokens.secondary.alpha(0.4))
                                .border_1()
                                .border_color(tokens.border.alpha(0.60))
                                .cursor_pointer()
                                .text_size(px(10.))
                                .line_height(px(13.25))
                                .text_color(tone)
                                .when(!matches!(act, XvpPowerAction::Reboot), |el| {
                                    el.bg(tone.alpha(0.1)).border_color(tone.alpha(0.35))
                                })
                                .hover(move |s| s.bg(if matches!(act, XvpPowerAction::Reboot) {
                                    hover_bg
                                } else {
                                    tone.alpha(0.2)
                                }))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    push_xvp_power_action(&sid, act);
                                    w.focus(&trigger, cx);
                                    mutate_session_ui(&sid, cx, |s| {
                                        s.open_popover = None;
                                    });
                                    cb(
                                        v,
                                        RemoteDesktopAction::SendXvpAction(act.rfb_code()),
                                        w,
                                        cx,
                                    );
                                    cx.notify();
                                }))
                                .child(rd_messages.text(match act {
                                    XvpPowerAction::Reboot => "remoteDesktop.xvp.reboot",
                                    XvpPowerAction::Shutdown => "remoteDesktop.xvp.shutdown",
                                    XvpPowerAction::Reset => "remoteDesktop.xvp.reset",
                                }))
                        }),
                    ),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .h(px(1.))
                .my(px(4.))
                .bg(tokens.border.alpha(0.6)),
        )
        .child(
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(10.))
                .line_height(px(13.75))
                .text_color(muted)
                .child(rd_messages.text("remoteDesktop.toolbar.osChordNote")),
        );
    (
        false,
        220.,
        super::super::overflow::OverflowList {
            menu: RemoteDesktopToolbarPopover::SpecialKeys,
            body,
            scroll: session_ui.overflow.scroll.clone(),
            controls: order,
            triggers: session_ui.triggers.clone(),
        }
        .into_any_element(),
    )
}
