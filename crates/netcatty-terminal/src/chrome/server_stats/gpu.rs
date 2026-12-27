use super::*;

pub(super) fn memory_label(used: Option<f32>, total: Option<f32>) -> Option<String> {
    // JS toFixed rounds exact half tenths away from zero, e.g. 256 MiB -> 0.3G.
    let gib = |mb: f32| (f64::from(mb) * 10. / 1024.).round() / 10.;
    let total = total.filter(|v| *v > 0.)?;
    Some(format!("{:.1}/{:.1}G", gib(used?), gib(total)))
}

pub(super) fn cards(
    stats: &ServerStats,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
) -> AnyElement {
    let muted_track = colors.toolbar_btn_hover;
    let mut col = div()
        .max_w(px(416.0))
        .when(stats.gpus.len() <= 1, |d| d.min_w(px(160.0)))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.surface_fg)
                .child(messages.text("terminal.serverStats.gpuDevices")),
        );
    if !stats.gpus.is_empty() {
        let cols = stats.gpus.len().min(4);
        let cell_width = if cols == 1 { 156. } else { 98. };
        let mut grid = div()
            .id("stats-gpu-grid")
            .max_h(px(260.0))
            .overflow_y_scroll()
            .pr(px(4.0))
            .flex()
            .flex_col()
            .gap(px(6.0));
        for chunk in stats.gpus.chunks(cols) {
            let mut row = div().flex_shrink_0().flex().flex_row().gap(px(6.0));
            for dev in chunk {
                let util = dev.utilization.unwrap_or(0.0);
                let tone = cpu_gpu_threshold_tone(util);
                let clamped = util.clamp(0.0, 100.0) / 100.0;
                let mut cell = div()
                    .w(px(cell_width))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(div().text_size(px(10.0)).text_color(colors.muted_fg).child(
                        SharedString::from(messages.format(
                            "terminal.serverStats.gpuIndex",
                            &[("index", &dev.index.to_string())],
                        )),
                    ));
                if let Some(name) = dev.name.as_deref().filter(|s| !s.trim().is_empty()) {
                    cell = cell.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(colors.muted_fg)
                            .text_center()
                            .id(("stats-gpu-name", dev.index as usize))
                            .w_full()
                            .line_height(px(12.5))
                            .line_clamp(2)
                            .tooltip({
                                let title = name.to_owned();
                                move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(title.clone())
                                        .build(w, cx)
                                }
                            })
                            .overflow_hidden()
                            .child(SharedString::from(name.to_owned())),
                    );
                }
                cell = cell
                    .child(
                        div()
                            .w_full()
                            .h(px(6.0))
                            .rounded_full()
                            .bg(muted_track)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(clamped))
                                    .rounded_full()
                                    .bg(tone.bar_color()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if dev.utilization.is_some() {
                                tone.text_color().into()
                            } else {
                                colors.muted_fg
                            })
                            .child(SharedString::from(
                                dev.utilization
                                    .map(|u| format!("{u:.0}%"))
                                    .unwrap_or_else(|| "--".to_owned()),
                            )),
                    );
                if let Some(memory) = memory_label(dev.memory_used_mb, dev.memory_total_mb) {
                    cell = cell.child(
                        div()
                            .text_size(px(10.))
                            .text_color(colors.muted_fg)
                            .whitespace_nowrap()
                            .child(memory),
                    );
                }
                row = row.child(cell);
            }
            grid = grid.child(row);
        }
        col = col.child(grid);
    } else {
        let util = stats.gpu_percent.unwrap_or(0.0);
        let tone = cpu_gpu_threshold_tone(util);
        let clamped = util.clamp(0.0, 100.0) / 100.0;
        let mut fb = div().min_w(px(160.0)).flex().flex_col().gap(px(6.0));
        if let Some(name) = stats.gpu_name.as_deref().filter(|s| !s.trim().is_empty()) {
            fb = fb.child(
                div()
                    .text_size(px(10.0))
                    .text_color(colors.muted_fg)
                    .id("stats-gpu-summary-name")
                    .truncate()
                    .tooltip({
                        let title = name.to_owned();
                        move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(w, cx)
                        }
                    })
                    .child(SharedString::from(name.to_owned())),
            );
        }
        let summary = match memory_label(stats.gpu_mem_used_mb, stats.gpu_mem_total_mb) {
            Some(memory) => format!("{util:.0}% · {memory}"),
            None => format!("{util:.0}%"),
        };
        fb = fb
            .child(
                div()
                    .w_full()
                    .h(px(8.0))
                    .rounded_full()
                    .bg(muted_track)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(clamped))
                            .rounded_full()
                            .bg(tone.bar_color()),
                    ),
            )
            .child(
                div()
                    .text_center()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tone.text_color())
                    .child(SharedString::from(summary)),
            );
        col = col.child(fb);
    }
    col.into_any_element()
}

#[test]
fn terminal_gpu_memory_labels_follow_electron_half_tenths_and_missing_values() {
    assert_eq!(
        memory_label(Some(256.), Some(1280.)).as_deref(),
        Some("0.3/1.3G")
    );
    assert_eq!(
        memory_label(Some(0.), Some(8192.)).as_deref(),
        Some("0.0/8.0G")
    );
    assert_eq!(memory_label(None, Some(8192.)), None);
    assert_eq!(memory_label(Some(512.), Some(0.)), None);
    assert_eq!(memory_label(Some(512.), None), None);
}
