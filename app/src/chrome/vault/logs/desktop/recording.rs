use super::*;

fn item(icon: IconName, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(Icon::new(icon).size(px(12.)))
        .child(text.into())
}

fn group() -> Div {
    div().flex().flex_wrap().items_center().gap(px(12.))
}

pub(super) fn metadata(
    log: &ConnectionLogItem,
    clip: &Clip,
    resolution: Option<String>,
    audio: &'static str,
) -> Div {
    let meta = log.desktop.as_ref();
    let color: Hsla = rgb(if log.protocol == HostProtocol::Vnc {
        TEAL_400
    } else {
        BLUE_400
    })
    .into();
    group()
        .justify_between()
        .flex_shrink_0()
        .bg(rgb(0x171717))
        .border_t_1()
        .border_color(rgb(0x262626))
        .px(px(16.))
        .py(px(10.))
        .text_color(rgb(0xa3a3a3))
        .child(
            group()
                .child(
                    div()
                        .px(px(6.))
                        .rounded(px(6.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .border_1()
                        .border_color(color.alpha(0.3))
                        .bg(color.alpha(0.1))
                        .text_color(color)
                        .child(log.protocol_lower().to_uppercase()),
                )
                .child(
                    item(IconName::Server, log.hostname.clone())
                        .font_family("JetBrains Mono")
                        .text_color(rgb(0xe5e5e5)),
                )
                .when(!log.username.is_empty(), |e| {
                    e.child(item(IconName::User, log.username.clone()).text_color(rgb(0xd4d4d4)))
                })
                .when_some(resolution, |e, r| {
                    e.child(item(IconName::Monitor, r).font_family("JetBrains Mono"))
                })
                .when_some(
                    meta.and_then(|m| m.security_label.clone())
                        .filter(|s| !s.is_empty()),
                    |e, s| e.child(item(IconName::Lock, s)),
                )
                .when(meta.is_some_and(|m| m.tunneled == Some(true)), |e| {
                    e.child(item(IconName::Network, "SSH").text_color(rgb(0x34d399)))
                }),
        )
        .child(
            group()
                .child(item(
                    IconName::Clock,
                    format_recording_duration(clip.duration_ms),
                ))
                .when(clip.bytes > 0, |e| {
                    e.child(item(
                        IconName::HardDrive,
                        format_recording_bytes(clip.bytes),
                    ))
                })
                .when(clip.has_audio, |e| {
                    e.child(item(IconName::Volume2, audio).text_color(rgb(0x34d399)))
                }),
        )
}

pub(super) fn strip(
    ui: &UiTokens,
    clips: &[Clip],
    active: &Clip,
    count: String,
    dispatch: DesktopDispatch,
) -> impl IntoElement {
    div()
        .id("log-clip-strip")
        .flex()
        .flex_shrink_0()
        .overflow_x_scroll()
        .items_center()
        .gap(px(6.))
        .px(px(16.))
        .py(px(8.))
        .border_t_1()
        .border_color(rgb(0x262626))
        .bg(rgb(0x171717))
        .text_size(px(11.))
        .text_color(rgb(0xa3a3a3))
        .child(item(IconName::Video, count).mr(px(4.)).flex_shrink_0())
        .children(clips.iter().enumerate().map(|(i, c)| {
            let id = format!("log-clip-{}", c.id);
            let selected = c.id == active.id;
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_shrink_0()
                .cursor_pointer()
                .font_family("JetBrains Mono")
                .rounded(px(6.))
                .px(px(10.))
                .py(px(4.))
                .border_1()
                .border_color(rgb(0x262626))
                .when(selected, |e| {
                    e.border_color(ui.primary.alpha(0.6))
                        .bg(ui.primary.alpha(0.2))
                        .text_color(rgb(0xffffff))
                })
                .when(!selected, |e| {
                    let dispatch = dispatch.clone();
                    let clip_id = c.id.clone();
                    e.hover(|s| s.border_color(rgb(0x404040)).text_color(rgb(0xe5e5e5)))
                        .on_click(move |_, w, cx| {
                            dispatch(
                                ConnectionLogsAction::Desktop(Action::Seek(clip_id.clone(), 0)),
                                w,
                                cx,
                            )
                        })
                })
                .child(format!("#{}", i + 1))
                .child(format_recording_duration(c.duration_ms))
                .when(c.bytes > 0, |e| {
                    e.child(div().opacity(0.7).child(format_recording_bytes(c.bytes)))
                })
                .when(c.has_audio, |e| {
                    e.child(
                        Icon::new(IconName::Volume2)
                            .size(px(11.))
                            .text_color(rgb(0x34d399)),
                    )
                })
        }))
}
