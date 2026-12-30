use super::*;

pub fn parse_overview_stats_output(
    raw: &str,
    prev: &mut OverviewPrevSample,
    now_ms: u64,
    latency_ms: Option<f64>,
) -> Result<OverviewStatsSnapshot, String> {
    let output = raw.trim();
    if let Some(os) = output.strip_prefix("UNSUPPORTED_OS:") {
        return Err(format!("Server stats not supported on this OS ({os})"));
    }

    let mut cpu_direct: Option<f32> = None;
    let mut cpu_raw_total: Option<u64> = None;
    let mut cpu_raw_idle: Option<u64> = None;
    let mut cpu_per_core_raw: Vec<(u64, u64)> = Vec::new();
    let mut cpu_cores: Option<u32> = None;
    let mut mem_total_mb: Option<f64> = None;
    let mut mem_used_mb: Option<f64> = None;
    let mut swap_total_mb: Option<f64> = None;
    let mut swap_used_mb: Option<f64> = None;
    let mut top_processes = Vec::new();
    let mut disks = Vec::new();
    let mut disk_io: Option<DiskIoSnapshot> = None;
    let mut net_raw: Vec<(String, u64, u64)> = Vec::new();
    let mut hostname = String::new();
    let mut os_name = String::new();
    let mut kernel_release = String::new();
    let mut uptime_secs: Option<u64> = None;
    let mut load_average = Vec::new();

    for part in output.split('|') {
        if let Some(val) = part.strip_prefix("CPU:") {
            if let Ok(pct) = val.trim().parse::<f32>() {
                if pct.is_finite() {
                    cpu_direct = Some(pct.clamp(0.0, 100.0).round());
                }
            }
        } else if let Some(val) = part.strip_prefix("DISKIO:") {
            disk_io = parse_disk_io(val);
        } else if let Some(val) = part.strip_prefix("CPURAW:") {
            let mut nums = val.split_whitespace();
            if let (Some(t), Some(i)) = (
                nums.next().and_then(|s| s.parse::<u64>().ok()),
                nums.next().and_then(|s| s.parse::<u64>().ok()),
            ) {
                cpu_raw_total = Some(t);
                cpu_raw_idle = Some(i);
            }
        } else if let Some(val) = part.strip_prefix("CORES:") {
            if let Ok(c) = val.trim().parse::<u32>() {
                if c > 0 {
                    cpu_cores = Some(c);
                }
            }
        } else if let Some(val) = part.strip_prefix("PERCORERAW:") {
            for entry in val.trim().split(',') {
                if let Some((t_s, i_s)) = entry.trim().split_once(':') {
                    if let (Ok(t), Ok(i)) = (t_s.parse::<u64>(), i_s.parse::<u64>()) {
                        cpu_per_core_raw.push((t, i));
                    }
                }
            }
        } else if let Some(val) = part.strip_prefix("MEMINFO:") {
            let nums: Vec<f64> = val
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if nums.len() >= 4 {
                let total = nums[0];
                let free = nums[1];
                let buffers = nums[2];
                let cached = nums[3];
                mem_total_mb = Some(total);
                mem_used_mb = Some((total - free - buffers - cached).max(0.0));
                if nums.len() >= 6 {
                    let st = nums[4];
                    let sf = nums[5];
                    swap_total_mb = Some(st);
                    swap_used_mb = Some((st - sf).max(0.0));
                }
            }
        } else if let Some(val) = part.strip_prefix("PROCS:") {
            for entry in val.trim().split(',') {
                let mut fields = entry.splitn(3, ';');
                if let (Some(pid), Some(mem_s), Some(cmd)) =
                    (fields.next(), fields.next(), fields.next())
                {
                    if let Ok(mem_pct) = mem_s.trim().parse::<f32>() {
                        if mem_pct.is_finite() {
                            top_processes.push(TopProcessSample {
                                pid: pid.trim().to_string(),
                                mem_percent: mem_pct,
                                command: cmd.trim().to_string(),
                            });
                        }
                    }
                }
            }
        } else if let Some(val) = part.strip_prefix("DISKS:") {
            disks.extend(netcatty_domain::system_disk::parse_mounts(val));
        } else if let Some(val) = part.strip_prefix("NET:") {
            for entry in val.trim().split(',') {
                let mut fields = entry.split(':');
                if let (Some(name), Some(rx_s), Some(tx_s)) =
                    (fields.next(), fields.next(), fields.next())
                {
                    if let (Ok(rx), Ok(tx)) = (rx_s.parse::<u64>(), tx_s.parse::<u64>()) {
                        net_raw.push((name.to_string(), rx, tx));
                    }
                }
            }
        } else if let Some(val) = part.strip_prefix("HOST:") {
            hostname = val.trim().to_string();
        } else if let Some(val) = part.strip_prefix("OS:") {
            os_name = val.trim().to_string();
        } else if let Some(val) = part.strip_prefix("KERNEL:") {
            kernel_release = val.trim().to_string();
        } else if let Some(val) = part.strip_prefix("UPTIME:") {
            if let Ok(u) = val.trim().parse::<f64>() {
                if u.is_finite() && u >= 0.0 {
                    uptime_secs = Some(u as u64);
                }
            }
        } else if let Some(val) = part.strip_prefix("LOAD:") {
            load_average = val
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0))
                .take(3)
                .collect();
        }
    }

    let (disk_read_speed, disk_write_speed) =
        disk_io_rates(disk_io.as_ref(), prev.disk_io.as_ref());
    prev.disk_io = disk_io;

    let mut net_rx_speed = 0.0f64;
    let mut net_tx_speed = 0.0f64;
    let mut net_interfaces = Vec::with_capacity(net_raw.len());
    let time_delta_secs = prev
        .net_timestamp_ms
        .filter(|&prev_ts| now_ms > prev_ts)
        .map(|prev_ts| (now_ms - prev_ts) as f64 / 1000.0);

    let mut next_net_map = HashMap::with_capacity(net_raw.len());
    for (name, rx_bytes, tx_bytes) in net_raw {
        let (rx_speed, tx_speed) = match (time_delta_secs, prev.net_interfaces.get(&name)) {
            (Some(dt), Some(&(prx, ptx))) if dt > 0.0 => {
                let rx_s = (rx_bytes.saturating_sub(prx) as f64) / dt;
                let tx_s = (tx_bytes.saturating_sub(ptx) as f64) / dt;
                net_rx_speed += rx_s;
                net_tx_speed += tx_s;
                (rx_s, tx_s)
            }
            _ => (0.0, 0.0),
        };
        next_net_map.insert(name.clone(), (rx_bytes, tx_bytes));
        net_interfaces.push(NetInterfaceSample {
            name,
            rx_bytes,
            tx_bytes,
            rx_speed,
            tx_speed,
        });
    }
    prev.net_interfaces = next_net_map;
    prev.net_timestamp_ms = Some(now_ms);

    let mut cpu_percent: Option<f32> = None;
    if let (Some(total), Some(idle)) = (cpu_raw_total, cpu_raw_idle) {
        if prev.cpu_total > 0 {
            let d_total = total.saturating_sub(prev.cpu_total);
            let d_idle = idle.saturating_sub(prev.cpu_idle);
            if d_total > 0 {
                let pct = (100.0 - (d_idle as f64 / d_total as f64 * 100.0))
                    .round()
                    .clamp(0.0, 100.0) as f32;
                cpu_percent = Some(pct);
            }
        }
        prev.cpu_total = total;
        prev.cpu_idle = idle;
    }
    if cpu_percent.is_none() {
        cpu_percent = cpu_direct;
    }

    let cpu_per_core: Vec<f32> = if !cpu_per_core_raw.is_empty() && !prev.per_core.is_empty() {
        cpu_per_core_raw
            .iter()
            .enumerate()
            .map(|(idx, &(total, idle))| {
                if let Some(&(ptotal, pidle)) = prev.per_core.get(idx) {
                    let d_total = total.saturating_sub(ptotal);
                    let d_idle = idle.saturating_sub(pidle);
                    if d_total > 0 {
                        return (100.0 - (d_idle as f64 / d_total as f64 * 100.0))
                            .round()
                            .clamp(0.0, 100.0) as f32;
                    }
                }
                0.0
            })
            .collect()
    } else if !cpu_per_core_raw.is_empty() {
        vec![0.0; cpu_per_core_raw.len()]
    } else {
        Vec::new()
    };
    prev.per_core = cpu_per_core_raw;

    if cpu_percent.is_none() && mem_total_mb.is_none() && cpu_cores.is_none() {
        return Err("Unable to parse server stats (unsupported OS or shell)".to_string());
    }

    let agg_disk = aggregate_mounted_disk_usage(&disks);
    let root_disk = disks.iter().find(|d| d.mount_point == "/");
    let (disk_percent, disk_used_gb, disk_total_gb) = match agg_disk {
        Some(agg) => (Some(agg.percent), Some(agg.used_gb), Some(agg.total_gb)),
        None => (
            root_disk.map(|d| d.percent),
            root_disk.map(|d| d.used_gb),
            root_disk.map(|d| d.total_gb),
        ),
    };

    Ok(OverviewStatsSnapshot {
        cpu_percent,
        cpu_cores,
        cpu_per_core,
        mem_used_mb,
        mem_total_mb,
        swap_used_mb,
        swap_total_mb,
        disk_percent,
        disk_used_gb,
        disk_total_gb,
        disks,
        disk_read_speed,
        disk_write_speed,
        net_rx_speed,
        net_tx_speed,
        net_interfaces,
        top_processes,
        hostname,
        os_name,
        kernel_release,
        uptime_secs,
        load_average,
        latency_ms,
    })
}

