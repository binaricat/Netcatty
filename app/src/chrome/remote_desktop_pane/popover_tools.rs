use super::*;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod folders;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_popover_tools<V: 'static>(
    tokens: &NetcattyTokens,
    ui_tokens: &UiTokens,
    session_id: &str,
    host_id: &str,
    protocol: HostProtocol,
    resolution_label: &str,
    popover: RemoteDesktopToolbarPopover,
    status: SessionStatus,
    session_ui: &RemoteDesktopSessionUi,
    telemetry: &RemoteDesktopTelemetry,
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))] shared_folders: &[RemoteDesktopSharedFolder],
    #[cfg(any(target_os = "linux", target_os = "macos", windows))] drives: Option<netcatty_transport::remote_desktop::DriveControl>,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (bool, f32, AnyElement) {
    let rd_messages = netcatty_ui::i18n::Messages::current(cx);
    let is_rdp = protocol == HostProtocol::Rdp;
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover_bg = ui_tokens.subtle_hover();
    let _ = (is_rdp, host_id, fg, hover_bg);
    match popover {
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        RemoteDesktopToolbarPopover::SharedFolders => {
            let body = folders::render(tokens, ui_tokens, drives, status, session_ui, on_action, cx);
            (false,500.0,body.into_any_element())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        RemoteDesktopToolbarPopover::SharedFolders => {
            let hid_add = host_id.to_string();
            let weak_add = cx.weak_entity();
            (
                false,
                500.0,
                div()
                    .w(px(288.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(4.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(rd_messages.text("remoteDesktop.sharedFolders.title")),
                            )
                            .child(
                                NcButton::new("rd-sf-add-btn", ui_tokens)
                                    .variant(NcButtonVariant::Outline)
                                    .size(NcButtonSize::Xs)
                                    .icon(IconName::FolderPlus)
                                    .label(rd_messages.text("remoteDesktop.sharedFolders.add"))
                                    .on_click(move |_, _, cx| {
                                        let hid = hid_add.clone();
                                        let weak = weak_add.clone();
                                        let rx = cx.prompt_for_paths(PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: Some("Select Shared Folder".into()),
                                        });
                                        cx.spawn(async move |cx| {
                                            if let Ok(Ok(Some(paths))) = rx.await {
                                                if let Some(dir) = paths.into_iter().next() {
                                                    let name = dir
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or("Shared")
                                                        .to_string();
                                                    add_shared_folder(
                                                        &hid,
                                                        name,
                                                        dir.to_string_lossy().to_string(),
                                                        false,
                                                    );
                                                    let _ = weak.update(cx, |_, cx| cx.notify());
                                                }
                                            }
                                        })
                                        .detach();
                                    }),
                            ),
                    )
                    .when(shared_folders.is_empty(), |this| {
                        this.child(
                            div()
                                .px(px(6.0))
                                .py(px(10.0))
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(rd_messages.text("remoteDesktop.sharedFolders.empty")),
                        )
                    })
                    .children(shared_folders.iter().map(|folder| {
                        let hid_ro = host_id.to_string();
                        let fid_ro = folder.id.clone();
                        let weak_ro = cx.weak_entity();
                        let hid_rm = host_id.to_string();
                        let fid_rm = folder.id.clone();
                        let weak_rm = cx.weak_entity();
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(tokens.border.alpha(0.55))
                            .bg(tokens.muted.alpha(0.28))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .child(folder.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child("RO"),
                                            )
                                            .child(
                                                NcSwitch::new(
                                                    SharedString::from(format!(
                                                        "rd-sf-ro-{}",
                                                        folder.id
                                                    )),
                                                    folder.read_only,
                                                    ui_tokens,
                                                )
                                                .size(NcSwitchSize::Compact)
                                                .on_change(move |val, _, cx| {
                                                    toggle_shared_folder_read_only(
                                                        &hid_ro, &fid_ro, val,
                                                    );
                                                    let _ =
                                                        weak_ro.update(cx, |_, cx| cx.notify());
                                                }),
                                            )
                                            .child(
                                                NcButton::new(
                                                    SharedString::from(format!(
                                                        "rd-sf-rm-{}",
                                                        folder.id
                                                    )),
                                                    ui_tokens,
                                                )
                                                .variant(NcButtonVariant::Ghost)
                                                .size(NcButtonSize::IconXs)
                                                .icon(IconName::Trash)
                                                .on_click(move |_, _, cx| {
                                                    remove_shared_folder(&hid_rm, &fid_rm);
                                                    let _ =
                                                        weak_rm.update(cx, |_, cx| cx.notify());
                                                }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT_FAMILY)
                                    .text_size(px(10.0))
                                    .text_color(muted)
                                    .truncate()
                                    .child(folder.path.clone()),
                            )
                    }))
                    .into_any_element(),
            )
        }
        RemoteDesktopToolbarPopover::Audio => {
            let sid_mute = session_id.to_string();
            let weak_mute = cx.weak_entity();
            let sid_vol = session_id.to_string();
            let weak_vol = cx.weak_entity();
            let vol_pct = ((if session_ui.audio_muted {
                0.0
            } else {
                session_ui.audio_volume
            }) * 100.0)
                .round() as u32;
            let muted_now=session_ui.audio_muted;
            let level=if muted_now{0.}else{session_ui.audio_volume};
            (true,530.,div().w(px(190.)).p(px(4.)).flex().flex_col()
                .child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).line_height(px(16.)).text_color(fg)
                    .child(Icon::new(IconName::Volume2).size(px(13.)).text_color(rgb(0x0ea5e9)))
                    .child(div().flex_1().child(rd_messages.text("remoteDesktop.toolbar.audio")))
                    .child(div().font_family(MONO_FONT_FAMILY).text_size(px(11.)).text_color(muted).child(format!("{vol_pct}%"))))
                .child(div().mt(px(10.)).child(NcSlider::new("rd-audio-vol-slider",level,0.,1.,ui_tokens)
                    .step(0.05).html_range("Volume")
                    .on_change(move|val,_,cx|{
                        mutate_session_ui(&sid_vol,cx,|s|{s.audio_volume=val.clamp(0.,1.);if val>0.{s.audio_muted=false;}});
                        let _=weak_vol.update(cx,|_,cx|cx.notify());
                    })))
                .child(div().mt(px(8.)).flex().justify_end().child(NcButton::new("rd-audio-mute-btn",ui_tokens)
                    .variant(NcButtonVariant::Outline).size(NcButtonSize::Xs).height(px(24.)).font_size(px(11.)).icon_size(px(11.))
                    .icon(if muted_now{IconName::Volume2}else{IconName::VolumeX})
                    .label(rd_messages.text(if muted_now{"remoteDesktop.toolbar.unmute"}else{"remoteDesktop.toolbar.mute"}))
                    .on_click(move|_,_,cx|{
                        mutate_session_ui(&sid_mute,cx,|s|s.audio_muted=!s.audio_muted);
                        let _=weak_mute.update(cx,|_,cx|cx.notify());
                    }))).into_any_element())
        }
        RemoteDesktopToolbarPopover::Telemetry => {
            let mono = if cfg!(target_os="macos") { "Menlo" } else { MONO_FONT_FAMILY };
            let tier = classify_network_quality_tier(telemetry.rtt_ms);
            let accent = network_color(tier, muted);
            let rtt_display = telemetry
                .rtt_ms
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| format!("{}ms", v.round() as u64))
                .unwrap_or_else(|| "--".to_string());
            let metric_cell = |label: &'static str, value: String, color: Hsla| {
                div()
                    .flex()
                    .flex_col().flex_1().min_w_0()
                    .line_height(px(14.))
                    .child(div().text_size(px(10.0)).text_color(muted).child(label))
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(value),
                    )
            };
            (
                true,
                16.0,
                div()
                    .w(px(238.)).p(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex().items_center().gap(px(6.)).child(network_bars(tier, muted))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(rd_messages.text("remoteDesktop.network.title")),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .line_height(px(16.))
                                    .rounded(px(4.0))
                                    .border_1().border_color(accent.alpha(0.3))
                                    .bg(accent.alpha(0.12)).text_color(accent)
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(rd_messages.text(match tier {
                                    NetworkQualityTier::Excellent => "remoteDesktop.network.quality.excellent",
                                    NetworkQualityTier::Good => "remoteDesktop.network.quality.good",
                                    NetworkQualityTier::Fair => "remoteDesktop.network.quality.fair",
                                    NetworkQualityTier::Poor => "remoteDesktop.network.quality.poor",
                                    NetworkQualityTier::Unknown => "remoteDesktop.network.quality.unknown",
                                })),
                            ),
                    )
                    .child(
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(tokens.border.alpha(0.55))
                            .bg(tokens.muted.alpha(0.30))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row().gap(px(6.))
                                    .justify_between()
                                    .child(metric_cell(rd_messages.text("remoteDesktop.network.latency"), rtt_display, fg))
                                    .child(metric_cell(
                                        rd_messages.text("remoteDesktop.network.resolution"),
                                        resolution_label.to_string(),
                                        fg,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row().gap(px(6.))
                                    .justify_between()
                                    .child(metric_cell(
                                        rd_messages.text("remoteDesktop.network.downlink"),
                                        format_bandwidth_bps(telemetry.rx_bps),
                                        rgb(EMERALD_400).into(),
                                    ))
                                    .child(metric_cell(
                                        rd_messages.text("remoteDesktop.network.uplink"),
                                        format_bandwidth_bps(telemetry.tx_bps),
                                        rgb(SKY_400).into(),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row().gap(px(6.))
                                    .justify_between()
                                    .child(metric_cell(
                                        rd_messages.text("remoteDesktop.network.totalRx"),
                                        format_transfer_bytes(telemetry.total_rx_bytes as f64),
                                        fg,
                                    ))
                                    .child(metric_cell(
                                        rd_messages.text("remoteDesktop.network.totalTx"),
                                        format_transfer_bytes(telemetry.total_tx_bytes as f64),
                                        fg,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(tokens.border.alpha(0.55))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .font_family(mono)
                            .text_size(px(11.)).line_height(px(16.))
                            .text_color(muted)
                            .child(if telemetry.fps > 0.0 {
                                format!(
                                    "{} · {} FPS",
                                    protocol.badge_label(),
                                    telemetry.fps.round() as u32
                                )
                            } else {
                                protocol.badge_label().to_string()
                            })
                            .child(div().flex().items_center().gap(px(6.))
                                .when(session_ui.encrypted, |d| d.child(
                                    div().flex().items_center().gap(px(2.)).text_color(rgb(EMERALD_500))
                                        .child(Icon::new(IconName::Lock).size(px(10.)))
                                        .child(session_ui.rdp_security.unwrap_or_else(|| rd_messages.text("remoteDesktop.network.tlsEncrypted")))))
                                .when(!session_ui.encrypted, |d| d.children(session_ui.rdp_security))
                                .when(session_ui.tunneled, |d| d.child(
                                    div().flex().items_center().gap(px(2.)).text_color(rgb(EMERALD_500))
                                        .child(Icon::new(IconName::Network).size(px(10.)))
                                        .child("SSH")))),
                    )
                    .into_any_element(),
            )
        }
        _ => (false, 0.0, div().into_any_element()),
    }
}
