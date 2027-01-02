//! Terminal topbar Server Stats & GPU chips + HoverCards
//! (`TerminalServerStats.tsx:57-415` & `TerminalGpuCards.tsx:7-109`).

use super::*;
use crate::backend::ServerStats;
mod gpu;

fn fd_count(value: u64) -> String {
    match value {
        1_000_000_000_000.. => "∞".to_owned(),
        1_000_000.. => format!("{:.1}M", value as f64 / 1_000_000.0),
        10_000.. => format!("{}K", (value + 500) / 1000),
        1000.. => format!("{:.1}K", value as f64 / 1000.0),
        _ => value.to_string(),
    }
}

/// Which of the 5 Server Stats HoverCards is currently open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerStatsHoverCard {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatsTone {
    Emerald,
    Amber,
    Red,
}

impl ServerStatsTone {
    pub fn bar_color(self) -> gpui_kit::Rgba {
        match self {
            Self::Emerald => rgb(0x10b981),
            Self::Amber => rgb(0xf59e0b),
            Self::Red => rgb(0xef4444),
        }
    }

    pub fn text_color(self) -> gpui_kit::Rgba {
        match self {
            Self::Emerald => rgb(0x34d399),
            Self::Amber => rgb(0xfbbf24),
            Self::Red => rgb(0xf87171),
        }
    }
}

/// CPU & GPU threshold helper (`>= 90` red, `>= 70` amber, else emerald).
pub fn cpu_gpu_threshold_tone(pct: f32) -> ServerStatsTone {
    if pct >= 90.0 {
        ServerStatsTone::Red
    } else if pct >= 70.0 {
        ServerStatsTone::Amber
    } else {
        ServerStatsTone::Emerald
    }
}

/// Disk threshold helper (`>= 90` red, `>= 80` amber, else emerald).
pub fn disk_threshold_tone(pct: f32) -> ServerStatsTone {
    if pct >= 90.0 {
        ServerStatsTone::Red
    } else if pct >= 80.0 {
        ServerStatsTone::Amber
    } else {
        ServerStatsTone::Emerald
    }
}

/// Returns which of the 5 topbar stat chips should be visible for `stats`.
pub fn visible_server_stats_chips(stats: &ServerStats) -> Vec<ServerStatsHoverCard> {
    let mut chips = vec![ServerStatsHoverCard::Cpu];
    if stats.gpu_percent.is_some() {
        chips.push(ServerStatsHoverCard::Gpu);
    }
    chips.push(ServerStatsHoverCard::Memory);
    chips.push(ServerStatsHoverCard::Disk);
    if !stats.net_interfaces.is_empty() || stats.latency_ms.is_some() {
        chips.push(ServerStatsHoverCard::Network);
    }
    chips
}

fn format_bytes_rate(bps: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bps as f64;
    if b >= GIB {
        format!("{}G/s", tenths(b / GIB))
    } else if b >= MIB {
        format!("{}M/s", tenths(b / MIB))
    } else if b >= KIB {
        format!("{}K/s", tenths(b / KIB))
    } else {
        format!("{bps}B/s")
    }
}

// JS toFixed rounds exact decimal ties away from zero. Rust formatting
// uses ties-to-even, so handle exact quarter/eighth fractions separately.
fn tenths(value: f64) -> String {
    if (value.fract() * 4.).abs() % 2. == 1. {
        format!("{:.1}", (value * 10.).round() / 10.)
    } else {
        format!("{value:.1}")
    }
}

fn format_gib(bytes: u64) -> String {
    format!("{}G", tenths(bytes as f64 / 1_073_741_824.))
}

fn capacity(value: f64) -> (String, char) {
    let (n, unit) = if value.abs() >= 1_048_576. {
        (value / 1_048_576., 'P')
    } else if value.abs() >= 1024. {
        (value / 1024., 'T')
    } else {
        (value, 'G')
    };
    let text = if (n.fract() * 8.).abs() % 2. == 1. {
        format!("{:.2}", (n * 100.).round() / 100.)
    } else {
        format!("{n:.2}")
    };
    (text.trim_end_matches('0').trim_end_matches('.').to_owned(), unit)
}

