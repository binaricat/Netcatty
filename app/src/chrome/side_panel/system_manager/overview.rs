use super::*;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};

pub(super) fn storage(gb: Option<f64>) -> String {
    match gb.filter(|v| v.is_finite()) {
        Some(v) if v >= 1024. => format!("{:.1} TB", v / 1024.),
        Some(v) if v >= 10. => format!("{} GB", v.round()),
        Some(v) => format!("{v:.1} GB"),
        None => "--".into(),
    }
}

pub(super) fn network_gauge(speed: f64) -> f32 {
    ((speed.max(0.) + 1.).log10() * 14.).min(100.) as f32
}

fn trend_points(samples: &[f32], max: Option<f32>) -> Vec<(f32, f32)> {
    let ceiling = max.unwrap_or_else(|| {
        samples
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(1., f32::max)
    });
    let start = [0., samples.first().copied().unwrap_or_default()];
    let values = if samples.len() < 2 {
        &start[..]
    } else {
        samples
    };
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let value = if v.is_finite() {
                v.clamp(0., ceiling)
            } else {
                0.
            };
            let x = i as f32 * 120. / (values.len() - 1) as f32;
            let y = 32. - value / ceiling * 30.;
            ((x * 10.).round() / 10., (y * 10.).round() / 10.)
        })
        .collect()
}

fn trend(samples: &[f32], max: Option<f32>, ink: Hsla) -> impl IntoElement {
    let points = trend_points(samples, max);
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let scale = (f32::from(b.size.width) / 120.).min(f32::from(b.size.height) / 34.);
            if scale <= 0. {
                return;
            }
            let at = |x: f32, y: f32| {
                point(
                    b.center().x + px((x - 60.) * scale),
                    b.center().y + px((y - 17.) * scale),
                )
            };
            let mut area = PathBuilder::fill();
            let mut line = PathBuilder::stroke(px(2.5 * scale));
            if let PathStyle::Stroke(opts) = &mut line.style {
                opts.line_cap = LineCap::Round;
                opts.line_join = LineJoin::Round;
            }
            area.move_to(at(0., 34.));
            for (i, &(x, y)) in points.iter().enumerate() {
                let p = at(x, y);
                area.line_to(p);
                if i == 0 {
                    line.move_to(p);
                } else {
                    line.line_to(p);
                }
            }
            area.line_to(at(120., 34.));
            area.close();
            if let Ok(shape) = area.build() {
                w.paint_path(shape, ink.alpha(0.10));
            }
            if let Ok(shape) = line.build() {
                w.paint_path(shape, ink);
            }
        },
    )
    .w_full()
    .h(px(36.))
    .flex_shrink_0()
}

