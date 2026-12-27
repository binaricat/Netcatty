use super::*;

pub const OVERVIEW_HISTORY_LIMIT: usize = 24;
pub const GPU_HISTORY_LIMIT: usize = 24;

// ---------------------------------------------------------------------------
// Shared Formatters (`domain/monitorFormatting.ts`, `SystemOverviewTab.tsx`, `GpuManagerTab.tsx`)
// ---------------------------------------------------------------------------

/// Decimal byte-rate units shared by Disk I/O (`domain/monitorFormatting.ts:2-7`).
pub fn format_monitor_rate(value: Option<f64>) -> String {
    let Some(v) = value.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "--".to_string();
    };
    if v >= 1e9 {
        format!("{:.1} GB/s", v / 1e9)
    } else if v >= 1e6 {
        format!("{:.1} MB/s", v / 1e6)
    } else {
        format!("{:.1} KB/s", v / 1e3)
    }
}

/// Binary throughput units used by Network MetricCard and Network Interfaces (`SystemOverviewTab.tsx:55-61`).
pub fn format_throughput_bytes(bytes_per_sec: Option<f64>) -> String {
    match bytes_per_sec.filter(|v| v.is_finite() && *v >= 0.0) {
        Some(value) => format!("{}/s", format_bytes_iec(Some(value))),
        None => "--".into(),
    }
}

/// Binary cumulative byte size (`SystemOverviewTab.tsx:46-53`).
pub fn format_bytes_iec(bytes: Option<f64>) -> String {
    let Some(mut v) = bytes.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "--".to_string();
    };
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut idx = 0usize;
    while v >= 1024.0 && idx < UNITS.len() - 1 {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", v.round() as u64, UNITS[idx])
    } else {
        format!("{v:.1} {}", UNITS[idx])
    }
}

/// Memory size in MB (`>= 1024` rendered as `{:.1} GB`, else rounded `{} MB`) (`GpuManagerTab.tsx:44-49`).
pub fn format_mb(mb: Option<f64>) -> String {
    let Some(v) = mb.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "--".to_string();
    };
    if v >= 1024.0 {
        format!("{:.1} GB", v / 1024.0)
    } else {
        format!("{} MB", v.round() as u64)
    }
}

/// Percentage from `(used, total)` returning `None` when total is missing/zero (`GpuManagerTab.tsx:51-55`).
pub fn ratio_percent(used: Option<f64>, total: Option<f64>) -> Option<f32> {
    let u = used.filter(|v| v.is_finite() && *v >= 0.0)?;
    let t = total.filter(|v| v.is_finite() && *v > 0.0)?;
    Some(((u / t) * 100.0).clamp(0.0, 100.0) as f32)
}

/// GPU device rolling-history key (`GpuManagerTab.tsx:57-59`).
pub fn gpu_device_key(device: &AcceleratorDeviceInfo) -> String {
    let tail = if device.uuid.trim().is_empty() {
        device.name.as_str()
    } else {
        device.uuid.as_str()
    };
    format!("{}-{}-{tail}", device.vendor.as_str(), device.index)
}

pub fn format_percent(value: Option<f32>) -> String {
    let Some(v) = value.filter(|v| v.is_finite()) else {
        return "--".to_string();
    };
    format!("{}%", v.clamp(0.0, 100.0).round() as u32)
}

pub fn format_duration_compact(
    seconds: Option<u64>,
    messages: crate::chrome::i18n::Messages,
) -> String {
    let Some(total) = seconds else {
        return "--".to_string();
    };
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    if days > 0 {
        messages.format(
            "systemManager.overview.duration.daysHours",
            &[("days", &days.to_string()), ("hours", &hours.to_string())],
        )
    } else if hours > 0 {
        messages.format(
            "systemManager.overview.duration.hoursMinutes",
            &[
                ("hours", &hours.to_string()),
                ("minutes", &minutes.to_string()),
            ],
        )
    } else {
        messages.format(
            "systemManager.overview.duration.minutes",
            &[("minutes", &minutes.to_string())],
        )
    }
}

// ---------------------------------------------------------------------------
// Disk I/O (`electron/bridges/sshBridge/monitorDiskIo.cjs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct DiskIoDeviceCounters {
    pub read_sectors: u64,
    pub write_sectors: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiskIoSnapshot {
    pub timestamp: f64,
    pub devices: BTreeMap<String, DiskIoDeviceCounters>,
}

