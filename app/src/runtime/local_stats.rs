//! One native machine sample for all visible local terminals and the system overview.
//! No shell invocation, session input, network requests or idle background timer.
use crate::chrome::side_panel::system_manager::telemetry::{
    NetInterfaceSample, OverviewStatsSnapshot, TopProcessSample,
};

use netcatty_domain::system_disk::{aggregate_mounted_disk_usage, MountedDiskInfo};
use netcatty_transport::types::ServerStats;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, System};

const GIB: f64 = 1_073_741_824.;

#[derive(Clone)]
struct Sample {
    stats: ServerStats,
    hostname: String,
    os: String,
    kernel: String,
    counters: std::collections::HashMap<String, (u64, u64)>,
}

#[derive(Default)]
struct Sampler {
    system: System,
    last: Option<(Instant, Sample)>,
}

impl Sampler {
    fn read(&mut self) -> Sample {
        // Interleaved toolbar and overview reads need the same CPU/network
        // baseline. Never refresh faster than the OS can supply a CPU delta.
        if let Some((when, sample)) = &self.last {
            if when.elapsed() < Duration::from_secs(1) {
                return sample.clone();
            }
        }
        let sys = &mut self.system;
        let (prev, since) = match &self.last {
            Some((when, sample)) if when.elapsed() < Duration::from_secs(310) => {
                (sample.counters.clone(), *when)
            }
            _ => {
                sys.refresh_cpu_usage();
                let prev = counters();
                let since = Instant::now();
                std::thread::sleep(
                    sysinfo::MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(50),
                );
                (prev, since)
            }
        };
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let counters = counters();
        let now = Instant::now();
        let seconds = now.duration_since(since).as_secs_f64();
        let load = System::load_average();
        let mut stats = ServerStats {
            cpu_percent: sys.global_cpu_usage().clamp(0., 100.),
            cpu_instant: true,
            cpu_cores: Some(sys.cpus().len() as u32),
            cpu_per_core: sys
                .cpus()
                .iter()
                .map(|c| c.cpu_usage().clamp(0., 100.))
                .collect(),
            mem_total_bytes: sys.total_memory(),
            mem_used_bytes: sys.used_memory(),
            mem_free_bytes: sys.free_memory(),
            mem_cached_bytes: sys.available_memory().saturating_sub(sys.free_memory()),
            swap_used_bytes: sys.used_swap(),
            swap_total_bytes: sys.total_swap(),
            uptime_secs: System::uptime(),
            load_avg: [load.one as f32, load.five as f32, load.fifteen as f32],
            ..Default::default()
        };
        for (name, &(rx, tx)) in &counters {
            let &(old_rx, old_tx) = prev.get(name).unwrap_or(&(rx, tx));
            let rate = |change: u64| (change as f64 / seconds).round() as u64;
            let down = rate(rx.saturating_sub(old_rx));
            let up = rate(tx.saturating_sub(old_tx));
            stats.net_rx_bytes_per_sec = stats.net_rx_bytes_per_sec.saturating_add(down);
            stats.net_tx_bytes_per_sec = stats.net_tx_bytes_per_sec.saturating_add(up);
            stats.net_interfaces.push((name.clone(), down, up));
        }
        stats.net_interfaces.sort_by(|a, b| a.0.cmp(&b.0));
        for disk in Disks::new_with_refreshed_list().list() {
            let total = disk.total_space();
            let point = disk.mount_point();
            // macOS exposes multiple volumes backed by the same startup container.
            if total == 0 || cfg!(target_os = "macos") && point.starts_with("/System/Volumes") {
                continue;
            }
            let used = total.saturating_sub(disk.available_space());
            stats.disks.push(MountedDiskInfo {
                mount_point: point.to_string_lossy().into_owned(),
                used_gb: used as f64 / GIB,
                total_gb: total as f64 / GIB,
                available_gb: Some(disk.available_space() as f64 / GIB),
                percent: (used as f64 * 100. / total as f64) as f32,
                filesystem_type: Some(disk.file_system().to_string_lossy().into_owned()),
                capacity_key: if cfg!(windows) {
                    None
                } else {
                    Some(disk.name().to_string_lossy().into_owned())
                },
            });
        }
        if let Some(disk) = aggregate_mounted_disk_usage(&stats.disks) {
            stats.disk_total_bytes = (disk.total_gb * GIB) as u64;
            stats.disk_used_bytes = (disk.used_gb * GIB) as u64;
        }
        let sample = Sample {
            stats,
            counters,
            hostname: System::host_name().unwrap_or_else(|| "localhost".into()),
            os: System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()),
            kernel: System::kernel_version().unwrap_or_default(),
        };
        self.last = Some((now, sample.clone()));
        sample
    }
}

