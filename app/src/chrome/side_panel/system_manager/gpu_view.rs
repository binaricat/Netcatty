use super::*;

pub(super) fn render_gpu_device_card(
    idx: usize,
    device: &netcatty_transport::system_manager::AcceleratorDeviceInfo,
    util_history: &[f32],
    mem_history: &[f32],
    tokens: &NetcattyTokens,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    use netcatty_transport::system_manager::AcceleratorVendor;

    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let emerald: Hsla = rgb(EMERALD_500).into();
    let orange: Hsla = rgb(ORANGE_500).into();
    let spark_color = match device.vendor {
        AcceleratorVendor::Ascend => orange,
        AcceleratorVendor::Nvidia => emerald,
    };

    let util_val = device
        .utilization_percent
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 100.0) as f32);
    let mem_pct = telemetry::ratio_percent(device.memory_used_mb, device.memory_total_mb);
    let mem_label = if device.vendor == AcceleratorVendor::Ascend {
        messages.text("systemManager.gpu.hbm")
    } else {
        messages.text("systemManager.gpu.memory")
    };
    let util_label = messages.text("systemManager.gpu.util");

    let health_badge = device.health.as_deref().filter(|s| !s.trim().is_empty()).map(|health| {
        let lower = health.to_ascii_lowercase();
        let tone = if lower.contains("ok") || lower.contains("healthy") || lower.contains("good") {
            BadgeTone::Success
        } else {
            BadgeTone::Warning
        };
        status_badge(health.to_string(), tone, tokens)
    });

    let temp_val = device
        .temperature_c
        .filter(|v| v.is_finite())
        .map(|v| v.round() as i64);
    let power_draw = device.power_draw_w.filter(|v| v.is_finite());
    let power_limit = device.power_limit_w.filter(|v| v.is_finite());
    let fan_val = device
        .fan_percent
        .filter(|v| v.is_finite())
        .map(|v| v.round() as i64);

    let util_series: Vec<f32> = if util_history.is_empty() {
        vec![util_val.unwrap_or(0.0)]
    } else {
        util_history.to_vec()
    };
    let mem_series: Vec<f32> = if mem_history.is_empty() {
        vec![mem_pct.unwrap_or(0.0)]
    } else {
        mem_history.to_vec()
    };

    div()
        .id(("sp-gpu-card", idx))
        .debug_selector(move || format!("sp-gpu-card-{idx}"))
        .w_full()
        .px(px(12.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(tokens.border.alpha(0.3))
        .flex()
        .flex_col()
        .gap(px(8.0))
        // Header: [index] name + GpuVendorBadge + optional real health + temp & power
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(fg)
                                        .truncate()
                                        .child(format!("[{}] {}", device.index, device.name)),
                                )
                                .child(gpu_badge::render_gpu_vendor_badge(
                                    ("sp-gpu-vendor", idx),
                                    device.vendor,
                                    tokens,
                                    messages,
                                ))
                                .when_some(health_badge, |el, badge| el.child(badge)),
                        )
                        .when_some(
                            device.driver_version.as_deref().filter(|s| !s.trim().is_empty()),
                            |el, ver| {
                                el.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(muted)
                                        .child(messages.format(
                                            "systemManager.gpu.driver",
                                            &[("version", ver)],
                                        )),
                                )
                            },
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(10.0))
                        .text_color(muted)
                        .when_some(temp_val, |el, temp| {
                            let temp_tip = messages.text("systemManager.gpu.temperature");
                            el.child(
                                div()
                                    .id(("sp-gpu-temp", idx))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(2.0))
                                    .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(temp_tip).build(w, cx))
                                    .child(gpu_badge::thermometer_icon(10.0, muted))
                                    .child(format!("{temp}\u{00b0}C")),
                            )
                        })
                        .when_some(power_draw, |el, draw| {
                            let power_tip = messages.text("systemManager.gpu.power");
                            let text = match power_limit {
                                Some(lim) => format!("{:.0}/{:.0}W", draw, lim),
                                None => format!("{:.0}W", draw),
                            };
                            el.child(
                                div()
                                    .id(("sp-gpu-power", idx))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(2.0))
                                    .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(power_tip).build(w, cx))
                                    .child(Icon::new(IconName::Zap).size(px(10.0)).text_color(muted))
                                    .child(text),
                            )
                        }),
                ),
        )
        // Utilization & VRAM/HBM ResourceBars (`size="md"`)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(compact_inline_resource_bar(
                    ("sp-gpu-util-bar", idx),
                    util_label,
                    util_val,
                    6.0,
                    false,
                    tokens,
                ))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(compact_inline_resource_bar(
                            ("sp-gpu-mem-bar", idx),
                            mem_label,
                            mem_pct,
                            6.0,
                            false,
                            tokens,
                        )))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(10.0))
                                .text_color(muted)
                                .child(format!(
                                    "{} / {}",
                                    telemetry::format_mb(device.memory_used_mb),
                                    telemetry::format_mb(device.memory_total_mb)
                                )),
                        ),
                ),
        )
        // 2-column Util & Memory/HBM GpuSparkline trend strips (`GpuManagerTab.tsx:184-200`)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(muted)
                                .child(util_label),
                        )
                        .child(gpu_badge::render_gpu_sparkline(
                            ("sp-gpu-spark-util", idx),
                            format!("sp-gpu-sparkline-util-{idx}"),
                            &util_series,
                            spark_color,
                            1.0,
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(muted)
                                .child(mem_label),
                        )
                        .child(gpu_badge::render_gpu_sparkline(
                            ("sp-gpu-spark-mem", idx),
                            format!("sp-gpu-sparkline-mem-{idx}"),
                            &mem_series,
                            spark_color,
                            0.80,
                        )),
                ),
        )
        .when_some(fan_val, |el, fan| {
            el.child(
                div()
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child(messages.format("systemManager.gpu.fan", &[("value", &fan.to_string())])),
            )
        })
        .into_any_element()
}

