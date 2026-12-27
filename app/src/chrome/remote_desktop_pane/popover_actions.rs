use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_popover_actions<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    protocol: HostProtocol,
    host_title: &str,
    hostname: &str,
    port: u16,
    resolution_label: &str,
    popover: RemoteDesktopToolbarPopover,
    status: SessionStatus,
    recording: bool,
    stopping_recording: bool,
    session_ui: &RemoteDesktopSessionUi,
    ai_state: &RemoteDesktopAiControlState,
    audit_count: usize,
    live_frame: Option<Arc<DesktopSurface>>,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (bool, f32, AnyElement) {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = ui_tokens.subtle_hover();
    let _ = (
        is_rdp,
        host_title,
        hostname,
        port,
        resolution_label,
        status,
        recording,
        stopping_recording,
        fg,
        muted,
        hover_bg,
    );
    let menu_item =
        |id: &'static str, icon: IconName, color: u32, label: &'static str, count: usize| {
            let title = rd_messages.text(label);
            NcButton::new(id, ui_tokens)
                .variant(NcButtonVariant::Ghost)
                .size(NcButtonSize::Xs)
                .full_width()
                .height(px(28.))
                .accessibility_label(title)
                .content(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .child(Icon::new(icon).size(px(13.)).text_color(rgb(color)))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .when(count > 0, |d| {
                            d.child(
                                div()
                                    .rounded_full()
                                    .px(px(6.))
                                    .text_size(px(10.))
                                    .text_color(tokens.primary)
                                    .bg(tokens.primary.alpha(0.15))
                                    .child(count.to_string()),
                            )
                        }),
                )
        };
    let label = if host_title.is_empty() { hostname } else { host_title };
    match popover {
        RemoteDesktopToolbarPopover::Screenshot => {
            let sid_copy_png = session_id.to_string();
            let sid_save_png = session_id.to_string();
            let host_name = label.to_owned();
            let copy = on_action.clone();
            let save = on_action.clone();
            let has_frame = live_frame.is_some();
            (
                true,
                16.0,
                div()
                    .w(px(194.0))
                    .flex()
                    .flex_col()
                    .gap(px(0.))
                    .child(
                        menu_item(
                            "rd-shot-copy-png",
                            IconName::ClipboardCopy,
                            0xea5e9,
                            "remoteDesktop.toolbar.copyScreenshot",
                            0,
                        )
                        .disabled(!has_frame)
                        .on_click(cx.listener(move |view, _, w, cx| {
                            mutate_session_ui(&sid_copy_png, cx, |s| s.open_popover = None);
                            copy(view, RemoteDesktopAction::Screenshot { save_title: None }, w, cx);
                            cx.notify();
                        })),
                    )
                    .child(
                        menu_item(
                            "rd-shot-save-png",
                            IconName::Download,
                            0x10b981,
                            "remoteDesktop.toolbar.saveScreenshot",
                            0,
                        )
                        .disabled(!has_frame)
                        .on_click(cx.listener(move |view, _, w, cx| {
                            mutate_session_ui(&sid_save_png, cx, |s| s.open_popover = None);
                            save(view, RemoteDesktopAction::Screenshot {
                                save_title: Some(host_name.clone()),
                            }, w, cx);
                            cx.notify();
                        })),
                    )
                    .into_any_element(),
            )
        }
        RemoteDesktopToolbarPopover::AskAi => {
            let sid_full = session_id.to_string();
            let capture_ai = on_action.clone();
            let frame_full = live_frame.clone();
            let sid_snip = session_id.to_string();
            let release_snip = on_action.clone();
            let sid_chat = session_id.to_string();
            let open_chat = on_action.clone();
            let sid_audit = session_id.to_string();
            let weak_audit = cx.weak_entity();
            let sid_priv = session_id.to_string();
            let weak_priv = cx.weak_entity();
            let blocked = ai_state.ai_read_blocked;
            (
                true,
                16.0,
                div()
                    .w(px(222.0))
                    .flex()
                    .flex_col()
                    .gap(px(0.))
                    .child(
                        menu_item(
                            "rd-ai-send-fullscreen",
                            IconName::Camera,
                            0x3b82f6,
                            "ai.vision.captureFullAndAsk",
                            0,
                        )
                        .disabled(frame_full.is_none())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            mutate_session_ui(&sid_full, cx, |s| s.open_popover = None);
                            capture_ai(
                                view,
                                RemoteDesktopAction::AttachScreenToAi {
                                    session_id: sid_full.clone(),
                                    crop: None,
                                },
                                w,
                                cx,
                            );
                        })),
                    )
                    .child(
                        menu_item(
                            "rd-ai-snip-region",
                            IconName::Crop,
                            0xea5e9,
                            "ai.vision.snipRegionAndAsk",
                            0,
                        )
                        .disabled(live_frame.is_none())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            release_all_inputs(&sid_snip, view, w, cx, &release_snip);
                            mutate_session_ui(&sid_snip, cx, |s| {
                                s.open_popover = None;
                                s.grab = KeyboardGrab::Local;
                                s.snip_open = true;
                            });
                            cx.notify();
                        })),
                    )
                    .child(
                        menu_item(
                            "rd-ai-open-chat",
                            IconName::MessageSquare,
                            0x10b981,
                            "ai.vision.openAiChat",
                            0,
                        )
                        .on_click(cx.listener(move |view, _, w, cx| {
                            mutate_session_ui(&sid_chat, cx, |s| s.open_popover = None);
                            open_chat(
                                view,
                                RemoteDesktopAction::OpenAiChat(sid_chat.clone()),
                                w,
                                cx,
                            );
                        })),
                    )
                    .child(
                        menu_item(
                            "rd-ai-audit-log",
                            IconName::Clock,
                            0x6b6d4,
                            "remoteDesktop.ai.audit.menuItem",
                            audit_count,
                        )
                        .on_click(move |_, _, cx| {
                            mutate_session_ui(&sid_audit, cx, |s| {
                                s.open_popover = None;
                                s.audit_dialog_open = true;
                            });
                            let _ = weak_audit.update(cx, |_, cx| cx.notify());
                        }),
                    )
                    .child(div().h(px(1.0)).my(px(4.0)).bg(tokens.border.alpha(0.55)))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(6.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(if blocked { rgb(AMBER_400).into() } else { fg })
                                    .child(
                                        Icon::new(if blocked {
                                            IconName::ShieldOff
                                        } else {
                                            IconName::Eye
                                        })
                                        .size(px(13.0)),
                                    )
                                    .child(div().flex_1().min_w_0().whitespace_normal().child(
                                        rd_messages.text(if blocked {
                                            "ai.vision.privacyLockOn"
                                        } else {
                                            "ai.vision.privacyLockOff"
                                        }),
                                    )),
                            )
                            .child(
                                NcSwitch::new("rd-ai-privacy-sw", !blocked, ui_tokens).on_change(
                                    move |val, _, cx| {
                                        set_ai_read_blocked(&sid_priv, !val);
                                        let _ = weak_priv.update(cx, |_, cx| cx.notify());
                                    },
                                ),
                            ),
                    )
                    .into_any_element(),
            )
        }
        RemoteDesktopToolbarPopover::Overflow | RemoteDesktopToolbarPopover::Options => (
            true,
            105.,
            input_options::menu(
                tokens,
                ui_tokens,
                session_id,
                is_rdp,
                label,
                status,
                session_ui,
                popover == RemoteDesktopToolbarPopover::Overflow,
                recording,
                stopping_recording,
                live_frame,
                on_action,
                cx,
            ),
        ),
        _ => (false, 0.0, div().into_any_element()),
    }
}