// ---------------------------------------------------------------------------
// Per-Attempt Live Telemetry Store (`Global`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GpuHistorySample {
    pub util: f32,
    pub memory: f32,
}

#[derive(Debug, Clone, Default)]
pub struct AttemptTelemetry {
    pub overview: Option<OverviewStatsSnapshot>,
    pub overview_prev: OverviewPrevSample,
    pub overview_history: Vec<OverviewHistoryPoint>,
    pub overview_error: Option<String>,
    pub overview_loading: bool,
    pub gpu_snapshot: Option<AcceleratorSnapshot>,
    pub gpu_history: HashMap<String, Vec<GpuHistorySample>>,
    pub gpu_error: Option<String>,
    pub gpu_loading: bool,
    pub gpu_loaded: bool,
    pub tab_loading: HashMap<SystemManagerTab, bool>,
}

#[derive(Debug, Default)]
pub struct SystemManagerTelemetryGlobal {
    pub by_attempt: HashMap<uuid::Uuid, AttemptTelemetry>,
}

impl Global for SystemManagerTelemetryGlobal {}

impl SystemManagerTelemetryGlobal {
    pub fn attempt(&self, attempt: Option<uuid::Uuid>) -> Option<&AttemptTelemetry> {
        let id = attempt?;
        self.by_attempt.get(&id)
    }

