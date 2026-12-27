use super::*;
use crate::backend::{
    ServerDiskMount, ServerGpuDeviceStats, ServerNetInterface, ServerStats, ServerTopProcess,
};

fn sample_stats(with_gpu: bool) -> ServerStats {
    ServerStats {
        fd_used: Some(1200),
        fd_max: Some(65536),
        cpu_percent: 42.0,
        cpu_pending: false,
        cpu_cores: Some(8),
        cpu_per_core: vec![20.0, 75.0, 95.0, 10.0],
        gpu_percent: with_gpu.then_some(65.0),
        gpu_name: with_gpu.then(|| "NVIDIA RTX 4090".into()),
        gpu_mem_used_mb: with_gpu.then_some(8192.0),
        gpu_mem_total_mb: with_gpu.then_some(24576.0),
        gpus: if with_gpu {
            vec![ServerGpuDeviceStats {
                index: 0,
                name: Some("NVIDIA RTX 4090".into()),
                utilization: Some(65.0),
                memory_used_mb: Some(8192.0),
                memory_total_mb: Some(24576.0),
            }]
        } else {
            Vec::new()
        },
        mem_used_bytes: 8 * 1024 * 1024 * 1024,
        mem_total_bytes: 32 * 1024 * 1024 * 1024,
        mem_buffers_bytes: 1024 * 1024 * 1024,
        mem_cached_bytes: 4 * 1024 * 1024 * 1024,
        mem_free_bytes: 19 * 1024 * 1024 * 1024,
        swap_used_bytes: 512 * 1024 * 1024,
        swap_total_bytes: 4 * 1024 * 1024 * 1024,
        top_processes: vec![ServerTopProcess {
            mem_percent: 12.5,
            command: "/usr/bin/postgres -D /var/lib/postgresql".into(),
        }],
        disk_used_bytes: 120 * 1024 * 1024 * 1024,
        disk_total_bytes: 200 * 1024 * 1024 * 1024,
        disks: vec![ServerDiskMount {
            available_gb: None,
            capacity_key: None,
            filesystem_type: Some("ext4".into()),
            mount_point: "/".into(),
            used_gb: 120.0,
            total_gb: 200.0,
            percent: 60.0,
        }],
        net_rx_bytes_per_sec: 1_500_000,
        net_tx_bytes_per_sec: 250_000,
        net_interfaces: vec![ServerNetInterface {
            name: "eth0".into(),
            rx_bytes_per_sec: 1_500_000,
            tx_bytes_per_sec: 250_000,
        }],
        latency_ms: Some(14),
        uptime_secs: 86_400,
        load_avg: [0.5, 0.4, 0.3],
        last_updated_ms: Some(1_700_000_000_000),
    }
}

#[test]
fn server_stats_thresholds_visibility_and_hover_cards() {
    // Threshold color helpers: CPU/GPU 69/70/90, Disk 79/80/90
    assert_eq!(cpu_gpu_threshold_tone(69.9), ServerStatsTone::Emerald);
    assert_eq!(cpu_gpu_threshold_tone(70.0), ServerStatsTone::Amber);
    assert_eq!(cpu_gpu_threshold_tone(90.0), ServerStatsTone::Red);
    assert_eq!(disk_threshold_tone(79.9), ServerStatsTone::Emerald);
    assert_eq!(disk_threshold_tone(80.0), ServerStatsTone::Amber);
    assert_eq!(disk_threshold_tone(90.0), ServerStatsTone::Red);

    // 5 chips with GPU + net, 4 chips when GPU absent
    let full = sample_stats(true);
    assert_eq!(
        visible_server_stats_chips(&full),
        vec![
            ServerStatsHoverCard::Cpu,
            ServerStatsHoverCard::Gpu,
            ServerStatsHoverCard::Memory,
            ServerStatsHoverCard::Disk,
            ServerStatsHoverCard::Network,
        ]
    );
    let no_gpu = sample_stats(false);
    assert_eq!(visible_server_stats_chips(&no_gpu).len(), 4);
    assert!(!visible_server_stats_chips(&no_gpu).contains(&ServerStatsHoverCard::Gpu));

    // Width gate < 760px hides stats
    assert!(!should_show_inline_server_stats(759.0, true));
    assert!(should_show_inline_server_stats(760.0, true));

    // Strip + all 5 HoverCards construct cleanly
    let colors = crate::themes::default_dark_theme().chrome_colors();
    let messages = netcatty_ui::i18n::Messages::for_locale("en");
    let _strip = render_server_stats_strip("s1", &full, &colors, |_, _, _| {});
    for card in [
        ServerStatsHoverCard::Cpu,
        ServerStatsHoverCard::Gpu,
        ServerStatsHoverCard::Memory,
        ServerStatsHoverCard::Disk,
        ServerStatsHoverCard::Network,
    ] {
        let _el = render_server_stats_hover_card(card, &full, 960.0, messages, &colors, |_, _, _| {});
    }
}

#[test]
fn first_sample_is_distinct_from_a_measured_idle_cpu() {
    let mut stats = ServerStats { cpu_pending: true, ..Default::default() };
    assert_eq!(stats.cpu_label(), "--");
    stats.cpu_pending = false;
    assert_eq!(stats.cpu_label(), "0%");
}

#[test]
fn linux_file_descriptor_labels_match_electron() {
    for (value, expected) in [(512, "512"), (1500, "1.5K"), (52000, "52K"),
        (9_200_000, "9.2M"), (i64::MAX as u64, "∞")] {
        assert_eq!(fd_count(value), expected);
    }
}

#[test]
fn terminal_disk_summary_groups_local_capacity_and_scales_each_side() {
    assert_eq!(disk_range(71.12, 878.15), "71.12/878.15G");
    assert_eq!(disk_range(136.37, 7096.47), "136.37G/6.93T");
    assert_eq!(disk_range(512., 2097152.), "512G/2P");
    assert_eq!(disk_range(1.125, 10.5), "1.13/10.5G");
    assert_eq!(tenths(0.25), "0.3");
    assert_eq!(format_bytes_rate(1536), "1.5K/s");
    let mut stats = sample_stats(false);
    stats.disks = netcatty_domain::system_disk::parse_mounts(
        "/:30:100:30:apfs:/dev/disk1,/Volumes/data:60:100:60:apfs:/dev/disk1,/home:30:100:30:fs=ext4:/dev/vdb,/s:200:500:40:fs=nfs4:server:/share,/c:10:999:1:rclone:cloud"
    );
    assert_eq!(disk_summary(&stats), ("90/200G (45%)".into(), 45.));
    stats.disks.drain(0..3);
    assert_eq!(disk_summary(&stats), ("120/200G (60%)".into(), 60.));
    stats.disks = netcatty_domain::system_disk::parse_mounts("/:81:100:86:14:fs=ext4:/dev/a");
    assert_eq!(disk_summary(&stats), ("81/100G (86%)".into(), 86.));
    assert_eq!(disk_summary(&ServerStats::default()).0, "--");
}