fn disk_range(used: f64, total: f64) -> String {
    let (mut left, a) = capacity(used);
    let (right, b) = capacity(total);
    if a != b {
        left.push(a);
    }
    format!("{left}/{right}{b}")
}

fn disk_summary(stats: &ServerStats) -> (String, f32) {
    let (used, total, percent) = match netcatty_domain::system_disk::aggregate_mounted_disk_usage(&stats.disks) {
        Some(all) => (all.used_gb, all.total_gb, all.percent.round()),
        None if stats.disk_total_bytes > 0 => (stats.disk_used_gib(), stats.disk_total_gib(), stats.disk_percent().round()),
        None => return ("--".into(), 0.),
    };
    (format!("{} ({percent}%)", disk_range(used, total)), percent)
}

fn process_basename(cmd: &str) -> &str {
    let first = cmd.split_whitespace().next().unwrap_or(cmd);
    first.rsplit('/').next().unwrap_or(first)
}

/// Interactive 5-chip server stats strip (`10px opacity-80`) rendered in the terminal topbar.
pub fn render_server_stats_strip<F>(
    session_id: &str,
    stats: &ServerStats,
    active: Option<ServerStatsHoverCard>,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
    on_action: F,
) -> AnyElement
where
    F: Fn(TerminalChromeAction, &mut Window, &mut App) + Clone + 'static,
{
    use gpui_kit::{canvas, point, size, AvailableSpace};

    let strip = div()
        .id(SharedString::from(format!("terminal-server-stats-{session_id}")))
        .debug_selector({
            let sid = session_id.to_owned();
            move || format!("terminal-server-stats-{sid}")
        })
        .flex_1()
        .h_full()
        .ml(px(4.0))
        .text_size(px(10.0))
        .text_color(colors.muted_fg)
        .opacity(0.80)
        .overflow_hidden()
        .min_w_0();

    let mut chips = Vec::with_capacity(6);
    let bind_chip = |id: String, sel: String, card: ServerStatsHoverCard, content: Div| {
        let on_act = on_action.clone();
        let on_click = on_act.clone();
        let on_hover = move |inside: &bool, window: &mut Window, cx: &mut App| {
            if *inside {
                // Enter must win over leave, regardless of the two hitboxes' paint order.
                let enter = on_act.clone();
                window.defer(cx, move |w, cx| {
                    enter(TerminalChromeAction::HoverServerStats(Some(card)), w, cx);
                });
            } else {
                on_act(TerminalChromeAction::HoverServerStats(None), window, cx);
            }
        };
        let chip = content
            .id(SharedString::from(id))
            .debug_selector(move || sel.clone())
            .h(px(TERMINAL_TOPBAR_HEIGHT))
            .flex()
            .items_center()
            .gap(px(if card == ServerStatsHoverCard::Network {
                4.
            } else {
                2.
            }))
            .opacity(0.80)
            .hover(|s| s.opacity(1.0))
            .cursor_pointer()
            .when(active == Some(card), |chip| {
                let body = render_server_stats_hover_card(card, stats, messages, colors);
                let dismiss = on_click.clone();
                // Keep the visual gap inside the hover region so a slow crossing is safe.
                let popup = div()
                    .id("stats-hover-region")
                    .occlude()
                    .pt(px(8.))
                    .on_hover(on_hover.clone())
                    .on_mouse_down_out(move |_, w, cx| {
                        dismiss(TerminalChromeAction::HoverServerStats(None), w, cx);
                    })
                    .child(body);
                let anchor = div().absolute().left_0().top(relative(1.)).child(
                    gpui_kit::anchored()
                        .snap_to_window_with_margin(px(8.))
                        .child(popup),
                );
                chip.child(deferred(anchor).with_priority(15))
            })
            .on_hover(on_hover)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_click(TerminalChromeAction::HoverServerStats(Some(card)), window, cx);
            });
        (Some(card), chip.into_any_element())
    };

    // 1. CPU chip
    let cpu_label = match stats.cpu_cores {
        Some(cores) if cores > 0 => format!("{} ({cores}C)", stats.cpu_label()),
        _ => stats.cpu_label(),
    };
    chips.push(bind_chip(
        format!("stats-cpu-{session_id}"),
        format!("terminal-stats-cpu-{session_id}"),
        ServerStatsHoverCard::Cpu,
        div()
            .child(Icon::new(IconName::Cpu).size(px(10.0)))
            .child(SharedString::from(cpu_label)),
    ));

    // 2. GPU chip (only when gpu_percent.is_some())
    if let Some(gpu_pct) = stats.gpu_percent {
        let gpu_label = match gpu::memory_label(stats.gpu_mem_used_mb, stats.gpu_mem_total_mb) {
            Some(memory) => format!("{gpu_pct:.0}% ({memory})"),
            None => format!("{gpu_pct:.0}%"),
        };
        chips.push(bind_chip(
            format!("stats-gpu-{session_id}"),
            format!("terminal-stats-gpu-{session_id}"),
            ServerStatsHoverCard::Gpu,
            div()
                .child(Icon::new(IconName::CircuitBoard).size(px(10.0)))
                .child(SharedString::from(gpu_label)),
        ));
    }

    // 3. Memory chip
    let mem_label = if stats.mem_total_bytes > 0 {
        format!(
            "{}/{}G",
            tenths(stats.mem_used_gib()),
            tenths(stats.mem_total_gib())
        )
    } else {
        "--".to_owned()
    };
    chips.push(bind_chip(
        format!("stats-mem-{session_id}"),
        format!("terminal-stats-memory-{session_id}"),
        ServerStatsHoverCard::Memory,
        div()
            .child(Icon::new(IconName::MemoryStick).size(px(10.0)))
            .child(SharedString::from(mem_label)),
    ));

    if let (Some(used), Some(max)) = (stats.fd_used, stats.fd_max.filter(|&n| n > 0)) {
        let title = format!("FD: {used}/{max} ({:.2}%)", used as f64 * 100.0 / max as f64);
        chips.push((
            None,
            div()
                .id(SharedString::from(format!("stats-fd-{session_id}")))
                .debug_selector({
                    let sid = session_id.to_owned();
                    move || format!("terminal-stats-fd-{sid}")
                })
                .child(SharedString::from(format!(
                    "FD {}/{}",
                    fd_count(used),
                    fd_count(max)
                )))
                .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(title.clone()).build(w, cx))
                .into_any_element(),
        ));
    }

    // 4. Disk chip (colored red-400 >= 90%, amber-400 >= 80%)
    let (disk_label, disk_pct) = disk_summary(stats);
    let mut disk_chip = div()
        .child(Icon::new(IconName::HardDrive).size(px(10.0)))
        .child(SharedString::from(disk_label));
    if disk_pct >= 90.0 {
        disk_chip = disk_chip.text_color(ServerStatsTone::Red.text_color());
    } else if disk_pct >= 80.0 {
        disk_chip = disk_chip.text_color(ServerStatsTone::Amber.text_color());
    }
    chips.push(bind_chip(
        format!("stats-disk-{session_id}"),
        format!("terminal-stats-disk-{session_id}"),
        ServerStatsHoverCard::Disk,
        disk_chip,
    ));

    // 5. Network & Latency chip
    if !stats.net_interfaces.is_empty() || stats.latency_ms.is_some() {
        let mut net_chip = div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        Icon::new(IconName::ArrowDownToLine)
                            .size(px(9.0))
                            .text_color(rgb(0x34d399)),
                    )
                    .child(SharedString::from(format_bytes_rate(stats.net_rx_bytes_per_sec))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        Icon::new(IconName::ArrowUpFromLine)
                            .size(px(9.0))
                            .text_color(rgb(0x38bdf8)),
                    )
                    .child(SharedString::from(format_bytes_rate(stats.net_tx_bytes_per_sec))),
            );
        if let Some(ms) = stats.latency_ms {
            let latency = format!("{ms}ms");
            net_chip = net_chip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        Icon::new(IconName::Activity)
                            .size(px(9.0))
                            .text_color(rgb(0xa78bfa)),
                    )
                    .child(SharedString::from(latency)),
            );
        }
        chips.push(bind_chip(
            format!("stats-net-{session_id}"),
            format!("terminal-stats-network-{session_id}"),
            ServerStatsHoverCard::Network,
            net_chip,
        ));
    }

    // Measure after flex has reserved the host controls and toolbar. Only fitted chips
    // get hitboxes or deferred cards; a shorter later chip can still use the space.
    let row = canvas(
        move |bounds, window, cx| {
            let mut x = bounds.left();
            chips.retain_mut(|(card, chip)| {
                let extent = chip.layout_as_root(
                    size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                    window,
                    cx,
                );
                if x + extent.width > bounds.right() {
                    if let Some(hidden) = active.filter(|active| Some(*active) == *card) {
                        let dismiss = on_action.clone();
                        window.defer(cx, move |w, cx| {
                            dismiss(TerminalChromeAction::StatsChipHidden(hidden), w, cx)
                        });
                    }
                    return false;
                }
                chip.prepaint_at(point(x, bounds.center().y - extent.height * 0.5), window, cx);
                x += extent.width + px(8.);
                true
            });
            chips
        },
        |_, chips, window, cx| {
            for (_, mut chip) in chips {
                chip.paint(window, cx);
            }
        },
    );
    strip.child(row.size_full()).into_any_element()
}