fn counters() -> std::collections::HashMap<String, (u64, u64)> {
    Networks::new_with_refreshed_list()
        .list()
        .iter()
        .filter(|(name, data)| {
            !matches!(name.as_str(), "lo" | "lo0")
                && (data.total_received() > 0 || data.total_transmitted() > 0)
        })
        .map(|(name, data)| {
            (
                name.clone(),
                (data.total_received(), data.total_transmitted()),
            )
        })
        .collect()
}

// Wake an open overview when a toolbar has a new sample. A narrow pane
// or disabled toolbar leaves the overview on its own configured timer.
static TOOLBAR_UPDATED: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(crate) async fn wait_for_toolbar_or_timeout(delay: Duration) {
    let _ = tokio::time::timeout(delay, TOOLBAR_UPDATED.notified()).await;
}

pub(crate) fn toolbar() -> ServerStats {
    let reading = sample();
    TOOLBAR_UPDATED.notify_waiters();
    reading.stats
}

fn sample() -> Sample {
    static MACHINE: LazyLock<Mutex<Sampler>> = LazyLock::new(Default::default);
    MACHINE.lock().unwrap_or_else(|e| e.into_inner()).read()
}

pub(crate) fn overview() -> OverviewStatsSnapshot {
    let Sample {
        stats,
        hostname,
        kernel,
        os,
        counters,
    } = sample();
    let disk = aggregate_mounted_disk_usage(&stats.disks);
    let mb = |bytes: u64| Some(bytes as f64 / 1_048_576.);
    let net_interfaces = stats
        .net_interfaces
        .into_iter()
        .map(|(name, rx, tx)| {
            let (rx_bytes, tx_bytes) = counters[&name];
            NetInterfaceSample {
                name,
                rx_bytes,
                tx_bytes,
                rx_speed: rx as f64,
                tx_speed: tx as f64,
            }
        })
        .collect();

    // The top-process list is only needed while the overview is open.
    let mut processes = System::new();
    processes.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        sysinfo::ProcessRefreshKind::new().with_memory(),
    );
    let mut rows: Vec<_> = processes
        .processes()
        .values()
        .filter(|p| p.memory() > 0)
        .collect();
    rows.sort_unstable_by_key(|p| std::cmp::Reverse(p.memory()));
    let top_processes = rows
        .into_iter()
        .take(10)
        .map(|p| TopProcessSample {
            pid: p.pid().to_string(),
            command: p.name().to_string_lossy().into_owned(),
            mem_percent: 100. * p.memory() as f32 / stats.mem_total_bytes.max(1) as f32,
        })
        .collect();
    OverviewStatsSnapshot {
        hostname,
        os_name: os,
        kernel_release: kernel,
        uptime_secs: Some(stats.uptime_secs),
        load_average: if cfg!(windows) {
            vec![]
        } else {
            stats.load_avg.to_vec()
        },
        cpu_percent: Some(stats.cpu_percent),
        cpu_cores: stats.cpu_cores,
        cpu_per_core: stats.cpu_per_core,
        mem_used_mb: mb(stats.mem_used_bytes),
        mem_total_mb: mb(stats.mem_total_bytes),
        swap_used_mb: mb(stats.swap_used_bytes),
        swap_total_mb: mb(stats.swap_total_bytes),
        disk_percent: disk.as_ref().map(|d| d.percent),
        disk_used_gb: disk.as_ref().map(|d| d.used_gb),
        disk_total_gb: disk.as_ref().map(|d| d.total_gb),
        disks: stats.disks,
        net_interfaces,
        top_processes,
        net_rx_speed: stats.net_rx_bytes_per_sec as f64,
        net_tx_speed: stats.net_tx_bytes_per_sec as f64,
        ..Default::default()
    }
}