    pub fn ensure_attempt(&mut self, attempt: uuid::Uuid) -> &mut AttemptTelemetry {
        self.by_attempt.entry(attempt).or_default()
    }

    pub fn clear_attempt(&mut self, attempt: uuid::Uuid) {
        self.by_attempt.remove(&attempt);
    }

    pub fn set_tab_loading(
        cx: &mut App,
        attempt: uuid::Uuid,
        tab: SystemManagerTab,
        loading: bool,
    ) {
        let g = cx.default_global::<Self>();
        let entry = g.ensure_attempt(attempt);
        entry.tab_loading.insert(tab, loading);
        match tab {
            SystemManagerTab::Overview => entry.overview_loading = loading,
            SystemManagerTab::Gpu => entry.gpu_loading = loading,
            _ => {}
        }
    }

    pub fn record_overview_success(
        cx: &mut App,
        attempt: uuid::Uuid,
        snap: OverviewStatsSnapshot,
    ) {
        let g = cx.default_global::<Self>();
        let entry = g.ensure_attempt(attempt);
        let mem_pct = ratio_percent(snap.mem_used_mb, snap.mem_total_mb).unwrap_or(0.0);
        let point = OverviewHistoryPoint {
            cpu: snap.cpu_percent.unwrap_or(0.0),
            memory: mem_pct,
            disk: snap.disk_percent.unwrap_or(0.0),
            network: (snap.net_rx_speed + snap.net_tx_speed) as f32,
        };
        push_overview_point(&mut entry.overview_history, point);
        entry.overview_error = None;
        entry.overview_loading = false;
        entry.tab_loading.insert(SystemManagerTab::Overview, false);
        entry.overview = Some(snap);
    }

