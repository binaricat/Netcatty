use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::system_manager::AcceleratorVendor;

    #[test]
    fn overview_retains_last_24_distinct_consecutive_samples() {
        let mut history = Vec::new();
        for n in 0..30 {
            let point = OverviewHistoryPoint { network: n as f32, ..Default::default() };
            push_overview_point(&mut history, point);
            push_overview_point(&mut history, point);
        }
        assert_eq!(history.len(), 24);
        assert_eq!(history[0].network, 6.);
        assert_eq!(history[23].network, 29.);
    }

    #[test]
    fn shared_terminal_sample_keeps_overview_details_and_counter_rates() {
        use std::time::{Duration, Instant};
        let existing = OverviewStatsSnapshot {
            cpu_per_core: vec![1.0, 2.0],
            swap_used_mb: Some(4.0),
            disks: vec![MountedDiskInfo {
                available_gb: None,
                mount_point: "/".into(),
                used_gb: 1.0,
                total_gb: 2.0,
                percent: 50.0,
                capacity_key: None,
                filesystem_type: Some("ext4".into()),
            }],
            net_interfaces: vec![NetInterfaceSample {
                name: "eth0".into(),
                rx_bytes: 1,
                tx_bytes: 2,
                rx_speed: 3.0,
                tx_speed: 4.0,
            }],
            top_processes: vec![TopProcessSample {
                pid: "1".into(),
                mem_percent: 1.0,
                command: "init".into(),
            }],
            hostname: "box".into(),
            ..OverviewStatsSnapshot::default()
        };
        let mut prev = netcatty_transport::ssh::NetCpuSample {
            cpu_total: 100,
            cpu_idle: 80,
            net_rx: 1_000,
            net_tx: 1_000,
            timestamp: Some(Instant::now() - Duration::from_secs(1)),
            ..Default::default()
        };
        let raw = "CPU 200 0 0 80 0\nMEM MemTotal: 2048\nMEM MemAvailable: 1024\nNET 5000 1000\nUP 12\nLOAD 0.5 0.4 0.3\n";
        let merged = merge_shared_server_stats(Some(existing), raw, &mut prev);
        assert_eq!(merged.cpu_per_core, vec![1.0, 2.0]);
        assert_eq!(merged.swap_used_mb, Some(4.0));
        assert_eq!(merged.disks.len(), 1);
        assert_eq!(merged.net_interfaces.len(), 1);
        assert_eq!(merged.top_processes.len(), 1);
        assert_eq!(merged.hostname, "box");
        assert!(merged.net_rx_speed > 0.0);
        assert!(merged.cpu_percent.unwrap_or(0.0) > 0.0);
    }

    #[test]
    fn shared_terminal_sample_prefers_df_usage_over_root_totals() {
        let raw = "DISK 100 81\nDISKS /:81:100:86:14:fs=ext4:/dev/a";
        let merged = merge_shared_server_stats(None, raw, &mut Default::default());
        assert_eq!(merged.disk_percent, Some(86.));
        assert_eq!(merged.disk_used_gb, Some(81.));
        assert_eq!(merged.disk_total_gb, Some(100.));
    }

    #[test]
    fn format_monitor_rate_matches_decimal_units() {
        assert_eq!(format_monitor_rate(None), "--");
        assert_eq!(format_monitor_rate(Some(-1.0)), "--");
        assert_eq!(format_monitor_rate(Some(f64::NAN)), "--");
        assert_eq!(format_monitor_rate(Some(0.0)), "0.0 KB/s");
        assert_eq!(format_monitor_rate(Some(10240.0)), "10.2 KB/s");
        assert_eq!(format_monitor_rate(Some(2_500_000.0)), "2.5 MB/s");
        assert_eq!(format_monitor_rate(Some(1_500_000_000.0)), "1.5 GB/s");
    }

    #[test]
    fn disk_io_parser_and_rate_delta_require_two_valid_samples() {
        assert!(parse_disk_io("").is_none());
        assert!(parse_disk_io("bad").is_none());
        let first = parse_disk_io("100.0;nvme0n1:100:200,sda:50:80,").expect("valid diskio");
        assert_eq!(disk_io_rates(Some(&first), None), (None, None));

        // 1 second later: nvme +20 read, +40 write sectors; sda +0 read, +0 write sectors => 20*512 = 10240 B/s read, 40*512 = 20480 B/s write
        let second = parse_disk_io("101.0;nvme0n1:120:240,sda:50:80,").expect("valid diskio 2");
        assert_eq!(
            disk_io_rates(Some(&second), Some(&first)),
            (Some(10240.0), Some(20480.0))
        );

        // Counter reset returns unavailable instead of negative rate
        let reset = parse_disk_io("102.0;nvme0n1:10:20,sda:50:80,").expect("valid reset");
        assert_eq!(disk_io_rates(Some(&reset), Some(&second)), (None, None));
    }

    #[test]
    fn overview_stats_parser_extracts_cpu_per_core_and_disk_io_deltas() {
        assert!(overview_stats_command_posix().len() < 8000);
        let mut prev = OverviewPrevSample::default();
        let sample1 = "CPURAW:1000 400|CORES:4|PERCORERAW:250:100,250:100,250:100,250:100|MEMINFO:16000 4000 500 3500 2048 1536|PROCS:101;12.4;postgres|NET:eth0:1000:500|DISKIO:100.0;sda:100:200|DISKS:/:20.000000:100.000000:20:/dev/sda1|HOST:prod-1|OS:Ubuntu 24.04|KERNEL:6.8.0|UPTIME:90060|LOAD:0.80 0.65 0.50";
        let s1 = parse_overview_stats_output(sample1, &mut prev, 1_000, Some(18.0)).unwrap();
        assert_eq!(s1.cpu_cores, Some(4));
        assert_eq!(s1.cpu_per_core, vec![0.0, 0.0, 0.0, 0.0]);
        assert_eq!(s1.disk_read_speed, None);
        assert_eq!(s1.disk_write_speed, None);
        assert_eq!(s1.mem_total_mb, Some(16000.0));
        assert_eq!(s1.mem_used_mb, Some(8000.0));
        assert_eq!(s1.swap_total_mb, Some(2048.0));
        assert_eq!(s1.swap_used_mb, Some(512.0));
        assert_eq!(s1.latency_ms, Some(18.0));

        // Sample 2 (+1s): total +100 per core, idle 20/50/80/0 => 80%, 50%, 20%, 100%
        let sample2 = "CPURAW:1400 550|CORES:4|PERCORERAW:350:120,350:150,350:180,350:100|MEMINFO:16000 4000 500 3500 2048 1536|PROCS:101;12.4;postgres|NET:eth0:3000:1500|DISKIO:101.0;sda:140:280|DISKS:/:20.000000:100.000000:20:/dev/sda1|HOST:prod-1|OS:Ubuntu 24.04|KERNEL:6.8.0|UPTIME:90061|LOAD:0.80 0.65 0.50";
        let s2 = parse_overview_stats_output(sample2, &mut prev, 2_000, Some(14.0)).unwrap();
        assert_eq!(s2.cpu_per_core, vec![80.0, 50.0, 20.0, 100.0]);
        assert_eq!(s2.disk_read_speed, Some(20480.0));
        assert_eq!(s2.disk_write_speed, Some(40960.0));
        assert!((s2.net_rx_speed - 2000.0).abs() < 0.01);
        assert!((s2.net_tx_speed - 1000.0).abs() < 0.01);
    }

    #[test]
    fn gpu_telemetry_history_caps_at_24_samples_and_clears_per_attempt() {
        assert_eq!(format_mb(None), "--");
        assert_eq!(format_mb(Some(512.0)), "512 MB");
        assert_eq!(format_mb(Some(49152.0)), "48.0 GB");
        assert_eq!(ratio_percent(Some(4096.0), Some(16384.0)), Some(25.0));
        assert_eq!(ratio_percent(Some(10.0), Some(0.0)), None);

        let dev = AcceleratorDeviceInfo {
            vendor: AcceleratorVendor::Nvidia,
            index: 0,
            uuid: "GPU-123".into(),
            name: "RTX 4090".into(),
            utilization_percent: Some(64.0),
            memory_used_mb: Some(12288.0),
            memory_total_mb: Some(24576.0),
            temperature_c: Some(58.0),
            power_draw_w: Some(210.0),
            power_limit_w: Some(450.0),
            fan_percent: Some(42.0),
            driver_version: Some("550.54".into()),
            health: Some("OK".into()),
        };
        assert_eq!(gpu_device_key(&dev), "nvidia-0-GPU-123");

        let mut store = SystemManagerTelemetryGlobal::default();
        let a1 = uuid::Uuid::new_v4();
        let entry = store.ensure_attempt(a1);
        for step in 0..30u32 {
            let samples = entry.gpu_history.entry(gpu_device_key(&dev)).or_default();
            samples.push(GpuHistorySample {
                util: step as f32,
                memory: 50.0,
            });
            if samples.len() > GPU_HISTORY_LIMIT {
                let extra = samples.len() - GPU_HISTORY_LIMIT;
                samples.drain(0..extra);
            }
        }
        let hist = &store.attempt(Some(a1)).unwrap().gpu_history["nvidia-0-GPU-123"];
        assert_eq!(hist.len(), GPU_HISTORY_LIMIT);
        assert_eq!(hist.first().unwrap().util, 6.0);
        assert_eq!(hist.last().unwrap().util, 29.0);
        store.clear_attempt(a1);
        assert!(store.attempt(Some(a1)).is_none());
    }

    #[test]
    fn gpu_history_separates_devices_and_resets_across_attempts() {
        let mut store = SystemManagerTelemetryGlobal::default();
        let a1 = uuid::Uuid::new_v4();
        let a2 = uuid::Uuid::new_v4();
        let snap1 = AcceleratorSnapshot {
            devices: vec![
                AcceleratorDeviceInfo {
                    vendor: AcceleratorVendor::Nvidia,
                    index: 0,
                    uuid: "GPU-A".into(),
                    name: "L40S".into(),
                    utilization_percent: Some(72.0),
                    memory_used_mb: Some(24576.0),
                    memory_total_mb: Some(49152.0),
                    temperature_c: None,
                    power_draw_w: None,
                    power_limit_w: None,
                    fan_percent: None,
                    driver_version: None,
                    health: None,
                },
                AcceleratorDeviceInfo {
                    vendor: AcceleratorVendor::Ascend,
                    index: 1,
                    uuid: "".into(),
                    name: "Ascend 910B".into(),
                    utilization_percent: Some(33.0),
                    memory_used_mb: Some(16384.0),
                    memory_total_mb: Some(65536.0),
                    temperature_c: None,
                    power_draw_w: None,
                    power_limit_w: None,
                    fan_percent: None,
                    driver_version: None,
                    health: None,
                },
            ],
            processes: vec![AcceleratorProcessInfo {
                vendor: AcceleratorVendor::Nvidia,
                gpu_index: 0,
                pid: 4242,
                process_name: "python".into(),
                memory_used_mb: Some(8192.0),
            }],
            nvidia_driver_version: Some("550.54".into()),
            probed_at: 1000,
        };
        let entry1 = store.ensure_attempt(a1);
        for d in &snap1.devices {
            let key = gpu_device_key(d);
            entry1.gpu_history.entry(key).or_default().push(GpuHistorySample {
                util: d.utilization_percent.unwrap() as f32,
                memory: ratio_percent(d.memory_used_mb, d.memory_total_mb).unwrap(),
            });
        }
        entry1.gpu_snapshot = Some(snap1);
        assert!(store.attempt(Some(a1)).unwrap().gpu_history.contains_key("nvidia-0-GPU-A"));
        assert!(store.attempt(Some(a1)).unwrap().gpu_history.contains_key("ascend-1-Ascend 910B"));
        assert!(store.attempt(Some(a2)).is_none());
    }
}
