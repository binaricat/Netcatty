use super::*;

pub(super) fn menu<V: 'static>(
    ui: &UiTokens,
    id: &str,
    state: &RemoteDesktopSessionUi,
    is_rdp: bool,
    connected: bool,
    action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (bool, f32, AnyElement) {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let sid = id.to_owned();
    let weak = cx.weak_entity();
    let push = action.clone();
    let upload = action.clone();
    let writable = connected && !state.view_only;
    let mut body = div()
        .w(px(270.))
        .p(px(4.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .text_size(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    Icon::new(IconName::ClipboardCopy)
                        .size(px(13.))
                        .text_color(rgb(EMERALD_500)),
                )
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM)
                        .child(m.text("remoteDesktop.toolbar.clipboardSync")),
                )
                .child(
                    NcSwitch::new("rd-clipboard-sync-sw", state.clipboard_sync, ui).on_change(
                        move |enabled, _, cx| {
                            mutate_session_ui(&sid, cx, |s| s.clipboard_sync = enabled);
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        },
                    ),
                ),
        )
        .child(
            NcButton::new("rd-push-clipboard-now", ui)
                .variant(NcButtonVariant::Outline)
                .size(NcButtonSize::Xs)
                .full_width()
                .height(px(28.))
                .font_size(px(11.))
                .gap_px(px(6.))
                .icon(IconName::ClipboardCopy)
                .icon_size(px(12.))
                .label(m.text("remoteDesktop.clipboard.pushNow"))
                .disabled(!(writable && state.should_push_local_clipboard(true)))
                .on_click(cx.listener(move |v, _, w, cx| {
                    push(v, RemoteDesktopAction::SyncClipboard, w, cx)
                })),
        );
    if is_rdp {
        let mut files = div()
            .border_t_1()
            .border_color(ui.border.alpha(0.6))
            .pt(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(11.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(5.))
                            .text_color(ui.muted_foreground)
                            .child(
                                Icon::new(IconName::Download)
                                    .size(px(12.))
                                    .text_color(rgb(BLUE_500)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(m.text("remoteDesktop.toolbar.clipboardFiles")),
                            ),
                    )
                    .when(state.clipboard_files_enabled, |row| {
                        row.child(
                            NcButton::new("rd-clipboard-upload", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Xs)
                                .icon(IconName::Upload)
                                .icon_size(px(10.))
                                .gap_px(px(4.))
                                .height(px(24.))
                                .font_size(px(10.))
                                .label(m.text("remoteDesktop.clipboard.sendLocalFiles"))
                                .disabled(!writable)
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    upload(v, RemoteDesktopAction::OfferClipboardFiles(None), w, cx)
                                })),
                        )
                    }),
            );
        if let Some(x) = &state.clipboard_transfer {
            files = files.child(
                div()
                    .p(px(8.))
                    .bg(ui.secondary.alpha(0.6))
                    .rounded(px(6.))
                    .child(x.message.clone())
                    .when(x.phase == ClipboardTransferPhase::Transferring, |d| {
                        d.child(format!(" {}%", x.percent))
                            .child(
                                div()
                                    .mt(px(5.))
                                    .h(px(5.))
                                    .bg(ui.secondary)
                                    .rounded(px(3.))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(f32::from(x.percent) / 100.))
                                            .bg(rgb(BLUE_500))
                                            .rounded(px(3.)),
                                    ),
                            )
                            .child(format!(
                                "{} / {}",
                                format_transfer_bytes(x.transferred_bytes as f64),
                                format_transfer_bytes(x.total_bytes as f64)
                            ))
                    }),
            );
        }
        if state.remote_clipboard_files.is_empty() {
            files = files.child(
                div()
                    .line_height(px(18.))
                    .text_color(ui.muted_foreground)
                    .child(m.text(if state.clipboard_files_enabled {
                        "remoteDesktop.toolbar.clipboardFilesHint"
                    } else {
                        "remoteDesktop.clipboard.dropBlockedDisabled"
                    })),
            );
        } else {
            files = files.child(
                div()
                    .id("rd-offers")
                    .max_h(px(144.))
                    .overflow_y_scroll()
                    .children(state.remote_clipboard_files.iter().map(|file| {
                        let index = file.index;
                        let generation = file.generation;
                        let save = action.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(8.))
                            .py(px(4.))
                            .mb(px(4.))
                            .rounded(px(6.))
                            .bg(ui.secondary.alpha(0.4))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(file.name.clone()))
                                    .when_some(
                                        file.size.filter(|size| !file.is_directory && *size > 0),
                                        |d, size| {
                                            d.child(
                                                div()
                                                    .text_color(ui.muted_foreground)
                                                    .text_size(px(10.))
                                                    .child(format_transfer_bytes(size as f64)),
                                            )
                                        },
                                    ),
                            )
                            .when(!file.is_directory, |row| {
                                row.child(
                                    NcButton::new(
                                        SharedString::from(format!("rd-clipboard-save-{index}")),
                                        ui,
                                    )
                                    .variant(NcButtonVariant::Ghost)
                                    .size(NcButtonSize::IconXs)
                                    .icon(IconName::Download)
                                    .icon_size(px(11.))
                                    .accessibility_label(m.text("remoteDesktop.toolbar.saveFile"))
                                    .disabled(!connected)
                                    .on_click(cx.listener(
                                        move |v, _, w, cx| {
                                            save(
                                                v,
                                                RemoteDesktopAction::SaveClipboardFile {
                                                    generation,
                                                    index,
                                                },
                                                w,
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            })
                    })),
            );
        }
        body = body.child(files);
    }
    (false, 460., body.into_any_element())
}