    pub fn record_overview_error(cx: &mut App, attempt: uuid::Uuid, error: String) {
        let g = cx.default_global::<Self>();
        let entry = g.ensure_attempt(attempt);
        entry.overview_error = Some(error);
        entry.overview_loading = false;
        entry.tab_loading.insert(SystemManagerTab::Overview, false);
    }

    pub fn record_gpu_success(
        cx: &mut App,
        attempt: uuid::Uuid,
        snapshot: AcceleratorSnapshot,
    ) {
        let g = cx.default_global::<Self>();
        let entry = g.ensure_attempt(attempt);
        for dev in &snapshot.devices {
            let key = gpu_device_key(dev);
            let util = dev
                .utilization_percent
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.0, 100.0) as f32)
                .unwrap_or(0.0);
            let mem = ratio_percent(dev.memory_used_mb, dev.memory_total_mb).unwrap_or(0.0);
            let samples = entry.gpu_history.entry(key).or_default();
            samples.push(GpuHistorySample { util, memory: mem });
            if samples.len() > GPU_HISTORY_LIMIT {
                let extra = samples.len() - GPU_HISTORY_LIMIT;
                samples.drain(0..extra);
            }
        }
        entry.gpu_snapshot = Some(snapshot);
        entry.gpu_error = None;
        entry.gpu_loading = false;
        entry.gpu_loaded = true;
        entry.tab_loading.insert(SystemManagerTab::Gpu, false);
    }

    pub fn record_gpu_error(cx: &mut App, attempt: uuid::Uuid, error: String) {
        let g = cx.default_global::<Self>();
        let entry = g.ensure_attempt(attempt);
        entry.gpu_error = Some(error);
        entry.gpu_loading = false;
        entry.tab_loading.insert(SystemManagerTab::Gpu, false);
    }
}