fn gauge(value: Option<f32>, ink: Hsla, tokens: &NetcattyTokens) -> Div {
    let track = tokens.muted.alpha(0.7);
    let sweep = value.unwrap_or_default().clamp(0., 100.) / 100.;
    div()
        .relative()
        .size(px(64.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .text_color(tokens.foreground)
        .text_size(px(12.))
        .line_height(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| {
                    let center = b.center();
                    let radius = b.size.width * (18. / 44.);
                    let top = point(center.x, center.y - radius);
                    let radii = point(radius, radius);
                    for (fraction, color) in [(1., track), (sweep, ink)] {
                        if fraction <= 0. {
                            continue;
                        }
                        let mut path = PathBuilder::stroke(b.size.width * (5. / 44.));
                        if let PathStyle::Stroke(opts) = &mut path.style {
                            opts.line_cap = LineCap::Round;
                        }
                        path.move_to(top);
                        if fraction >= 1. {
                            path.arc_to(
                                radii,
                                px(0.),
                                false,
                                true,
                                point(center.x, center.y + radius),
                            );
                            path.arc_to(radii, px(0.), false, true, top);
                        } else {
                            let angle = fraction * std::f32::consts::TAU;
                            path.arc_to(
                                radii,
                                px(0.),
                                fraction > 0.5,
                                true,
                                point(
                                    center.x + radius * angle.sin(),
                                    center.y - radius * angle.cos(),
                                ),
                            );
                        }
                        if let Ok(shape) = path.build() {
                            w.paint_path(shape, color);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(telemetry::format_percent(value))
}

pub(super) fn metric_card(
    tokens: &NetcattyTokens,
    icon: IconName,
    title: &'static str,
    value: String,
    detail: String,
    percent: Option<f32>,
    samples: &[f32],
    color: Hsla,
) -> Div {
    let max = if matches!(icon, IconName::Network) {
        None
    } else {
        Some(100.)
    };
    div()
        .flex_1()
        .min_w_0()
        .h(px(136.))
        .p(px(12.))
        .rounded(px(8.4))
        .bg(tokens.muted.alpha(0.2))
        .border_1()
        .border_color(tokens.border.alpha(0.6))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .h(px(66.))
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .text_color(tokens.muted_foreground)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(16.5))
                                .gap(px(6.))
                                .mb(px(8.))
                                .text_size(px(11.))
                                .line_height(px(16.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(Icon::new(icon).size(px(13.)).text_color(color))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(18.))
                                .line_height(px(22.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.foreground)
                                .truncate()
                                .child(value),
                        )
                        .child(
                            div()
                                .mt(px(4.))
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .truncate()
                                .child(detail),
                        ),
                )
                .child(gauge(percent, color, tokens)),
        )
        .child(trend(samples, max, color))
}

pub(super) fn bar(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: Option<f32>,
    tokens: &NetcattyTokens,
) -> AnyElement {
    let label = label.into();
    let value = value.filter(|p| p.is_finite());
    let pct = value.unwrap_or_default().clamp(0., 100.);
    let ink = if pct > 85. {
        tokens.destructive.alpha(0.8)
    } else if pct > 60. {
        Hsla::from(rgb(0xfe9a00)).alpha(0.8)
    } else {
        tokens.primary.alpha(0.75)
    };
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(8.))
        .text_size(px(10.))
        .line_height(px(15.))
        .text_color(tokens.muted_foreground)
        .when(!label.is_empty(), |el| {
            el.child(div().w(px(28.)).flex_shrink_0().child(label))
        })
        .child(
            div()
                .flex_1()
                .min_w(px(48.))
                .h(px(4.))
                .rounded_full()
                .bg(tokens.muted.alpha(0.5))
                .child(
                    div()
                        .h_full()
                        .w(relative(pct / 100.))
                        .rounded_full()
                        .bg(ink),
                ),
        )
        .child(
            div().w(px(40.)).flex_shrink_0().text_right().child(
                value
                    .map(|v| format!("{v:.1}%"))
                    .unwrap_or_else(|| "--".into()),
            ),
        )
        .into_any_element()
}

pub(super) fn render(
    tokens: &NetcattyTokens,
    telemetry: Option<&telemetry::AttemptTelemetry>,
    local: bool,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let error = telemetry
        .and_then(|t| t.overview_error.as_ref())
        .filter(|_| !telemetry.is_some_and(|t| t.overview_loading));
    let Some((stats, history)) =
        telemetry.and_then(|t| Some((t.overview.as_ref()?, &t.overview_history)))
    else {
        if let Some(error) = error {
            return system_error_state(
                tokens,
                error.clone().into(),
                dispatch,
                messages.text("history.action.retry"),
            );
        }
        return list_row::loading_message(tokens, messages.text("systemManager.overview.loading"));
    };
    let sky = rgb(0x00a6f4).into();
    let amber = rgb(0xfe9a00).into();
    let cyan = rgb(0x00b8db).into();
    let muted = tokens.muted_foreground;
    let fg = tokens.foreground;
    let memory = telemetry::ratio_percent(stats.mem_used_mb, stats.mem_total_mb);
    let network = stats.net_rx_speed + stats.net_tx_speed;
    let series =
        |f: fn(&telemetry::OverviewHistoryPoint) -> f32| history.iter().map(f).collect::<Vec<_>>();
    let memory_detail = |u, t| format!("{} / {}", telemetry::format_mb(u), telemetry::format_mb(t));
    let disk_detail = |u, t| format!("{} / {}", storage(u), storage(t));
    let traffic = |rx, tx| {
        format!(
            "{} {} · {} {}",
            messages.text("systemManager.overview.rx"),
            rx,
            messages.text("systemManager.overview.tx"),
            tx
        )
    };
    let rate = |rx, tx| {
        traffic(
            telemetry::format_throughput_bytes(Some(rx)),
            telemetry::format_throughput_bytes(Some(tx)),
        )
    };
    let info = |key, value: String| {
        div()
            .flex_1()
            .min_w_0()
            .h(px(51.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.4))
            .bg(tokens.background.alpha(0.7))
            .border_1()
            .border_color(tokens.border.alpha(0.5))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(muted)
                    .line_height(px(15.))
                    .child(messages.text(key)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(fg)
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(if value.is_empty() {
                        "--".to_string()
                    } else {
                        value
                    }),
            )
    };
    let section = |icon, color, key| {
        div()
            .flex_shrink_0()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(8.4))
            .border_1()
            .border_color(tokens.border.alpha(0.6))
            .bg(tokens.muted.alpha(0.2))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(fg)
                    .font_weight(FontWeight::MEDIUM)
                    .child(Icon::new(icon).size(px(13.)).text_color(color))
                    .child(messages.text(key)),
            )
    };
    let pair = || div().flex().w_full().flex_shrink_0().gap(px(8.));
    let row = |label: String, value: String| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .child(div().min_w_0().truncate().text_color(fg).child(label))
            .child(div().flex_shrink_0().text_color(muted).child(value))
    };
    let missing = |key| {
        div()
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(muted)
            .child(messages.text(key))
    };
    let load = stats
        .load_average
        .iter()
        .map(|n| format!("{n:.2}"))
        .collect::<Vec<_>>()
        .join(" / ");
    let latency = stats
        .latency_ms
        .filter(|v| v.is_finite())
        .map(|v| format!("{} ms", v.round()))
        .unwrap_or_default();
    let cores = stats
        .cpu_cores
        .filter(|n| *n > 0)
        .map(|n| messages.format("systemManager.overview.cores", &[("count", &n.to_string())]))
        .unwrap_or_else(|| "--".into());
    let scroll = window
        .use_keyed_state("sp-sys-overview-scroll-handle", cx, |_, _| {
            ScrollHandle::new()
        })
        .read(cx)
        .clone();
    let content = div()
        .id("sp-sys-overview-scroll")
        .track_scroll(&scroll)
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(12.))
        .pr(px(22.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    pair()
                        .child(metric_card(
                            tokens,
                            IconName::Cpu,
                            "CPU",
                            telemetry::format_percent(stats.cpu_percent),
                            cores,
                            stats.cpu_percent,
                            &series(|s| s.cpu),
                            sky,
                        ))
                        .child(metric_card(
                            tokens,
                            IconName::MemoryStick,
                            messages.text("systemManager.overview.memory"),
                            telemetry::format_percent(memory),
                            memory_detail(stats.mem_used_mb, stats.mem_total_mb),
                            memory,
                            &series(|s| s.memory),
                            rgb(0x00bc7d).into(),
                        )),
                )
                .child(
                    pair()
                        .child(metric_card(
                            tokens,
                            IconName::HardDrive,
                            messages.text("systemManager.overview.disk"),
                            telemetry::format_percent(stats.disk_percent),
                            disk_detail(stats.disk_used_gb, stats.disk_total_gb),
                            stats.disk_percent,
                            &series(|s| s.disk),
                            amber,
                        ))
                        .child(metric_card(
                            tokens,
                            IconName::Network,
                            messages.text("systemManager.overview.network"),
                            telemetry::format_throughput_bytes(Some(network)),
                            rate(stats.net_rx_speed, stats.net_tx_speed),
                            Some(network_gauge(network)),
                            &series(|s| s.network),
                            cyan,
                        )),
                ),
        )
        .when(!local || stats.disk_read_speed.is_some() || stats.disk_write_speed.is_some(), |el| {
            el.child(render_disk_io_summary(
                stats.disk_read_speed,
                stats.disk_write_speed,
                tokens,
                messages,
            ))
        })
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    pair()
                        .when(!local || !load.is_empty(), |row| row.child(info("systemManager.overview.load", load)))
                        .child(info(
                            "systemManager.overview.uptime",
                            telemetry::format_duration_compact(stats.uptime_secs, messages),
                        )),
                )
                .child(
                    pair()
                        .child(info("systemManager.overview.system", stats.os_name.clone()))
                        .child(info(
                            "systemManager.overview.kernel",
                            stats.kernel_release.clone(),
                        )),
                )
                .child(
                    pair()
                        .child(info(
                            "systemManager.overview.swap",
                            memory_detail(stats.swap_used_mb, stats.swap_total_mb),
                        ))
                        .when(!local, |row| row.child(info("systemManager.overview.latency", latency))),
                ),
        )
        .child(render_cpu_cores_card(
            &stats.cpu_per_core,
            stats.load_average.first().copied(),
            stats.cpu_cores,
            sky,
            tokens,
            messages,
        ))
        .child(
            section(IconName::HardDrive, amber, "systemManager.overview.disks")
                .when(stats.disks.is_empty(), |el| {
                    el.child(missing("systemManager.overview.noDisks"))
                })
                .children(stats.disks.iter().enumerate().map(|(idx, d)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(row(
                            d.mount_point.clone(),
                            disk_detail(Some(d.used_gb), Some(d.total_gb)),
                        ))
                        .child(bar(("sp-sys-ov-disk", idx), "", Some(d.percent), tokens))
                })),
        )
        .child(
            section(IconName::Network, cyan, "systemManager.overview.interfaces")
                .when(stats.net_interfaces.is_empty(), |el| {
                    el.child(missing("systemManager.overview.noInterfaces"))
                })
                .children(stats.net_interfaces.iter().take(5).map(|iface| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(row(
                            iface.name.clone(),
                            traffic(
                                telemetry::format_bytes_iec(Some(iface.rx_bytes as f64)),
                                telemetry::format_bytes_iec(Some(iface.tx_bytes as f64)),
                            ),
                        ))
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(15.))
                                .text_color(muted.alpha(0.8))
                                .text_right()
                                .child(rate(iface.rx_speed, iface.tx_speed)),
                        )
                })),
        )
        .child(
            section(
                IconName::Clock3,
                Hsla::from(rgb(ROSE_500)),
                "systemManager.overview.topProcesses",
            )
            .when(stats.top_processes.is_empty(), |el| {
                el.child(missing("systemManager.overview.noTopProcesses"))
            })
            .children(
                stats
                    .top_processes
                    .iter()
                    .take(5)
                    .enumerate()
                    .map(|(idx, p)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(row(p.command.clone(), format!("PID {}", p.pid)))
                            .child(bar(
                                ("sp-sys-ov-proc", idx),
                                "MEM",
                                Some(p.mem_percent),
                                tokens,
                            ))
                    }),
            ),
        );
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .when_some(error, |el, err| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(system_inline_error(tokens, err.clone())),
                    )
                    .child(
                        div()
                            .id("sp-sys-ov-retry-inline")
                            .cursor_pointer()
                            .px(px(8.))
                            .text_size(px(10.))
                            .on_click(move |_, w, cx| {
                                dispatch(SidePanelAction::SystemRefresh, w, cx)
                            })
                            .child(messages.text("history.action.retry")),
                    ),
            )
        })
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(content)
                .child(
                    Scrollbar::vertical(&scroll)
                        .id("sp-sys-overview-scrollbar")
                        .mode(ScrollbarMode::Always)
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(Hsla::transparent_black()))
                                .thumb(move |s| {
                                    s.bg(muted.alpha(0.32))
                                        .width(px(4.))
                                        .inset(px(3.))
                                        .radius(px(2.))
                                })
                                .thumb_hover(move |s| s.bg(muted.alpha(0.5)))
                                .thumb_active(move |s| s.bg(muted.alpha(0.55)))
                        }),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{network_gauge, storage, trend_points};

    #[test]
    fn trends_scale_network_to_observed_peak_and_percentage_to_100() {
        assert_eq!(trend_points(&[50.], Some(100.)), [(0., 32.), (120., 17.)]);
        assert_eq!(
            trend_points(&[0., 50., 25.], None),
            [(0., 32.), (60., 2.), (120., 17.)]
        );
        assert_eq!(
            trend_points(&[f32::NAN, 120.], Some(100.)),
            [(0., 32.), (120., 2.)]
        );
        assert_eq!(trend_points(&[0.; 24], None).len(), 24);
        assert_eq!(network_gauge(999.), 42.);
        assert_eq!(network_gauge(1e9), 100.);
        assert_eq!(network_gauge(0.), 0.);
    }

    #[test]
    fn storage_displays_units_for_both_used_and_total() {
        assert_eq!(storage(Some(0.2)), "0.2 GB");
        assert_eq!(storage(Some(491.8)), "492 GB");
        assert_eq!(storage(Some(2048.)), "2.0 TB");
        assert_eq!(storage(None), "--");
    }
}
