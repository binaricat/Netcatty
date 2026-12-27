use super::*;

fn reset_monitors(state: &mut RemoteDesktopSessionUi) {
    state.multi_monitor_mode = RdpMultiMonitorMode::Single;
    state.monitor_count = 1;
    state.layout_selected = false;
    state.requested_monitors.borrow_mut().clear();
    state.active_monitor_index = ActiveMonitorSelection::All;
}

fn select_fixed(state: &mut RemoteDesktopSessionUi, width: u16, height: u16) {
    reset_monitors(state);
    state.fixed_resolution = Some((width, height));
    if state.scaling_mode == ScalingMode::DynamicResize {
        state.scaling_mode = ScalingMode::Fit;
    }
    state.open_popover = None;
}

fn separator(border: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .h(px(1.))
        .my(px(8.))
        .bg(border.alpha(0.60))
}

fn remote_dimensions(is_rdp: bool, width: u16, height: u16) -> (u16, u16) {
    // The toolbar keeps its 200..8192 draft. The two canvases apply their own
    // constraints to the wire request (RDP even pixels, VNC 320x240 minimum).
    if is_rdp {
        (width & !1, height & !1)
    } else {
        (width.max(320), height.max(240))
    }
}

fn dimensions(fixed: Option<(u16, u16)>, resolution: &str) -> Option<(u16, u16)> {
    fixed.or_else(|| {
        let (w, h) = resolution.split_once('×')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    })
}

mod custom;
use super::super::overflow::OverflowList;
use custom::{Custom, Fields};

// Resolve the two text input handles in their owning window before the
// menu is painted. They sit between the preset grid and the Apply button.
#[derive(IntoElement)]
struct DisplayPanel {
    list: OverflowList,
    inputs: Option<(Fields, usize, usize)>,
}

