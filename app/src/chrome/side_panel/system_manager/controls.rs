use super::*;

#[derive(Clone, Copy)]
pub(super) enum BadgeTone {
    Success,
    Warning,
    Info,
    Muted,
}

pub(super) fn status_badge(label: impl Into<SharedString>, tone: BadgeTone, tokens: &NetcattyTokens) -> AnyElement {
    let (bg, fg) = match tone {
        BadgeTone::Success => {
            let c: Hsla = rgb(EMERALD_500).into();
            (c.alpha(0.14), c)
        }
        BadgeTone::Warning => {
            let c: Hsla = rgb(AMBER_500).into();
            (c.alpha(0.14), c)
        }
        BadgeTone::Info => {
            let c: Hsla = rgb(SKY_500).into();
            (c.alpha(0.14), c)
        }
        BadgeTone::Muted => (tokens.secondary, tokens.muted_foreground),
    };

    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded_full()
        .bg(bg)
        .text_size(px(9.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .whitespace_nowrap()
        .child(label.into())
        .into_any_element()
}

#[derive(Clone, Copy)]
pub(super) enum RoundBtnTone {
    Default,
    Accent,
    Danger,
}

pub(super) fn round_icon_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    tone: RoundBtnTone,
    tokens: &NetcattyTokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (base_bg, base_fg, hover_bg, hover_fg) = match tone {
        RoundBtnTone::Default => (
            transparent_black(),
            tokens.muted_foreground,
            tokens.secondary,
            tokens.foreground,
        ),
        RoundBtnTone::Accent => (
            tokens.primary.alpha(0.12),
            tokens.primary,
            tokens.primary.alpha(0.22),
            tokens.primary,
        ),
        RoundBtnTone::Danger => {
            let rose: Hsla = rgb(ROSE_500).into();
            (rose.alpha(0.10), rose, rose.alpha(0.22), rose)
        }
    };

    div()
        .id(id)
        .w(px(24.0))
        .h(px(24.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(base_bg)
        .text_color(base_fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(Icon::new(icon).size(px(12.0)))
}

pub(super) fn panel_toolbar(
    tokens: &NetcattyTokens,
    filter_input: &Entity<gpui_kit::component::input::InputState>,
    dispatch: SidePanelDispatcher,
    extra: Option<AnyElement>,
    loading: bool,
) -> AnyElement {
    let ui = to_ui_tokens(tokens);
    let on_refresh = dispatch;
    div()
        .w_full()
        .px(px(8.0))
        .py(px(6.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(tokens.border.alpha(0.5))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div().flex_1().min_w_0().child(
                NcInput::new(filter_input, &ui)
                    .size(NcInputSize::Toolbar)
                    .leading_icon(IconName::Search),
            ),
        )
        .when_some(extra, |el, x| el.child(x))
        .child(if loading {
            div()
                .id("sp-sys-toolbar-refresh")
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(tokens.muted_foreground)
                .opacity(0.4)
                .child(list_row::spinning_icon(
                    "sp-refresh-spin",
                    IconName::RefreshCw,
                    14.,
                ))
        } else {
            toolbar_icon_btn(
                "sp-sys-toolbar-refresh",
                IconName::RefreshCw,
                tokens,
                move |_, window, cx| {
                    on_refresh(SidePanelAction::SystemRefresh, window, cx);
                },
            )
        })
        .into_any_element()
}

/// `SystemPanelUi.tsx` `SystemPanelIconButton`: `h-7 w-7 rounded-md` with a 14px icon, muted
/// foreground and `hover:bg-muted/60 hover:text-foreground`.
pub(super) fn toolbar_icon_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    tokens: &NetcattyTokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let hover_bg = tokens.muted.alpha(0.6);
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .flex_shrink_0()
        .rounded(px(RADIUS_MD))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(muted)
        .hover(move |s| s.bg(hover_bg).text_color(fg))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(Icon::new(icon).size(px(14.0)))
}

/// Bottom padding of a meta row. Electron's row is `py-1.5` + 16.5px leading + 1px border =
/// 29.5px: Chromium draws it on 30 pixel rows when it starts on a whole pixel (Ports, Services,
/// Tmux, Kubernetes) and on 29 when it starts on the half pixel after the Docker views' 33.5px
/// header row. GPUI snaps style lengths and the line height to whole pixels, so its natural
/// height is 29px and the whole-pixel case needs one more pixel below the text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MetaBottomPad {
    /// `py-1.5` (6px): the Docker views' 29-row meta bar, and the Processes bar whose 19px sort
    /// chips already make it 32px.
    Six,
    /// 7px: the 30-row meta bar.
    Seven,
}

/// `SystemPanelUi.tsx` `SystemPanelMetaBar` with an optional trailing element
/// (Processes sort chips, ports forwarded count, tmux version).
pub(super) fn panel_meta_bar_with_trailing(
    tokens: &NetcattyTokens,
    left: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    bottom_pad: MetaBottomPad,
) -> AnyElement {
    let bottom_pad = match bottom_pad {
        MetaBottomPad::Six => 6.0,
        MetaBottomPad::Seven => 7.0,
    };
    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .pt(px(6.0))
        .pb(px(bottom_pad))
        .min_h(px(28.0))
        .text_size(px(11.0))
        .line_height(px(16.5))
        .text_color(tokens.muted_foreground)
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .child(div().flex_1().min_w_0().truncate().child(left.into()))
        .when_some(trailing, |el, trailing| el.child(trailing))
        .into_any_element()
}

pub(super) fn panel_meta_bar(
    tokens: &NetcattyTokens,
    left: impl Into<SharedString>,
    right: impl Into<SharedString>,
    bottom_pad: MetaBottomPad,
) -> AnyElement {
    let right = right.into();
    let trailing = (!right.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .text_size(px(10.0))
            .line_height(px(15.0))
            .text_color(tokens.muted_foreground)
            .child(right)
            .into_any_element()
    });
    panel_meta_bar_with_trailing(tokens, left, trailing, bottom_pad)
}

pub(super) fn system_empty_state(
    tokens: &NetcattyTokens,
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    action: Option<(&'static str, SidePanelDispatcher)>,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let primary = tokens.primary;
    div()
        .flex_1()
        .min_h(px(140.0))
        .w_full()
        .px(px(16.0))
        .py(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .child(
            div()
                .w(px(32.0))
                .h(px(32.0))
                .rounded_full()
                .bg(tokens.secondary.alpha(0.55))
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(icon).size(px(15.0)).text_color(muted)),
        )
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(muted)
                .text_center()
                .child(subtitle.into()),
        )
        .when_some(action, |el, (label, dispatch)| {
            el.child(
                div()
                    .id(SharedString::from(format!("sp-sys-empty-action-{label}")))
                    .mt(px(4.0))
                    .px(px(10.0))
                    .h(px(24.0))
                    .rounded(px(6.0))
                    .bg(primary.alpha(0.14))
                    .text_color(primary)
                    .hover(move |s| s.bg(primary.alpha(0.22)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(move |_, window, cx| {
                        dispatch(SidePanelAction::SystemRefresh, window, cx);
                    })
                    .child(label),
            )
        })
        .into_any_element()
}

pub(super) fn system_error_state(
    tokens: &NetcattyTokens,
    message: SharedString,
    dispatch: SidePanelDispatcher,
    retry_label: impl Into<SharedString>,
) -> AnyElement {
    system_error_with_retry(tokens, message, dispatch, retry_label, false)
}

pub(super) fn system_error_with_retry(
    tokens: &NetcattyTokens,
    message: SharedString,
    dispatch: SidePanelDispatcher,
    retry_label: impl Into<SharedString>,
    loading: bool,
) -> AnyElement {
    let muted = tokens.muted_foreground;
    let hover_bg = tokens.muted.alpha(0.5);
    let hover_fg = tokens.foreground;
    div()
        .flex_1()
        .min_h(px(180.0))
        .w_full()
        .px(px(24.0))
        .py(px(40.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_color(muted)
        .child(
            Icon::new(IconName::Unplug)
                .size(px(24.0))
                .text_color(muted.alpha(0.4)),
        )
        .child(
            div()
                .mt(px(8.0))
                .max_w(px(260.0))
                .text_size(px(12.0))
                .line_height(px(20.0))
                .text_center()
                .child(message),
        )
        .child(
            div()
                .id("sp-sys-error-retry")
                .mt(px(12.0))
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.0))
                .text_color(muted)
                .when(loading, |el| {
                    el.opacity(0.5).child(list_row::spinning_icon(
                        "sp-retry-spin",
                        IconName::RefreshCw,
                        12.,
                    ))
                })
                .when(!loading, |el| {
                    el.hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            dispatch(SidePanelAction::SystemRefresh, window, cx);
                        })
                        .child(Icon::new(IconName::RefreshCw).size(px(12.0)))
                })
                .child(retry_label.into()),
        )
        .into_any_element()
}

/// `SystemPanelUi.tsx` `SystemPanelInlineError` as the Processes tab uses it: icon plus the
/// truncated message, no retry button (`ProcessManagerTab.tsx` passes no `onRetry`).
pub(super) fn system_inline_error(tokens: &NetcattyTokens, message: impl Into<SharedString>) -> AnyElement {
    let muted = tokens.muted_foreground;
    div()
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(11.0))
        .line_height(px(16.5))
        .text_color(muted)
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .bg(tokens.muted.alpha(0.2))
        .child(
            div()
                .flex_shrink_0()
                .child(Icon::new(IconName::Unplug).size(px(12.0)).text_color(muted.alpha(0.6))),
        )
        .child(div().flex_1().min_w_0().truncate().child(message.into()))
        .into_any_element()
}

pub(super) fn system_unavailable_state(
    tokens: &NetcattyTokens,
    icon: IconName,
    message: impl Into<SharedString>,
) -> AnyElement {
    let muted = tokens.muted_foreground;
    div()
        .w_full()
        .px(px(16.0))
        .py(px(40.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_color(muted)
        .text_center()
        .child(
            div()
                .mb(px(8.0))
                .child(Icon::new(icon).size(px(24.0)).text_color(muted.alpha(0.4))),
        )
        .child(
            div()
                .max_w(px(260.0))
                .text_size(px(12.0))
                .line_height(px(20.0))
                .child(message.into()),
        )
        .into_any_element()
}

/// Filter buttons in a flex row with no container chrome.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SegmentedSize {
    /// `px-2 py-0.5 rounded text-[10px]` — filter rows (19px tall).
    Filter,
}

pub(super) fn segmented_control<T: Copy + PartialEq + 'static>(
    id_prefix: &'static str,
    items: &[(T, &'static str)],
    active: T,
    tokens: &NetcattyTokens,
    size: SegmentedSize,
    on_pick: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let (height, pad_y, font, line_height, gap) = match size {
        SegmentedSize::Filter => (px(19.0), px(2.0), px(10.0), px(15.0), px(2.0)),
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(gap)
        .children(items.iter().enumerate().map(|(idx, &(val, label))| {
            let is_active = val == active;
            let cb = on_pick.clone();
            div()
                .id((SharedString::from(format!("{id_prefix}-{idx}")), idx))
                .h(height)
                .px(px(8.0))
                .py(pad_y)
                .rounded(px(4.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(font)
                .line_height(line_height)
                .when(is_active, |el| {
                    el.bg(tokens.secondary)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!is_active, |el| {
                    el.text_color(muted).hover(move |s| s.text_color(fg))
                })
                .on_click(move |_, window, cx| {
                    cb(val, window, cx);
                })
                .child(label)
        }))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 1. Overview Tab (`SystemOverviewTab.tsx` + `DiskIoSummary.tsx` + `ResourceBar.tsx`)
// ---------------------------------------------------------------------------

pub(super) fn compact_inline_resource_bar(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: Option<f32>,
    height_px: f32,
    danger: bool,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let label_str: SharedString = label.into();
    let has_label = !label_str.is_empty();
    let valid = value.filter(|v| v.is_finite());
    let pct = valid.map(|v| v.clamp(0.0, 100.0)).unwrap_or(0.0);
    let rose: Hsla = rgb(ROSE_500).into();
    let amber: Hsla = rgb(AMBER_500).into();
    let fill_color = if danger || pct > 85.0 {
        rose.alpha(0.85)
    } else if pct > 60.0 {
        amber.alpha(0.85)
    } else {
        tokens.primary.alpha(0.80)
    };
    let text_label = valid
        .map(|v| format!("{:.1}%", v.clamp(0.0, 100.0)))
        .unwrap_or_else(|| "--".to_string());

    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .when(has_label, |el| {
            el.child(
                div()
                    .w(px(30.0))
                    .flex_shrink_0()
                    .text_size(px(10.0))
                    .text_color(tokens.muted_foreground)
                    .truncate()
                    .child(label_str),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w(px(48.0))
                .h(px(height_px))
                .rounded_full()
                .bg(tokens.secondary.alpha(0.55))
                .overflow_hidden()
                .when(valid.is_some(), |track| {
                    track.child(
                        div()
                            .h_full()
                            .w(relative(pct / 100.0))
                            .rounded_full()
                            .bg(fill_color),
                    )
                }),
        )
        .child(
            div()
                .w(px(40.0))
                .flex_shrink_0()
                .font_family(MONO_FONT_FAMILY)
                .text_size(px(10.0))
                .text_right()
                .when(danger, |el| {
                    el.text_color(rose).font_weight(FontWeight::MEDIUM)
                })
                .when(!danger, |el| el.text_color(tokens.muted_foreground))
                .child(text_label),
        )
        .into_any_element()
}

/// Official `DiskIoSummary` (`components/systemManager/DiskIoSummary.tsx:7-23`):
/// inline muted strip placed between the 2x2 metric grid and InfoPills with `monitor.diskIoHint` tooltip.
pub(super) fn render_disk_io_summary(
    disk_read_speed: Option<f64>,
    disk_write_speed: Option<f64>,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    let hint = messages.text("monitor.diskIoHint");
    let read_label = format!(
        "{} {}",
        messages.text("monitor.diskRead"),
        telemetry::format_monitor_rate(disk_read_speed)
    );
    let write_label = format!(
        "{} {}",
        messages.text("monitor.diskWrite"),
        telemetry::format_monitor_rate(disk_write_speed)
    );
    div()
        .id("sp-sys-disk-io")
        .debug_selector(|| "sp-sys-disk-io".into())
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.0))
        .gap_y(px(2.0))
        .text_size(px(10.0))
        .line_height(px(15.))
        .text_color(tokens.muted_foreground)
        .tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
        .child(messages.text("monitor.diskIo"))
        .child(read_label)
        .child(write_label)
        .into_any_element()
}

/// Official CPU Cores card (`SystemOverviewTab.tsx:350-369`).
pub(super) fn render_cpu_cores_card(
    cpu_per_core: &[f32],
    load_one: Option<f32>,
    cpu_cores: Option<u32>,
    sky: Hsla,
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let load_percent = load_one.and_then(|l| {
        let cores = cpu_cores?;
        if cores == 0 || !l.is_finite() {
            return None;
        }
        Some(((l / cores as f32) * 100.0).clamp(0.0, 100.0))
    });
    let load_badge = match load_percent {
        Some(pct) => format!("{} {}", messages.text("systemManager.overview.load"), telemetry::format_percent(Some(pct))),
        None => messages.text("systemManager.overview.noData").to_string(),
    };

    let mut rows: Vec<AnyElement> = Vec::new();
    for (row_idx, pair) in cpu_per_core.chunks(2).enumerate() {
        let base = row_idx * 2;
        let first = overview::bar(
            ("sp-sys-cpu-core", base),
            format!("C{}", base + 1),
            Some(pair[0]),
            tokens,
        );
        let second = pair.get(1).copied().map(|v| {
            overview::bar(
                ("sp-sys-cpu-core", base + 1),
                format!("C{}", base + 2),
                Some(v),
                tokens,
            )
        });
        rows.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(first))
                .child(div().flex_1().min_w_0().when_some(second, |el, bar| el.child(bar)))
                .into_any_element(),
        );
    }

    div()
        .id("sp-sys-cpu-cores-card")
        .debug_selector(|| "sp-sys-cpu-cores-card".into())
        .w_full()
        .flex_shrink_0()
        .p(px(12.0))
        .rounded(px(8.4))
        .bg(tokens.muted.alpha(0.20))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(Icon::new(IconName::Cpu).size(px(13.0)).text_color(sky))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .child(messages.text("systemManager.overview.cpuCores")),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .line_height(px(15.))
                        .text_color(muted)
                        .child(load_badge),
                ),
        )
        .when(cpu_per_core.is_empty(), |el| {
            el.child(
                div()
                    .debug_selector(|| "sp-sys-cpu-cores-empty".into())
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(messages.text("systemManager.overview.noData")),
            )
        })
        .when(!cpu_per_core.is_empty(), |el| {
            el.child(
                div()
                    .id("sp-sys-cpu-cores-scroll")
                    .w_full()
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .pr(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(rows),
            )
        })
        .into_any_element()
}

// ---------------------------------------------------------------------------
// 2. Processes Tab (`ProcessManagerTab.tsx`)
// ---------------------------------------------------------------------------