/// Renders the active Server Stats HoverCard popover (`sideOffset 8px`, `p-3`).
fn render_server_stats_hover_card(
    card: ServerStatsHoverCard,
    stats: &ServerStats,
    messages: netcatty_ui::i18n::Messages,
    colors: &TerminalChromeColors,
) -> AnyElement {
    let muted_track = colors.toolbar_btn_hover;
    let body: AnyElement = match card {
        ServerStatsHoverCard::Cpu => {
            let mut col = div().flex().flex_col().gap(px(8.0)).child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.surface_fg)
                    .child(messages.text("terminal.serverStats.cpuCores")),
            );
            if !stats.cpu_per_core.is_empty() {
                let cols = stats.cpu_per_core.len().min(4);
                let mut grid = div()
                    .id("stats-cpu-grid")
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .pr(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0));
                for (line, chunk) in stats.cpu_per_core.chunks(cols).enumerate() {
                    let mut row = div().flex_shrink_0().flex().flex_row().gap(px(6.0));
                    for (offset, &usage) in chunk.iter().enumerate() {
                        let core_idx = line * cols + offset;
                        let tone = cpu_gpu_threshold_tone(usage);
                        let clamped = usage.clamp(0.0, 100.0) / 100.0;
                        row = row.child(
                            div()
                                .min_w(px(48.0))
                                .flex_1()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(colors.muted_fg)
                                        .child(SharedString::from(format!("Core {core_idx}"))),
                                )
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
                                                .bg(tone.bar_color()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tone.text_color())
                                        .child(SharedString::from(format!("{usage:.0}%"))),
                                ),
                        );
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().min_w(px(48.)).flex_1());
                    }
                    grid = grid.child(row);
                }
                col = col.child(grid);
            } else if stats.cpu_pending {
                col = col.child(messages.text("terminal.serverStats.noData"));
            } else {
                let tone = cpu_gpu_threshold_tone(stats.cpu_percent);
                let clamped = stats.cpu_percent.clamp(0.0, 100.0) / 100.0;
                let cores_label = stats
                    .cpu_cores
                    .map(|c| format!("{:.0}% · {c} cores", stats.cpu_percent))
                    .unwrap_or_else(|| format!("{:.0}% · ? cores", stats.cpu_percent));
                col = col.child(
                    div()
                        .min_w(px(160.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w_full()
                                .h(px(8.0))
                                .rounded_full()
                                .bg(muted_track)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(clamped)).bg(tone.bar_color())),
                        )
                        .child(
                            div()
                                .text_center()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tone.text_color())
                                .child(SharedString::from(cores_label)),
                        ),
                );
            }
            col.into_any_element()
        }
        ServerStatsHoverCard::Gpu => gpu::cards(stats, messages, colors),
        ServerStatsHoverCard::Memory => {
            let total = stats.mem_total_bytes.max(1) as f32;
            let used_frac = (stats.mem_used_bytes as f32 / total).clamp(0.0, 1.0);
            let buf_frac = (stats.mem_buffers_bytes as f32 / total).clamp(0.0, 1.0 - used_frac);
            let cache_frac =
                (stats.mem_cached_bytes as f32 / total).clamp(0.0, 1.0 - used_frac - buf_frac);
            let swatch = |color: gpui_kit::Rgba, label: String| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(div().size(px(8.0)).rounded(px(2.0)).bg(color))
                    .child(SharedString::from(label))
            };
            let mut col = div()
                .min_w(px(280.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .child(messages.text("terminal.serverStats.memoryDetails")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w_full()
                                .h(px(12.0))
                                .rounded(px(4.0))
                                .bg(muted_track)
                                .overflow_hidden()
                                .flex()
                                .child(div().h_full().w(relative(used_frac)).bg(rgb(0x10b981)))
                                .child(div().h_full().w(relative(buf_frac)).bg(rgb(0x3b82f6)))
                                .child(div().h_full().w(relative(cache_frac)).bg(rgb(0xf59e0b))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(12.0))
                                .gap_y(px(4.0))
                                .text_size(px(10.0))
                                .text_color(colors.muted_fg)
                                .child(swatch(
                                    rgb(0x10b981),
                                    format!(
                                        "{} {}",
                                        messages.text("terminal.serverStats.memUsed"),
                                        format_gib(stats.mem_used_bytes)
                                    ),
                                ))
                                .child(swatch(
                                    rgb(0x3b82f6),
                                    format!(
                                        "{} {}",
                                        messages.text("terminal.serverStats.memBuffers"),
                                        format_gib(stats.mem_buffers_bytes)
                                    ),
                                ))
                                .child(swatch(
                                    rgb(0xf59e0b),
                                    format!(
                                        "{} {}",
                                        messages.text("terminal.serverStats.memCached"),
                                        format_gib(stats.mem_cached_bytes)
                                    ),
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .size(px(8.0))
                                                .rounded(px(2.0))
                                                .bg(muted_track)
                                                .border_1()
                                                .border_color(colors.border),
                                        )
                                        .child(SharedString::from(format!(
                                            "{} {}",
                                            messages.text("terminal.serverStats.memFree"),
                                            format_gib(stats.mem_free_bytes)
                                        ))),
                                ),
                        ),
                );
            if stats.swap_total_bytes > 0 {
                let swap_frac = (stats.swap_used_bytes as f32 / stats.swap_total_bytes as f32)
                    .clamp(0.0, 1.0);
                let swap_free = stats.swap_total_bytes.saturating_sub(stats.swap_used_bytes);
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.muted_fg)
                                .child(messages.text("terminal.serverStats.swap")),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(12.0))
                                .rounded(px(4.0))
                                .bg(muted_track)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(swap_frac)).bg(rgb(0xf43f5e))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(12.0))
                                .text_size(px(10.0))
                                .text_color(colors.muted_fg)
                                .child(SharedString::from(format!(
                                    "{} {}",
                                    messages.text("terminal.serverStats.swapUsed"),
                                    format_gib(stats.swap_used_bytes)
                                )))
                                .child(SharedString::from(format!(
                                    "{} {}",
                                    messages.text("terminal.serverStats.swapFree"),
                                    format_gib(swap_free)
                                )))
                                .child(SharedString::from(format!(
                                    "{} {}",
                                    messages.text("terminal.serverStats.swapTotal"),
                                    format_gib(stats.swap_total_bytes)
                                ))),
                        ),
                );
            }
            if !stats.top_processes.is_empty() {
                let mut procs = div()
                    .id("stats-mem-procs")
                    .max_h(px(150.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.0));
                for (index, proc) in stats.top_processes.iter().take(10).enumerate() {
                    let command = proc.command.clone();
                    let bar_frac = (proc.mem_percent * 2.0).clamp(0.0, 100.0) / 100.0;
                    procs = procs.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(10.0))
                            .child(
                                div()
                                    .w(px(32.0))
                                    .text_right()
                                    .text_color(colors.muted_fg)
                                    .child(SharedString::from(format!("{:.1}%", proc.mem_percent))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(4.0))
                                    .rounded_full()
                                    .bg(muted_track)
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative(bar_frac)).bg(rgb(0x10b981))),
                            )
                            .child(
                                div()
                                    .id(("stats-process", index))
                                    .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(command.clone()).build(w, cx))
                                    .max_w(px(140.0))
                                    .truncate()
                                    .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                                    .text_color(colors.surface_fg)
                                    .child(SharedString::from(
                                        process_basename(&proc.command).to_owned(),
                                    )),
                            ),
                    );
                }
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.muted_fg)
                                .child(messages.text("terminal.serverStats.topProcesses")),
                        )
                        .child(procs),
                );
            }
            col.into_any_element()
        }
        ServerStatsHoverCard::Disk => {
            let mut list = div()
                .id("stats-disk-list")
                .max_h(px(200.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(8.0));
            if stats.disks.is_empty() {
                list = list.child(div().text_color(colors.muted_fg).child(messages.text("terminal.serverStats.noData")));
            }
            for (index, mount) in stats.disks.iter().enumerate() {
                let path = mount.mount_point.clone();
                let tone = disk_threshold_tone(mount.percent);
                let clamped = mount.percent.clamp(0.0, 100.0) / 100.0;
                list = list.child(
                    div()
                        .flex_shrink_0()
                        .min_w(px(180.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id(("stats-mount", index))
                                        .tooltip(move |w, cx| netcatty_ui::controls::text_tooltip(path.clone()).build(w, cx))
                                        .max_w(px(120.0))
                                        .truncate()
                                        .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                                        .text_size(px(10.0))
                                        .text_color(colors.muted_fg)
                                        .child(SharedString::from(mount.mount_point.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tone.text_color())
                                        .child(SharedString::from(format!(
                                            "{} ({}%)",
                                            disk_range(mount.used_gb, mount.total_gb), mount.percent
                                        ))),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.0))
                                .rounded_full()
                                .bg(muted_track)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(clamped)).bg(tone.bar_color())),
                        ),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .child(messages.text("terminal.serverStats.diskDetails")),
                )
                .child(list)
                .into_any_element()
        }
        ServerStatsHoverCard::Network => {
            let mut col = div()
                .min_w(px(200.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.surface_fg)
                        .child(messages.text("terminal.serverStats.networkDetails")),
                );
            if let Some(ms) = stats.latency_ms {
                let latency = format!("{ms}ms");
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(colors.muted_fg)
                                .child(messages.text("terminal.serverStats.latency")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0xa78bfa))
                                .child(Icon::new(IconName::Activity).size(px(9.0)))
                                .child(SharedString::from(latency)),
                        ),
                );
            }
            if !stats.net_interfaces.is_empty() {
                let mut list = div()
                    .id("stats-net-list")
                    .max_h(px(200.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.0));
                for iface in &stats.net_interfaces {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .text_size(px(10.0))
                            .child(
                                div()
                                    .font_family(netcatty_ui::tokens::MONO_FONT_FAMILY)
                                    .text_color(colors.surface_fg)
                                    .child(SharedString::from(iface.name.clone())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .text_color(rgb(0x34d399))
                                            .child(Icon::new(IconName::ArrowDownToLine).size(px(9.0)))
                                            .child(SharedString::from(format_bytes_rate(
                                                iface.rx_bytes_per_sec,
                                            ))),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .text_color(rgb(0x38bdf8))
                                            .child(Icon::new(IconName::ArrowUpFromLine).size(px(9.0)))
                                            .child(SharedString::from(format_bytes_rate(
                                                iface.tx_bytes_per_sec,
                                            ))),
                                    ),
                            ),
                    );
                }
                col = col.child(list);
            }
            col.into_any_element()
        }
    };

    div()
        .id("terminal-server-stats-hover-card")
        .debug_selector(|| "terminal-server-stats-hover-card".into())
        .rounded(px(netcatty_ui::tokens::RADIUS_MD))
        .border_1()
        .border_color(colors.border)
        .bg(colors.side_panel_bg)
        .shadow_md()
        .p(px(12.0))
        .text_size(px(12.0))
        .text_color(colors.surface_fg)
        .child(body)
        .into_any_element()
}

#[cfg(test)]
#[path = "server_stats_tests.rs"]
mod tests;
