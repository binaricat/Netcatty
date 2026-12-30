//! Controls shared by the desktop options and narrow overflow menus.
use super::*;
use netcatty_ui::i18n::Messages;

#[derive(Clone, Copy, PartialEq)]
enum Toggle {
    Grab,
    Clipboard,
    Sound,
    ReadOnly,
    Retina,
    Command,
    Cursor,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn menu<V: 'static>(
    t: &NetcattyTokens,
    ui: &UiTokens,
    id: &str,
    rdp: bool,
    host: &str,
    status: SessionStatus,
    session: &RemoteDesktopSessionUi,
    overflow: bool,
    recording: bool,
    stopping: bool,
    frame: Option<Arc<DesktopSurface>>,
    action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    use Toggle::*;
    let m = Messages::current(cx);
    let connected = status == SessionStatus::Connected;
    let mut order = Vec::new();
    let mut row_index = 0;
    let mut list = div()
        // Overflow rows include half of the six-pixel gap on each side.
        .when(overflow, |el| el.my(px(-3.)))
        .w(px(if overflow { 222. } else { 238. }))
        .flex()
        .flex_col()
        .text_color(t.foreground)
        .text_size(px(12.))
        .line_height(px(16.));
    let divider = || div().h(px(1.)).my(px(3.)).bg(t.border);
    for (setting, visible, name, label, icon, checked) in [
        (
            Grab,
            overflow,
            "rd-ov-grab",
            if session.grab.desired() {
                "remoteDesktop.toolbar.keysRemote"
            } else {
                "remoteDesktop.toolbar.keysLocal"
            },
            IconName::Keyboard,
            session.grab.desired(),
        ),
        (
            Clipboard,
            overflow,
            "rd-ov-clipboard",
            "remoteDesktop.toolbar.clipboardSync",
            IconName::Clipboard,
            session.clipboard_sync,
        ),
        (
            Sound,
            overflow && rdp && session.audio_enabled,
            "rd-ov-audio",
            "remoteDesktop.toolbar.audio",
            IconName::Volume2,
            !session.audio_muted,
        ),
        (
            ReadOnly,
            true,
            "rd-ov-viewonly",
            "remoteDesktop.toolbar.viewOnly",
            IconName::Eye,
            session.view_only,
        ),
        (
            Retina,
            rdp,
            "rd-ov-retina",
            "remoteDesktop.display.highDpi",
            IconName::Monitor,
            session.high_dpi,
        ),
        (
            Command,
            cfg!(target_os = "macos"),
            "rd-ov-cmd-ctrl",
            "remoteDesktop.toolbar.mapCmdToCtrl",
            if overflow {
                IconName::Command
            } else {
                IconName::Keyboard
            },
            session.map_cmd_to_ctrl,
        ),
        (
            Cursor,
            !rdp,
            "rd-ov-cursor",
            "remoteDesktop.toolbar.showRemoteCursor",
            IconName::Eye,
            session.show_remote_cursor,
        ),
    ] {
        if !visible {
            continue;
        }
        let sid = id.to_owned();
        let weak = cx.weak_entity();
        let send = action.clone();
        let color: Hsla = match setting {
            Cursor if !overflow => rgb(TEAL_500).into(),
            ReadOnly if !overflow => rgb(AMBER_500).into(),
            Command | Retina if !overflow => rgb(BLUE_500).into(),
            _ => t.muted_foreground,
        };
        if !overflow && setting != ReadOnly {
            list = list.child(divider());
        }
        let disabled = setting == Grab && (session.view_only || !connected);
        let focus = (overflow && !disabled).then(|| session.overflow.handle(name, cx));
        if let Some(h) = &focus { order.push((h.clone(), row_index)); }
        row_index += 1;
        list = list.child(
            div()
                .w_full()
                .flex_shrink_0()
                .h(px(38.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(if setting == Cursor {
                    svg().path("icons/remote-cursor.svg").size(px(13.)).text_color(color).into_any_element()
                } else {
                    Icon::new(icon).size(px(13.)).text_color(color).into_any_element()
                })
                .child(div().min_w_0().flex_1().truncate().child(m.text(label)))
                .child(
                    NcSwitch::new(name, checked, ui)
                        .disabled(disabled)
                        .when_some(focus.clone(), |toggle, h| toggle.labelled_focus(h, m.text(label)))
                        .on_change(move |value, w, cx| {
                            if let Some(h) = &focus { w.focus(h, cx); }
                            let _ = weak.update(cx, |view, cx| {
                                if (setting == Grab && !value) || (setting == ReadOnly && value) {
                                    release_all_inputs(&sid, view, w, cx, &send);
                                }
                                if setting == ReadOnly && !rdp {
                                    send(view, RemoteDesktopAction::VncReadOnly(value), w, cx);
                                }
                                mutate_session_ui(&sid, cx, |state| match setting {
                                    Grab => state.grab = if value && !state.view_only { KeyboardGrab::Remote } else { KeyboardGrab::Local },
                                    Clipboard => state.clipboard_sync = value,
                                    Sound => state.audio_muted = !value,
                                    ReadOnly => {
                                        state.view_only = value;
                                        if value {
                                            state.grab = KeyboardGrab::Local;
                                        }
                                    }
                                    Retina => state.high_dpi = value,
                                    Command => state.map_cmd_to_ctrl = value,
                                    Cursor => state.show_remote_cursor = value,
                                });
                                cx.notify();
                            });
                        }),
                ),
        );
    }
    let ring = t.primary;
    let row = |name: &'static str, label: &'static str, icon, disabled: bool, focus: Option<FocusHandle>| {
        let hover = ui.subtle_hover();
        div()
            .id(name)
            .debug_selector(move || name.into())
            .flex_shrink_0()
            .h(px(28.)).my(px(3.))
            .role(Role::Button)
            .aria_label(m.text(label))
            .when_some(focus, |el, h| el.track_focus(&h).tab_index(0)
                .focus_visible(move |s| s.bg(ring.alpha(0.14))))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .rounded(px(6.))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer().hover(move |s| s.bg(hover))
            })
            .child(match name {
                "rd-ov-system" if rdp => svg().path("icons/system-rdp-client.svg")
                    .size(px(13.)).text_color(rgb(BLUE_500)).into_any_element(),
                "rd-ov-system" => render_protocol_icon(HostProtocol::Vnc, 13., rgb(TEAL_500).into()),
                _ => Icon::new(icon).size(px(if name == "rd-ov-record" { 12. } else { 13. }))
                    .text_color(t.muted_foreground).into_any_element(),
            })
            .child(div().flex_1().min_w_0().truncate().child(m.text(label)))
    };
    if !rdp {
        if !overflow {
            let sid = id.to_owned();
            let send = action.clone();
            let label = m.text("remoteDesktop.toolbar.refreshScreen");
            list = list
                .child(divider())
                .child(
                    div().px(px(4.)).py(px(5.)).child(
                        NcButton::new("rd-ov-refresh", ui)
                            .variant(NcButtonVariant::Outline)
                            .size(NcButtonSize::Xs)
                            .font_size(px(11.))
                            .height(px(28.))
                            .full_width()
                            .icon(IconName::RefreshCw)
                            .label(label)
                            .disabled(!connected)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                                send(v, RemoteDesktopAction::RequestRefresh, w, cx);
                                cx.notify();
                            })),
                    ),
                )
                .child(divider());
        }
        let mut choices = div().flex().gap(px(4.)).when(!overflow, |el| el.flex_col());
        for (quality, short) in RemoteDesktopQuality::ALL
            .into_iter()
            .zip(["Auto", "High", "Med", "Low", "Raw"])
        {
            let change_quality = action.clone();
            let sid = id.to_owned();
            let active = session.quality == quality;
            let hover = ui.subtle_hover();
            let focus = overflow.then(|| session.overflow.handle(quality.label(), cx));
            if let Some(h) = &focus { order.push((h.clone(), row_index)); }
            choices = choices.child(
                div()
                    .id(SharedString::from(format!("rd-qual-{}", quality.label())))
                    .debug_selector(move || format!("rd-qual-{}", quality.label()))
                    .when_some(focus.clone(), |el, h| el.track_focus(&h).tab_index(0)
                        .role(Role::Button).aria_label(quality.label())
                        .focus_visible(move |s| s.border_color(ring).bg(ring.alpha(0.18))))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |el| el.bg(hover))
                    .when(overflow, |el| {
                        el.flex_1()
                            .min_w_0()
                            .h(px(20.))
                            .rounded(px(4.))
                            .justify_center()
                            .text_size(px(10.))
                            .border_1()
                            .bg(if active {
                                t.primary.alpha(0.13)
                            } else {
                                t.muted.alpha(0.45)
                            })
                            .border_color(if active { t.primary } else { t.border })
                            .text_color(if active {
                                t.primary
                            } else {
                                t.muted_foreground
                            })
                            .child(short)
                    })
                    .when(!overflow, |el| {
                        el.h(px(23.))
                            .gap(px(6.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .text_size(px(11.))
                            .when(active, |d| d.bg(t.primary.alpha(0.15)))
                            .child(
                                Icon::new(IconName::Gauge)
                                    .size(px(11.))
                                    .text_color(t.muted_foreground),
                            )
                            .child(div().flex_1().child(quality.label()))
                            .when_some(quality.badge(), |el, b| {
                                el.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(t.muted_foreground)
                                        .child(b),
                                )
                            })
                            .when(active, |d| {
                                d.child(
                                    Icon::new(IconName::Check)
                                        .size(px(12.))
                                        .text_color(t.primary),
                                )
                            })
                    })
                    .on_click(cx.listener(move |view, _, w, cx| {
                        if let Some(h) = &focus { w.focus(h, cx); }
                        mutate_session_ui(&sid, cx, |s| s.quality = quality);
                        change_quality(view, RemoteDesktopAction::SetVncQuality(quality), w, cx);
                        cx.notify();
                    })),
            );
        }
        row_index += 1;
        list = list.child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .py(px(6.))
                .px(px(if overflow { 8. } else { 4. }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(if overflow { 10. } else { 11. }))
                        .text_color(t.muted_foreground)
                        .child(
                            Icon::new(IconName::Sparkles)
                                .size(px(11.))
                                .text_color(rgb(AMBER_500)),
                        )
                        .child(m.text("remoteDesktop.toolbar.quality")),
                )
                .child(choices),
        );
    }
    if !overflow {
        let sid = id.to_owned();
        let text = m.text(if rdp {
            "remoteDesktop.toolbar.openSystemRdp"
        } else {
            "remoteDesktop.toolbar.openSystemVnc"
        });
        let weak = cx.weak_entity();
        return list
            .child(divider())
            .child(
                div().px(px(4.)).pt(px(4.)).pb(px(4.)).child(
                    NcButton::new("rd-options-system", ui)
                        .variant(NcButtonVariant::Outline)
                        .size(NcButtonSize::Xs)
                        .height(px(28.))
                        .full_width()
                        .accessibility_label(text)
                        .content(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(11.))
                                .child(render_protocol_icon(
                                    if rdp {
                                        HostProtocol::Rdp
                                    } else {
                                        HostProtocol::Vnc
                                    },
                                    13.,
                                    if rdp {
                                        rgb(BLUE_500).into()
                                    } else {
                                        rgb(TEAL_500).into()
                                    },
                                ))
                                .child(text),
                        )
                        .on_click(move |_, w, cx| {
                            mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                            let _ = weak.update(cx, |v, cx| {
                                action(v, RemoteDesktopAction::OpenSystem, w, cx);
                                cx.notify();
                            });
                        }),
                ),
            )
            .into_any_element();
    }
    // The divider has extra vertical space between the switches and commands.
    row_index += 1;
    list = list.child(div().flex_shrink_0().h(px(1.)).my(px(2.)).bg(t.border.alpha(0.6)));
    if rdp {
        let sid = id.to_owned();
        let focus = session.overflow.handle("rd-ov-sf", cx);
        let first = session.overflow.handle("rd-folder-first", cx);
        order.push((focus.clone(), row_index));
        row_index += 1;
        list = list.child(
            row(
                "rd-ov-sf",
                "remoteDesktop.sharedFolders.add",
                IconName::FolderPlus,
                false,
                Some(focus),
            )
            .on_click(cx.listener(move |_, _, w, cx| {
                w.focus(&first, cx);
                mutate_session_ui(&sid, cx, |s| {
                    s.toggle_popover(RemoteDesktopToolbarPopover::SharedFolders)
                });
                cx.notify();
            })),
        );
    }
    let recording_key = if stopping {
        "remoteDesktop.toolbar.savingRecording"
    } else if recording {
        "remoteDesktop.toolbar.stopRecording"
    } else {
        "remoteDesktop.toolbar.record"
    };
    for (name, label, icon, disabled, command) in [
        (
            "rd-ov-push",
            "remoteDesktop.clipboard.pushNow",
            IconName::ClipboardCopy,
            !connected || session.view_only,
            RemoteDesktopAction::SyncClipboard,
        ),
        (
            "rd-ov-refresh",
            "remoteDesktop.toolbar.refreshScreen",
            IconName::RotateCw,
            !connected,
            RemoteDesktopAction::RequestRefresh,
        ),
        (
            "rd-ov-copy",
            "remoteDesktop.toolbar.copyScreenshot",
            IconName::Camera,
            frame.is_none(),
            RemoteDesktopAction::Screenshot { save_title: None },
        ),
        (
            "rd-ov-save",
            "remoteDesktop.toolbar.saveScreenshot",
            IconName::Download,
            frame.is_none(),
            RemoteDesktopAction::Screenshot { save_title: Some(host.to_owned()) },
        ),
        (
            "rd-ov-record",
            recording_key,
            IconName::Circle,
            stopping || !connected || !crate::runtime::rdp_vnc_runtime::recording::supported(),
            RemoteDesktopAction::ToggleRecording,
        ),
        (
            "rd-ov-pop-out",
            "remoteDesktop.toolbar.popOut",
            IconName::ExternalLink,
            false,
            RemoteDesktopAction::PopOut(id.to_owned()),
        ),
        (
            "rd-ov-system",
            if rdp {
                "remoteDesktop.toolbar.openSystemRdp"
            } else {
                "remoteDesktop.toolbar.openSystemVnc"
            },
            IconName::ExternalLink,
            false,
            RemoteDesktopAction::OpenSystem,
        ),
    ] {
        if (name == "rd-ov-refresh" && rdp) || (name == "rd-ov-pop-out" && session.in_popup) {
            continue;
        }
        let sid = id.to_owned();
        let send = action.clone();
        let focus = (!disabled).then(|| session.overflow.handle(name, cx));
        if let Some(h) = &focus { order.push((h.clone(), row_index)); }
        row_index += 1;
        let more = session.overflow.trigger(cx);
        list = list.child(row(name, label, icon, disabled, focus).when(!disabled, |el| {
            el.on_click(cx.listener(move |view, _, w, cx| {
                mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                w.focus(&more, cx);
                send(view, command.clone(), w, cx);
                cx.notify();
            }))
        }));
    }
    super::overflow::OverflowList {
        menu: RemoteDesktopToolbarPopover::Overflow,
        body: list,
        scroll: session.overflow.scroll.clone(),
        controls: order,
        triggers: session.triggers.clone(),
    }.into_any_element()
}