/// Fold one shared terminal sample into the overview already on screen.
///
/// Counter deltas use the previous sample so CPU and network stay rates.
/// Per-core, swap, mounted disks, interfaces, and processes already collected
/// by the overview command stay in place.
#[cfg(test)]
pub fn merge_shared_server_stats(
    existing: Option<OverviewStatsSnapshot>,
    raw: &str,
    prev: &mut netcatty_transport::ssh::NetCpuSample,
) -> OverviewStatsSnapshot {
    let had_prev = prev.timestamp.is_some();
    let prev_total = prev.cpu_total;
    let stats = netcatty_transport::ssh::parse_server_stats(raw, Some(prev));
    let mut snap = existing.unwrap_or_default();
    // A cached shared sample repeats the previous counters; it carries no new delta.
    let has_delta = had_prev && prev.cpu_total != prev_total;
    if has_delta {
        snap.cpu_percent = Some(stats.cpu_percent);
    }
    snap.mem_used_mb = Some(stats.mem_used_bytes as f64 / 1_048_576.0);
    snap.mem_total_mb = Some(stats.mem_total_bytes as f64 / 1_048_576.0);
    if let Some(disk) = aggregate_mounted_disk_usage(&stats.disks) {
        snap.disk_percent = Some(disk.percent);
        snap.disk_used_gb = Some(disk.used_gb);
        snap.disk_total_gb = Some(disk.total_gb);
        snap.disks = stats.disks;
    } else if stats.disk_total_bytes > 0 {
        snap.disk_percent = Some(stats.disk_used_bytes as f32 / stats.disk_total_bytes as f32 * 100.0);
        snap.disk_used_gb = Some(stats.disk_used_bytes as f64 / 1_073_741_824.0);
        snap.disk_total_gb = Some(stats.disk_total_bytes as f64 / 1_073_741_824.0);
    }
    if has_delta {
        snap.net_rx_speed = stats.net_rx_bytes_per_sec as f64;
        snap.net_tx_speed = stats.net_tx_bytes_per_sec as f64;
    }
    snap.uptime_secs = Some(stats.uptime_secs);
    snap.load_average = stats.load_avg.to_vec();
    snap
}

pub fn apply_overview_to_panel_state(
    state: &mut SystemManagerPanelState,
    snap: &OverviewStatsSnapshot,
) {
    state.loaded = true;
    state.loading = false;
    state.error = None;
    if !snap.hostname.is_empty() {
        state.overview.hostname = snap.hostname.clone();
    }
    if !snap.os_name.is_empty() {
        state.overview.os_label = snap.os_name.clone();
    }
    if !snap.kernel_release.is_empty() {
        state.overview.kernel = snap.kernel_release.clone();
    }
    if let Some(secs) = snap.uptime_secs {
        let days = secs / 86_400;
        let hours = (secs % 86_400) / 3_600;
        let mins = (secs % 3_600) / 60;
        state.overview.uptime = if days > 0 {
            format!("{days}d {hours}h {mins}m")
        } else {
            format!("{hours}h {mins}m")
        };
    }
    if let Some(cpu) = snap.cpu_percent {
        state.overview.cpu_pct = cpu;
    }
    if let Some(used_mb) = snap.mem_used_mb {
        state.overview.mem_used_gb = (used_mb / 1024.0) as f32;
    }
    if let Some(total_mb) = snap.mem_total_mb {
        state.overview.mem_total_gb = (total_mb / 1024.0) as f32;
    }
    if let Some(disk_pct) = snap.disk_percent {
        state.overview.disk_pct = disk_pct;
    }
    if !snap.load_average.is_empty() {
        state.overview.load_avg = snap
            .load_average
            .iter()
            .map(|v| format!("{v:.2}"))
            .collect::<Vec<_>>()
            .join(" ");
    }
    state.overview.net_rx_mbps = ((snap.net_rx_speed * 8.0) / 1_000_000.0) as f32;
    state.overview.net_tx_mbps = ((snap.net_tx_speed * 8.0) / 1_000_000.0) as f32;

    let push_capped = |hist: &mut Vec<f32>, val: f32| {
        hist.push(val);
        if hist.len() > OVERVIEW_HISTORY_LIMIT {
            let extra = hist.len() - OVERVIEW_HISTORY_LIMIT;
            hist.drain(0..extra);
        }
    };
    push_capped(&mut state.cpu_history, state.overview.cpu_pct);
    let mem_pct = ratio_percent(snap.mem_used_mb, snap.mem_total_mb).unwrap_or(0.0);
    push_capped(&mut state.mem_history, mem_pct);
    push_capped(&mut state.disk_history, state.overview.disk_pct);
    push_capped(
        &mut state.net_history,
        state.overview.net_rx_mbps + state.overview.net_tx_mbps,
    );
}