pub(super) fn render_gpu_tab(
    tokens: &NetcattyTokens,
    state: &SystemManagerPanelState,
    attempt_telemetry: Option<&telemetry::AttemptTelemetry>,
    dispatch: SidePanelDispatcher,
    messages: crate::chrome::i18n::Messages,
) -> AnyElement {
    use netcatty_transport::system_manager::{AcceleratorDeviceInfo, AcceleratorVendor};

    let fg = tokens.foreground;
    let muted = tokens.muted_foreground;
    let rose: Hsla = rgb(ROSE_500).into();

    let live_snap = attempt_telemetry.and_then(|t| t.gpu_snapshot.as_ref());
    let fallback_devices: Vec<AcceleratorDeviceInfo> = if live_snap.is_none() {
        state
            .gpu_devices
            .iter()
            .map(|g| AcceleratorDeviceInfo {
                vendor: AcceleratorVendor::Nvidia,
                index: u32::from(g.index),
                uuid: String::new(),
                name: g.name.clone(),
                utilization_percent: Some(f64::from(g.util_pct)),
                memory_used_mb: Some(f64::from(g.vram_used_mb)),
                memory_total_mb: Some(f64::from(g.vram_total_mb)),
                temperature_c: Some(f64::from(g.temp_c)),
                power_draw_w: Some(f64::from(g.power_w)),
                power_limit_w: None,
                fan_percent: None,
                driver_version: None,
                health: None,
            })
            .collect()
    } else {
        Vec::new()
    };

    let devices: &[AcceleratorDeviceInfo] = live_snap
        .map(|s| s.devices.as_slice())
        .unwrap_or(fallback_devices.as_slice());
    let processes = live_snap
        .map(|s| s.processes.as_slice())
        .unwrap_or(&[]);
    let history_map = attempt_telemetry.map(|t| &t.gpu_history);
    let gpu_loading = attempt_telemetry.is_some_and(|t| t.gpu_loading) || state.loading;
    let gpu_error = attempt_telemetry.and_then(|t| t.gpu_error.as_deref());
    let has_data = live_snap.is_some() || !state.gpu_devices.is_empty();

    let nvidia_count = devices
        .iter()
        .filter(|d| d.vendor == AcceleratorVendor::Nvidia)
        .count();
    let ascend_count = devices
        .iter()
        .filter(|d| d.vendor == AcceleratorVendor::Ascend)
        .count();
    let mut vendor_parts = Vec::new();
    if nvidia_count > 0 {
        vendor_parts.push(format!(
            "{} {nvidia_count}",
            messages.text("systemManager.gpu.vendor.nvidia")
        ));
    }
    if ascend_count > 0 {
        vendor_parts.push(format!(
            "{} {ascend_count}",
            messages.text("systemManager.gpu.vendor.ascend")
        ));
    }
    let meta_left = messages.format(
        "systemManager.gpu.meta",
        &[
            ("devices", &devices.len().to_string()),
            ("processes", &processes.len().to_string()),
        ],
    );
    let meta_right = vendor_parts.join(" \u{00b7} ");

    let on_refresh = dispatch.clone();
    let on_retry_inline = dispatch.clone();
    let header_bar = div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(tokens.border.alpha(0.4))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .truncate()
                        .child(meta_left),
                )
                .when(!meta_right.is_empty(), |el| {
                    el.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .truncate()
                            .child(meta_right),
                    )
                }),
        )
        .child(round_icon_btn(
            "sp-gpu-refresh",
            IconName::RefreshCw,
            RoundBtnTone::Default,
            tokens,
            move |_, window, cx| {
                on_refresh(SidePanelAction::SystemRefresh, window, cx);
            },
        ));

    if !has_data && !gpu_loading {
        if let Some(err) = gpu_error {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(header_bar)
                .child(system_empty_state(
                    tokens,
                    IconName::Unplug,
                    err.to_string(),
                    "",
                    Some((messages.text("history.action.retry"), dispatch)),
                ))
                .into_any_element();
        }
    }

    if !has_data && gpu_loading {
        return div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header_bar)
            .child(system_empty_state(
                tokens,
                IconName::LoaderCircle,
                messages.text("systemManager.gpu.loading"),
                "",
                None,
            ))
            .into_any_element();
    }

    if devices.is_empty() && processes.is_empty() {
        return div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header_bar)
            .child(system_empty_state(
                tokens,
                IconName::CircuitBoard,
                messages.text("systemManager.gpu.empty"),
                "",
                None,
            ))
            .into_any_element();
    }

    let cards: Vec<AnyElement> = devices
        .iter()
        .enumerate()
        .map(|(idx, dev)| {
            let key = telemetry::gpu_device_key(dev);
            let hist = history_map.and_then(|m| m.get(&key));
            let util_hist: Vec<f32> = hist
                .map(|samples| samples.iter().map(|s| s.util).collect())
                .unwrap_or_default();
            let mem_hist: Vec<f32> = hist
                .map(|samples| samples.iter().map(|s| s.memory).collect())
                .unwrap_or_default();
            render_gpu_device_card(idx, dev, &util_hist, &mem_hist, tokens, messages)
        })
        .collect();

    let process_rows: Vec<AnyElement> = processes
        .iter()
        .enumerate()
        .map(|(idx, proc_item)| {
            let title = if proc_item.process_name.trim().is_empty() {
                "\u{2014}".to_string()
            } else {
                proc_item.process_name.clone()
            };
            let subtitle = format!(
                "{} #{}",
                gpu_badge::vendor_display_label(proc_item.vendor, messages),
                proc_item.gpu_index
            );
            div()
                .id(("sp-gpu-proc-row", idx))
                .w_full()
                .min_h(px(44.0))
                .px(px(12.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(tokens.border.alpha(0.3))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(muted)
                                .truncate()
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(10.0))
                        .text_color(muted)
                        .child(format!("PID {}", proc_item.pid))
                        .child(telemetry::format_mb(proc_item.memory_used_mb)),
                )
                .into_any_element()
        })
        .collect();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header_bar)
        .when_some(gpu_error, |el, err| {
            el.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .py(px(6.0))
                    .bg(tokens.secondary.alpha(0.25))
                    .border_b_1()
                    .border_color(tokens.border.alpha(0.3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new(IconName::Unplug).size(px(12.0)).text_color(rose))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .truncate()
                                    .child(err.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .id("sp-gpu-inline-retry")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(10.0))
                            .text_color(tokens.primary)
                            .on_click(move |_, w, cx| {
                                on_retry_inline(SidePanelAction::SystemRefresh, w, cx);
                            })
                            .child(messages.text("history.action.retry")),
                    ),
            )
        })
        .child(
            div()
                .id("sp-sys-gpu-list")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .when(!cards.is_empty(), |el| {
                    el.child(
                        div()
                            .px(px(12.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(tokens.border.alpha(0.3))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(Icon::new(IconName::Cpu).size(px(10.0)).text_color(muted))
                            .child(messages.text("systemManager.gpu.devices").to_ascii_uppercase()),
                    )
                    .children(cards)
                })
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(tokens.border.alpha(0.3))
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(messages.text("systemManager.gpu.processes").to_ascii_uppercase()),
                )
                .when(process_rows.is_empty(), |el| {
                    el.child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(messages.text("systemManager.gpu.noProcesses")),
                    )
                })
                .children(process_rows),
        )
        .into_any_element()
}