impl RenderOnce for DisplayPanel {
    fn render(mut self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some((fields, index, row)) = self.inputs {
            let handles = fields
                .ensure(w, cx)
                .map(|field| (field.read(cx).focus_handle(cx), row));
            self.list.controls.splice(index..index, handles);
        }
        self.list
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn menu<V: 'static>(
    tokens: &NetcattyTokens,
    ui: &UiTokens,
    session_id: &str,
    is_rdp: bool,
    session: &RemoteDesktopSessionUi,
    resolution: &str,
    connected: bool,
    on_action: impl Fn(&mut V, RemoteDesktopAction, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> (bool, f32, AnyElement) {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let hover = tokens.muted.alpha(0.7);
    let primary = tokens.primary;
    let mut root = div()
        .w(px(238.))
        .flex()
        .flex_col()
        .text_color(fg)
        .text_size(px(12.))
        .line_height(px(16.));
    let can_resize = is_rdp || session.supports_dynamic_resize;
    let trigger = session.overflow.handle("rd-display-mode", cx);
    let mut controls = Vec::new();
    let mut inputs = None;
    let mut row = 0;
    let ring = tokens.ring;
    for (mode, label, icon, color) in [
        (
            ScalingMode::DynamicResize,
            "remoteDesktop.display.dynamic",
            IconName::Maximize2,
            rgb(0x3b82f6).into(),
        ),
        (
            ScalingMode::Fit,
            "remoteDesktop.display.fit",
            IconName::Scaling,
            rgb(0x14b8a6).into(),
        ),
        (
            ScalingMode::ActualSize,
            "remoteDesktop.display.actual",
            IconName::Maximize,
            rgb(0x0ea5e9).into(),
        ),
        (
            ScalingMode::Stretch,
            "remoteDesktop.display.stretch",
            IconName::Monitor,
            muted,
        ),
    ] {
        let active = session.scaling_mode == mode;
        let sid = session_id.to_owned();
        let disabled = mode == ScalingMode::DynamicResize && !can_resize;
        let focus = session.overflow.handle(scaling_mode_label(mode), cx);
        if !disabled {
            controls.push((focus.clone(), row));
        }
        let restore = trigger.clone();
        root = root.child(
            div()
                .id(SharedString::from(format!(
                    "rd-scale-{}",
                    scaling_mode_label(mode)
                )))
                .debug_selector(move || format!("rd-scale-{}", scaling_mode_label(mode)))
                .w_full()
                .h(px(28.))
                .flex_shrink_0()
                .when(row > 0, |el| el.mt(px(2.)))
                .role(Role::Button)
                .aria_label(m.text(label))
                .when(!disabled, |el| {
                    el.track_focus(&focus)
                        .tab_index(0)
                        .focus_visible(move |s| s.bg(ring.alpha(0.25)))
                })
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled, |el| {
                    el.cursor_pointer().hover(move |s| s.bg(hover))
                })
                .when(active, |el| {
                    el.bg(primary.alpha(0.15)).font_weight(FontWeight::MEDIUM)
                })
                .child(Icon::new(icon).size(px(13.)).text_color(color.alpha(0.85)))
                .child(div().flex_1().child(m.text(label)))
                .when(active, |el| {
                    el.child(Icon::new(IconName::Check).size(px(13.)).text_color(primary))
                })
                .when(disabled, |el| {
                    el.child(
                        div()
                            .debug_selector(|| "rd-dynamic-unsupported".into())
                            .text_size(px(10.))
                            .text_color(muted)
                            .child(m.text("remoteDesktop.display.unsupported")),
                    )
                })
                .when(!disabled, |el| {
                    el.on_click(cx.listener(move |_, _, w, cx| {
                        w.focus(&restore, cx);
                        cx.stop_propagation();
                        mutate_session_ui(&sid, cx, |s| {
                            s.scaling_mode = mode;
                            s.open_popover = None;
                            if mode == ScalingMode::DynamicResize {
                                reset_monitors(s);
                                s.fixed_resolution = None;
                                // The canvas emits one request after the next layout.
                                s.last_layout_request.set(None);
                            }
                        });
                        cx.notify();
                    }))
                }),
        );
        row += 1;
    }
    if can_resize {
        let w_key = format!("rd.custom_w.{session_id}");
        let h_key = format!("rd.custom_h.{session_id}");
        let current = dimensions(session.fixed_resolution, resolution);
        root = root.child(separator(tokens.border)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(4.))
                .mb(px(6.))
                .text_size(px(11.))
                .text_color(muted)
                .child(m.text("remoteDesktop.display.resolutionPresets"))
                .child(
                    div()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(10.))
                        .child(resolution.to_owned()),
                ),
        );
        row += 2;
        for (index, pair) in RDP_RESOLUTION_PRESETS.chunks(2).enumerate() {
            let mut presets = div()
                .px(px(4.))
                .flex()
                .flex_shrink_0()
                .gap(px(4.))
                .when(index > 0, |el| el.mt(px(4.)));
            for &preset in pair {
                let focus = session.overflow.handle(preset.label, cx);
                if connected {
                    controls.push((focus.clone(), row));
                }
                let restore = trigger.clone();
                let active = current == Some((preset.width, preset.height));
                let sid = session_id.to_owned();
                let cb = on_action.clone();
                let wk = w_key.clone();
                let hk = h_key.clone();
                presets = presets.child(
                    div()
                        .id(SharedString::from(format!(
                            "rd-res-{}x{}",
                            preset.width, preset.height
                        )))
                        .debug_selector(move || {
                            format!("rd-res-{}x{}", preset.width, preset.height)
                        })
                        .w(px(113.))
                        .h(px(24.66))
                        .role(Role::Button)
                        .when(connected, |el| {
                            el.track_focus(&focus)
                                .tab_index(0)
                                .focus_visible(move |s| s.border_color(ring))
                        })
                        .rounded(px(6.))
                        .border_1()
                        .border_color(tokens.border.alpha(0.6))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(11.))
                        .bg(tokens.secondary.alpha(0.3))
                        .text_color(fg.alpha(0.85))
                        .aria_label(preset.label)
                        .child(preset.label)
                        .when(active, |el| {
                            el.bg(primary.alpha(0.12))
                                .border_color(primary.alpha(0.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(primary)
                        })
                        .when(!connected, |el| el.opacity(0.45))
                        .when(connected, |el| {
                            el.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(cx.listener(move |v, _, w, cx| {
                                    cx.stop_propagation();
                                    w.focus(&restore, cx);
                                    UiInputRegistry::set_value(
                                        &wk,
                                        &preset.width.to_string(),
                                        w,
                                        cx,
                                    );
                                    UiInputRegistry::set_value(
                                        &hk,
                                        &preset.height.to_string(),
                                        w,
                                        cx,
                                    );
                                    mutate_session_ui(&sid, cx, |s| {
                                        select_fixed(s, preset.width, preset.height);
                                    });
                                    cb(
                                        v,
                                        RemoteDesktopAction::RequestResize {
                                            width: preset.width,
                                            height: preset.height,
                                        },
                                        w,
                                        cx,
                                    );
                                    cx.notify();
                                }))
                        }),
                );
            }
            root = root.child(presets);
            row += 1;
        }
        let sid = session_id.to_owned();
        let weak = cx.weak_entity();
        let fields = Fields {
            initial: current.unwrap_or((1920, 1080)),
            w_key,
            h_key,
        };
        inputs = Some((fields.clone(), controls.len(), row));
        let apply_focus = session.overflow.handle("rd-custom-res-apply", cx);
        if connected {
            controls.push((apply_focus.clone(), row));
        }
        row += 1;
        root = root.child(Custom {
            fields,
            enabled: connected,
            apply_focus,
            trigger: trigger.clone(),
            tokens: *ui,
            apply: Rc::new(move |dimensions, close, w, cx| {
                // Enter keeps the draft open. Apply is a PopoverClose even for an empty input.
                let Some((width, height)) = dimensions else {
                    if close {
                        mutate_session_ui(&sid, cx, |s| s.open_popover = None);
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    }
                    return;
                };
                mutate_session_ui(&sid, cx, |s| {
                    select_fixed(s, width, height);
                    if !close {
                        s.open_popover = Some(RemoteDesktopToolbarPopover::Display);
                    }
                });
                let (width, height) = remote_dimensions(is_rdp, width, height);
                let _ = weak.update(cx, |v, cx| {
                    on_action(
                        v,
                        RemoteDesktopAction::RequestResize { width, height },
                        w,
                        cx,
                    );
                    cx.notify();
                });
            }),
        });
    }
    if is_rdp {
        let sid = session_id.to_owned();
        let weak = cx.weak_entity();
        let hidpi = session.overflow.handle("rd-hidpi-sw", cx);
        controls.push((hidpi.clone(), row + 1));
        root = root.child(separator(tokens.border)).child(
            div()
                .px(px(6.))
                .py(px(4.))
                .flex()
                .items_center()
                .justify_between()
                .child(m.text("remoteDesktop.display.highDpi"))
                .child(
                    NcSwitch::new("rd-hidpi-sw", session.high_dpi, ui)
                        .labelled_focus(hidpi.clone(), m.text("remoteDesktop.display.highDpi"))
                        .on_change(move |val, w, cx| {
                            w.focus(&hidpi, cx);
                            mutate_session_ui(&sid, cx, |s| s.high_dpi = val);
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        }),
                ),
        );
        let local_count = cx.displays().len().max(1);
        root = root.child(separator(tokens.border)).child(
            div()
                .px(px(4.))
                .text_size(px(11.))
                .text_color(muted)
                .child(m.text("remoteDesktop.display.multiMonitor")),
        );
        row += 4;
        for mode in RdpMultiMonitorMode::ALL {
            let active = session.multi_monitor_mode == mode;
            let sid = session_id.to_owned();
            let label = match mode {
                RdpMultiMonitorMode::Single => m.text("remoteDesktop.display.monitorSingle"),
                RdpMultiMonitorMode::Dual => m.text("remoteDesktop.display.monitorDual"),
                RdpMultiMonitorMode::AllLocal if local_count > 1 => {
                    m.text("remoteDesktop.display.monitorAllLocalCount")
                }
                RdpMultiMonitorMode::AllLocal => m.text("remoteDesktop.display.monitorAllLocal"),
            }
            .replace("{count}", &local_count.to_string());
            let focus = session.overflow.handle(mode.label(), cx);
            let restore = trigger.clone();
            if connected {
                controls.push((focus.clone(), row));
            }
            row += 1;
            root = root.child(
                div()
                    .id(SharedString::from(format!("rd-mm-{}", mode.label())))
                    .debug_selector(move || format!("rd-mm-{}", mode.label()))
                    .h(px(22.66))
                    .mx(px(4.))
                    .mt(px(4.))
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .when(connected, |el| {
                        el.track_focus(&focus)
                            .tab_index(0)
                            .focus_visible(move |s| s.bg(ring.alpha(0.25)))
                    })
                    .px(px(8.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .when(active, |el| {
                        el.bg(tokens.accent.alpha(0.70))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .child(Icon::new(IconName::Monitor).size(px(12.)).text_color(muted))
                    .child(div().flex_1().child(label))
                    .when(active, |el| {
                        el.child(Icon::new(IconName::Check).size(px(12.)).text_color(primary))
                    })
                    .when(!connected, |el| el.opacity(0.45))
                    .when(connected, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |_, _, w, cx| {
                                w.focus(&restore, cx);
                                cx.stop_propagation();
                                mutate_session_ui(&sid, cx, |s| {
                                    s.multi_monitor_mode = mode;
                                    s.layout_selected = true;
                                    s.requested_monitors.borrow_mut().clear();
                                    s.monitor_count = match mode {
                                        RdpMultiMonitorMode::Single => 1,
                                        RdpMultiMonitorMode::Dual => 2,
                                        RdpMultiMonitorMode::AllLocal => local_count,
                                    };
                                    s.active_monitor_index = ActiveMonitorSelection::All;
                                    s.fixed_resolution = None;
                                    if s.monitor_count > 1
                                        && s.scaling_mode == ScalingMode::DynamicResize
                                    {
                                        s.scaling_mode = ScalingMode::Fit;
                                    }
                                    s.open_popover = None;
                                });
                                cx.notify();
                            }))
                    }),
            );
        }
    }
    (
        false,
        320.,
        DisplayPanel {
            list: OverflowList {
                menu: RemoteDesktopToolbarPopover::Display,
                body: root,
                scroll: session.overflow.scroll.clone(),
                controls,
                triggers: session.triggers.clone(),
            },
            inputs,
        }
        .into_any_element(),
    )
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn resolution_preset_uses_live_dimensions_until_fixed() {
    assert_eq!(dimensions(None, "1920×1080"), Some((1920, 1080)));
    assert_eq!(dimensions(Some((800, 600)), "1920×1080"), Some((800, 600)));
    assert_eq!(dimensions(None, "--"), None);
    assert_eq!(remote_dimensions(false, 200, 200), (320, 240));
    assert_eq!(remote_dimensions(true, 1001, 801), (1000, 800));
}