/// Parse `<uptime_secs>;<dev>:<read_sectors>:<write_sectors>,...` (`monitorDiskIo.cjs:31-47`).
pub fn parse_disk_io(text: &str) -> Option<DiskIoSnapshot> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split(';');
    let time_str = parts.next()?;
    let counters_str = parts.next()?;
    if parts.next().is_some() || time_str.is_empty() || counters_str.is_empty() {
        return None;
    }
    let timestamp: f64 = time_str.parse().ok()?;
    if !timestamp.is_finite() || timestamp < 0.0 {
        return None;
    }
    let mut devices = BTreeMap::new();
    for entry in counters_str.trim_end_matches(',').split(',') {
        if entry.is_empty() {
            continue;
        }
        let mut fields = entry.split(':');
        let name = fields.next()?;
        let read_s = fields.next()?;
        let write_s = fields.next()?;
        if fields.next().is_some() {
            return None;
        }
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'!' | b'-'))
            || devices.contains_key(name)
        {
            return None;
        }
        let read_sectors: u64 = read_s.parse().ok()?;
        let write_sectors: u64 = write_s.parse().ok()?;
        devices.insert(
            name.to_string(),
            DiskIoDeviceCounters {
                read_sectors,
                write_sectors,
            },
        );
    }
    if devices.is_empty() {
        return None;
    }
    Some(DiskIoSnapshot { timestamp, devices })
}

/// Compute aggregate read/write bytes/sec across Linux block devices (`monitorDiskIo.cjs:49-63`).
/// Returns `(None, None)` until two valid monotonic samples exist.
pub fn disk_io_rates(
    current: Option<&DiskIoSnapshot>,
    previous: Option<&DiskIoSnapshot>,
) -> (Option<f64>, Option<f64>) {
    let (Some(curr), Some(prev)) = (current, previous) else {
        return (None, None);
    };
    if curr.devices.len() != prev.devices.len() {
        return (None, None);
    }
    let seconds = curr.timestamp - prev.timestamp;
    if !(seconds > 0.0) || !seconds.is_finite() {
        return (None, None);
    }
    let mut read_bytes = 0.0f64;
    let mut write_bytes = 0.0f64;
    for (name, counters) in &curr.devices {
        let Some(before) = prev.devices.get(name) else {
            return (None, None);
        };
        if counters.read_sectors < before.read_sectors
            || counters.write_sectors < before.write_sectors
        {
            return (None, None);
        }
        read_bytes += ((counters.read_sectors - before.read_sectors) as f64) * 512.0;
        write_bytes += ((counters.write_sectors - before.write_sectors) as f64) * 512.0;
    }
    (Some(read_bytes / seconds), Some(write_bytes / seconds))
}

// ---------------------------------------------------------------------------
// Mounted Disk Usage Aggregation (`domain/systemDiskUsage.ts`)
// ---------------------------------------------------------------------------

pub use netcatty_domain::system_disk::{aggregate_mounted_disk_usage, MountedDiskInfo};

// ---------------------------------------------------------------------------
// Overview Stats Command & Parser (`sessionOps.cjs:1200-1790`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct OverviewPrevSample {
    pub cpu_total: u64,
    pub cpu_idle: u64,
    pub per_core: Vec<(u64, u64)>,
    pub net_interfaces: HashMap<String, (u64, u64)>,
    pub net_timestamp_ms: Option<u64>,
    pub disk_io: Option<DiskIoSnapshot>,
}

impl OverviewPrevSample {
    /// True until a first sample has been recorded; rate fields need two samples.
    pub fn is_empty(&self) -> bool {
        self.cpu_total == 0
            && self.per_core.is_empty()
            && self.net_timestamp_ms.is_none()
            && self.disk_io.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetInterfaceSample {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_speed: f64,
    pub tx_speed: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopProcessSample {
    pub pid: String,
    pub mem_percent: f32,
    pub command: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OverviewStatsSnapshot {
    pub cpu_percent: Option<f32>,
    pub cpu_cores: Option<u32>,
    pub cpu_per_core: Vec<f32>,
    pub mem_used_mb: Option<f64>,
    pub mem_total_mb: Option<f64>,
    pub swap_used_mb: Option<f64>,
    pub swap_total_mb: Option<f64>,
    pub disk_percent: Option<f32>,
    pub disk_used_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
    pub disks: Vec<MountedDiskInfo>,
    pub disk_read_speed: Option<f64>,
    pub disk_write_speed: Option<f64>,
    pub net_rx_speed: f64,
    pub net_tx_speed: f64,
    pub net_interfaces: Vec<NetInterfaceSample>,
    pub top_processes: Vec<TopProcessSample>,
    pub hostname: String,
    pub os_name: String,
    pub kernel_release: String,
    pub uptime_secs: Option<u64>,
    pub load_average: Vec<f32>,
    pub latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OverviewHistoryPoint {
    pub cpu: f32,
    pub memory: f32,
    pub disk: f32,
    pub network: f32,
}

pub(super) fn push_overview_point(history: &mut Vec<OverviewHistoryPoint>, point: OverviewHistoryPoint) {
    if history.last() == Some(&point) {
        return;
    }
    history.push(point);
    history.drain(..history.len().saturating_sub(OVERVIEW_HISTORY_LIMIT));
}

pub use netcatty_transport::ssh::overview_stats_command_posix;
