use super::*;

#[cfg(test)]
impl SftpWorkspaceState {
    /// Seeded workspace fixture strictly for unit tests.
    pub fn seeded_for_test() -> Self {
        let mut fs_dirs = BTreeMap::new();
        let mut fs_contents = BTreeMap::new();
        seed_virtual_filesystems(&mut fs_dirs, &mut fs_contents);

        let left_tab = make_tab(
            "sftp-left-local",
            "Local",
            true,
            None,
            LOCAL_FS_KEY,
            "/Users/ops/workspace",
            true,
        );
        let right_tab_primary = make_tab(
            "sftp-right-prod-eu-01",
            "prod-eu-01",
            false,
            Some("host-prod-eu-01".to_string()),
            "host-prod-eu-01",
            "/srv/netcatty",
            true,
        );
        let right_tab_secondary = make_tab(
            "sftp-right-stg-api-01",
            "stg-api-01",
            false,
            Some("host-stg-api-01".to_string()),
            "host-stg-api-01",
            "/opt/services",
            true,
        );

        Self {
            default_show_hidden: true,
            display: Default::default(),
            column_visibility: super::super::column_layout::DEFAULT_SFTP_COLUMN_VISIBILITY,
            focused_side: SftpPaneSide::Left,
            split_ratio: 0.5,
            magnified_side: None,
            left: SftpPaneState {
                strip: Default::default(), column_press: Default::default(),
                side: SftpPaneSide::Left,
                active_tab_id: left_tab.id.clone(),
                tabs: vec![left_tab],
                bookmarks: vec![
                    SftpBookmark {
                        id: "bm-local-ws".into(),
                        label: "Workspace".into(),
                        path: "/Users/ops/workspace".into(),
                        global: false,
                    },
                    SftpBookmark {
                        id: "bm-local-deploy".into(),
                        label: "Deploy Bundle".into(),
                        path: "/Users/ops/workspace/deploy".into(),
                        global: false,
                    },
                    SftpBookmark {
                        id: "bm-local-configs".into(),
                        label: "Configs".into(),
                        path: "/Users/ops/workspace/configs".into(),
                        global: true,
                    },
                ],
            },
            sidebar: SftpPaneState { strip: Default::default(), column_press: Default::default(), side:SftpPaneSide::Sidebar, active_tab_id:String::new(), tabs:vec![], bookmarks:vec![] },
            right: SftpPaneState {
                strip: Default::default(), column_press: Default::default(),
                side: SftpPaneSide::Right,
                active_tab_id: right_tab_primary.id.clone(),
                tabs: vec![right_tab_primary, right_tab_secondary],
                bookmarks: vec![
                    SftpBookmark {
                        id: "bm-remote-app".into(),
                        label: "Netcatty App".into(),
                        path: "/srv/netcatty".into(),
                        global: false,
                    },
                    SftpBookmark {
                        id: "bm-remote-etc".into(),
                        label: "Remote Configs".into(),
                        path: "/srv/netcatty/etc".into(),
                        global: false,
                    },
                    SftpBookmark {
                        id: "bm-remote-logs".into(),
                        label: "Service Logs".into(),
                        path: "/srv/netcatty/logs".into(),
                        global: true,
                    },
                ],
            },
            transfers: seed_sample_transfers(),
            transfer_center: SftpTransferCenter::new(6),
            transfer_queue_height: SFTP_TRANSFER_QUEUE_DEFAULT_HEIGHT,
            transfer_queue_collapsed: false,
            transfer_filter: SftpTransferFilter::All,
            close_pause: None,
            user_paused: Default::default(),
            collapsed_transfer_parents: Default::default(),
            transfer_scroll: gpui_kit::ScrollHandle::new(),
            sidebar_transfer_scroll: gpui_kit::ScrollHandle::new(),
            transfer_child_name_width: SFTP_TRANSFER_CHILD_NAME_DEFAULT_W,
            active_popover: None,
            file_menu_focus: None,
            file_menu_scroll: gpui_kit::ScrollHandle::new(),
            file_menu_position: Default::default(),
            active_modal: None,
            host_picker_queries: Default::default(),
            host_picker_selected_index: Cell::new(0),
            host_picker_scroll: gpui_kit::ScrollHandle::new(),
            host_picker_scrolled_to: Cell::new(usize::MAX),
            host_picker_keyboard_nav: Cell::new(true),
            bookmark_menu: Default::default(),
            directories_first: true,
            local_bookmarks: Vec::new(),
            global_bookmarks: Vec::new(),
            host_bookmarks: BTreeMap::new(),
            clipboard: None,
            credential_prompts: Default::default(),
            host_key_prompts: Default::default(),
            live_conflicts: Default::default(),
            chmod_octal_input: String::new(),
            pending_chmod_save: None,
            status_banner: None,
            transfer_refreshes: HashMap::new(),
            typeahead: None,
            initial_local_connected: true,
            next_seq: 100,
            browse_reconnect: Default::default(),
            fs_dirs: fs_dirs.into_iter().map(|(key, rows)| (key, Arc::new(rows))).collect(),
            fs_contents,
        }
    }
}


#[cfg(test)]
fn entry_dir(
    name: &str,
    modified_ts: u64,
    modified: &str,
    mode: u16,
    owner: &str,
) -> SftpFileEntry {
    SftpFileEntry {
        name: name.to_string(),
        kind: SftpEntryKind::Directory,
        size: 4096,
        modified_ts,
        modified_label: modified.to_string(),
        mode,
        owner: owner.to_string(),
        group: "staff".to_string(),
        symlink_target: None,
        hidden: false,
        symlink_is_dir: false,
    }
}

#[cfg(test)]
fn entry_file(
    name: &str,
    size: u64,
    modified_ts: u64,
    modified: &str,
    mode: u16,
    owner: &str,
) -> SftpFileEntry {
    SftpFileEntry {
        name: name.to_string(),
        kind: SftpEntryKind::File,
        size,
        modified_ts,
        modified_label: modified.to_string(),
        mode,
        owner: owner.to_string(),
        group: "staff".to_string(),
        symlink_target: None,
        hidden: false,
        symlink_is_dir: false,
    }
}

#[cfg(test)]
fn entry_symlink(
    name: &str,
    target: &str,
    is_dir: bool,
    modified_ts: u64,
    modified: &str,
    owner: &str,
) -> SftpFileEntry {
    SftpFileEntry {
        name: name.to_string(),
        kind: SftpEntryKind::Symlink,
        size: target.len() as u64,
        modified_ts,
        modified_label: modified.to_string(),
        mode: 0o777,
        owner: owner.to_string(),
        group: "staff".to_string(),
        symlink_target: Some(target.to_string()),
        hidden: false,
        symlink_is_dir: is_dir,
    }
}

#[cfg(test)]
fn seed_sample_transfers() -> Vec<SftpTransferItem> {
    vec![
        SftpTransferItem {
            id: "tx-1".into(),
            file_name: "release-v2.4.2.tar.gz".into(),
            source_path: "/Users/ops/workspace/deploy/release-v2.4.2.tar.gz".into(),
            target_path: "/srv/netcatty/releases/release-v2.4.2.tar.gz".into(),
            source_label: "Local".into(),
            target_label: "prod-eu-01".into(),
            direction: SftpTransferDirection::Upload,
            status: SftpTransferStatus::Active,
            total_bytes: 86_400_000,
            transferred_bytes: 58_752_000,
            speed_bytes_per_sec: 18_432_000,
            details: Default::default(),
            error: None,
        },
        SftpTransferItem {
            id: "tx-2".into(),
            file_name: "prod-access.log".into(),
            source_path: "/srv/netcatty/logs/prod-access.log".into(),
            target_path: "/Users/ops/workspace/logs/prod-access.log".into(),
            source_label: "prod-eu-01".into(),
            target_label: "Local".into(),
            direction: SftpTransferDirection::Download,
            status: SftpTransferStatus::Paused,
            total_bytes: 14_280_000,
            transferred_bytes: 5_854_800,
            speed_bytes_per_sec: 0,
            details: Default::default(),
            error: None,
        },
        SftpTransferItem {
            id: "tx-3".into(),
            file_name: "nginx.conf".into(),
            source_path: "/Users/ops/workspace/configs/nginx.conf".into(),
            target_path: "/srv/netcatty/etc/nginx.conf".into(),
            source_label: "Local".into(),
            target_label: "prod-eu-01".into(),
            direction: SftpTransferDirection::Upload,
            status: SftpTransferStatus::Completed,
            total_bytes: 5_296,
            transferred_bytes: 5_296,
            speed_bytes_per_sec: 0,
            details: Default::default(),
            error: None,
        },
        SftpTransferItem {
            id: "tx-4".into(),
            file_name: "db-dump-2026.sql.zst".into(),
            source_path: "/srv/netcatty/releases/db-dump-2026.sql.zst".into(),
            target_path: "/Users/ops/workspace/db-dump-2026.sql.zst".into(),
            source_label: "prod-eu-01".into(),
            target_label: "Local".into(),
            direction: SftpTransferDirection::Download,
            status: SftpTransferStatus::Failed,
            total_bytes: 215_000_000,
            transferred_bytes: 0,
            speed_bytes_per_sec: 0,
            details: Default::default(),
            error: Some("Permission denied (SFTP status 3)".into()),
        },
    ]
}

#[cfg(test)]
fn seed_virtual_filesystems(
    dirs: &mut BTreeMap<(String, String), Vec<SftpFileEntry>>,
    contents: &mut BTreeMap<(String, String), String>,
) {
    // Local filesystem tree
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/".into()),
        vec![
            entry_dir("Users", 1_764_900_000, "2026-12-03 11:00", 0o755, "root"),
            entry_dir("tmp", 1_764_980_000, "2026-12-04 19:20", 0o777, "root"),
        ],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users".into()),
        vec![entry_dir(
            "ops",
            1_764_950_000,
            "2026-12-04 12:15",
            0o755,
            "ops",
        )],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users/ops".into()),
        vec![
            entry_dir("workspace", 1_765_000_200, "2026-12-05 09:40", 0o755, "ops"),
            entry_dir("Downloads", 1_764_995_000, "2026-12-05 08:15", 0o755, "ops"),
            entry_file(
                ".zshrc",
                2_410,
                1_764_880_000,
                "2026-12-02 21:05",
                0o644,
                "ops",
            ),
        ],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users/ops/workspace".into()),
        vec![
            entry_dir("configs", 1_765_000_120, "2026-12-05 09:32", 0o755, "ops"),
            entry_dir("deploy", 1_765_000_080, "2026-12-05 09:18", 0o755, "ops"),
            entry_dir("logs", 1_764_998_400, "2026-12-05 08:50", 0o755, "ops"),
            entry_dir(".git", 1_764_997_000, "2026-12-05 08:25", 0o755, "ops"),
            entry_symlink(
                "current",
                "/Users/ops/workspace/deploy",
                true,
                1_765_000_050,
                "2026-12-05 09:15",
                "ops",
            ),
            entry_file(
                "docker-compose.yml",
                3_842,
                1_765_000_180,
                "2026-12-05 09:38",
                0o644,
                "ops",
            ),
            entry_file(
                "README.md",
                4_610,
                1_764_994_000,
                "2026-12-05 07:45",
                0o644,
                "ops",
            ),
            entry_file(
                "部署说明.md",
                6_144,
                1_765_000_190,
                "2026-12-05 09:41",
                0o644,
                "ops",
            ),
            entry_file(
                "app-bundle.tar.gz",
                12_480_512,
                1_764_991_000,
                "2026-12-04 23:10",
                0o644,
                "ops",
            ),
            entry_file(
                "id_ed25519.pub",
                108,
                1_764_800_000,
                "2026-11-30 14:20",
                0o644,
                "ops",
            ),
            entry_file(".env", 612, 1_764_990_000, "2026-12-04 22:00", 0o600, "ops"),
        ],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users/ops/workspace/configs".into()),
        vec![
            entry_file(
                "nginx.conf",
                5_296,
                1_765_000_140,
                "2026-12-05 09:35",
                0o644,
                "ops",
            ),
            entry_file(
                "service.toml",
                2_104,
                1_765_000_100,
                "2026-12-05 09:20",
                0o644,
                "ops",
            ),
            entry_file(
                "routes.json",
                1_540,
                1_764_988_000,
                "2026-12-04 20:40",
                0o644,
                "ops",
            ),
        ],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users/ops/workspace/deploy".into()),
        vec![
            entry_file(
                "release-v2.4.2.tar.gz",
                86_400_000,
                1_765_000_070,
                "2026-12-05 09:16",
                0o644,
                "ops",
            ),
            entry_file(
                "rollout.sh",
                1_920,
                1_764_996_000,
                "2026-12-05 08:10",
                0o755,
                "ops",
            ),
        ],
    );
    dirs.insert(
        (LOCAL_FS_KEY.into(), "/Users/ops/workspace/logs".into()),
        vec![entry_file(
            "local-dev.log",
            48_120,
            1_764_998_300,
            "2026-12-05 08:48",
            0o644,
            "ops",
        )],
    );

    // Remote host 1: host-prod-eu-01 (/srv/netcatty)
    let prod = "host-prod-eu-01";
    dirs.insert(
        (prod.into(), "/".into()),
        vec![
            entry_dir("srv", 1_764_900_000, "2026-12-03 10:00", 0o755, "root"),
            entry_dir("etc", 1_764_910_000, "2026-12-03 14:00", 0o755, "root"),
            entry_dir("var", 1_764_920_000, "2026-12-04 06:00", 0o755, "root"),
        ],
    );
    dirs.insert(
        (prod.into(), "/srv".into()),
        vec![entry_dir(
            "netcatty",
            1_765_000_220,
            "2026-12-05 09:44",
            0o755,
            "ops",
        )],
    );
    dirs.insert(
        (prod.into(), "/srv/netcatty".into()),
        vec![
            entry_dir("etc", 1_765_000_100, "2026-12-05 09:20", 0o755, "ops"),
            entry_dir("logs", 1_765_000_210, "2026-12-05 09:43", 0o755, "ops"),
            entry_dir("releases", 1_764_999_000, "2026-12-05 09:05", 0o755, "ops"),
            entry_dir(".ssh", 1_764_850_000, "2026-12-01 16:40", 0o700, "ops"),
            entry_symlink(
                "active",
                "/srv/netcatty/releases",
                true,
                1_764_999_100,
                "2026-12-05 09:06",
                "ops",
            ),
            entry_file(
                "nginx.conf",
                4_820,
                1_764_970_000,
                "2026-12-04 18:10",
                0o644,
                "root",
            ),
            entry_file(
                "service.toml",
                1_940,
                1_764_940_000,
                "2026-12-03 22:15",
                0o640,
                "ops",
            ),
            entry_file(
                "healthcheck.sh",
                1_480,
                1_764_985_000,
                "2026-12-04 19:55",
                0o755,
                "ops",
            ),
            entry_file(
                "运维手册.txt",
                3_280,
                1_764_992_000,
                "2026-12-05 07:10",
                0o644,
                "ops",
            ),
            entry_file(
                "backup-2026-12.tar.gz",
                42_810_000,
                1_764_960_000,
                "2026-12-04 03:00",
                0o640,
                "ops",
            ),
            entry_file(
                ".env.production",
                842,
                1_764_950_000,
                "2026-12-04 01:30",
                0o600,
                "ops",
            ),
        ],
    );
    dirs.insert(
        (prod.into(), "/srv/netcatty/etc".into()),
        vec![
            entry_file(
                "nginx.conf",
                5_296,
                1_765_000_110,
                "2026-12-05 09:22",
                0o644,
                "root",
            ),
            entry_file(
                "tls-cert.pem",
                3_912,
                1_764_700_000,
                "2026-11-28 11:00",
                0o600,
                "root",
            ),
        ],
    );
    dirs.insert(
        (prod.into(), "/srv/netcatty/logs".into()),
        vec![
            entry_file(
                "prod-access.log",
                14_280_000,
                1_765_000_215,
                "2026-12-05 09:44",
                0o644,
                "ops",
            ),
            entry_file(
                "prod-error.log",
                182_400,
                1_765_000_195,
                "2026-12-05 09:40",
                0o644,
                "ops",
            ),
        ],
    );
    dirs.insert(
        (prod.into(), "/srv/netcatty/releases".into()),
        vec![
            entry_file(
                "release-v2.4.1.tar.gz",
                84_120_000,
                1_764_900_000,
                "2026-12-03 09:00",
                0o644,
                "ops",
            ),
            entry_file(
                "db-dump-2026.sql.zst",
                215_000_000,
                1_764_960_000,
                "2026-12-04 04:00",
                0o600,
                "postgres",
            ),
        ],
    );

    // Remote host 2: host-stg-api-01 (/opt/services)
    let stg = "host-stg-api-01";
    dirs.insert(
        (stg.into(), "/".into()),
        vec![entry_dir(
            "opt",
            1_764_900_000,
            "2026-12-03 10:00",
            0o755,
            "root",
        )],
    );
    dirs.insert(
        (stg.into(), "/opt".into()),
        vec![entry_dir(
            "services",
            1_764_999_000,
            "2026-12-05 09:00",
            0o755,
            "deploy",
        )],
    );
    dirs.insert(
        (stg.into(), "/opt/services".into()),
        vec![
            entry_file(
                "api-gateway.toml",
                2_480,
                1_764_999_200,
                "2026-12-05 09:12",
                0o644,
                "deploy",
            ),
            entry_file(
                "staging-smoke.sh",
                1_120,
                1_764_997_500,
                "2026-12-05 08:35",
                0o755,
                "deploy",
            ),
            entry_file(
                "metrics.json",
                8_420,
                1_764_998_900,
                "2026-12-05 09:01",
                0o644,
                "deploy",
            ),
        ],
    );

    // Seed realistic editable file contents
    contents.insert(
        (
            LOCAL_FS_KEY.into(),
            "/Users/ops/workspace/docker-compose.yml".into(),
        ),
        [
            "services:",
            "  gateway:",
            "    image: ghcr.io/netcatty/gateway:2.4.2",
            "    restart: unless-stopped",
            "    ports:",
            "      - \"8080:8080\"",
            "    environment:",
            "      RUST_LOG: info,netcatty=debug",
            "      TLS_MODE: strict",
            "    volumes:",
            "      - ./configs/nginx.conf:/etc/nginx/nginx.conf:ro",
            "  worker:",
            "    image: ghcr.io/netcatty/worker:2.4.2",
            "    depends_on:",
            "      - gateway",
        ]
        .join("\n"),
    );
    contents.insert(
        (
            LOCAL_FS_KEY.into(),
            "/Users/ops/workspace/部署说明.md".into(),
        ),
        [
            "# Netcatty 生产部署说明",
            "",
            "## 1. 发布前检查",
            "- 确认 `nginx.conf` 与 `service.toml` 已通过校验。",
            "- 确认 SFTP 传输队列无失败任务。",
            "",
            "## 2. 灰度上线步骤",
            "```bash",
            "./deploy/rollout.sh --env prod-eu-01 --version v2.4.2",
            "```",
            "",
            "## 3. 回滚命令",
            "将软链接 `active` 切回上一个稳定版本目录并重载服务。",
        ]
        .join("\n"),
    );
    contents.insert(
        (prod.into(), "/srv/netcatty/nginx.conf".into()),
        [
            "worker_processes auto;",
            "events {",
            "    worker_connections 4096;",
            "}",
            "",
            "http {",
            "    include       mime.types;",
            "    default_type  application/octet-stream;",
            "    sendfile      on;",
            "    keepalive_timeout 65;",
            "",
            "    upstream netcatty_api {",
            "        server 127.0.0.1:8080 max_fails=3 fail_timeout=15s;",
            "        keepalive 32;",
            "    }",
            "",
            "    server {",
            "        listen 443 ssl http2;",
            "        server_name edge-eu-01.internal;",
            "",
            "        location / {",
            "            proxy_pass http://netcatty_api;",
            "            proxy_set_header Host $host;",
            "            proxy_set_header X-Real-IP $remote_addr;",
            "        }",
            "    }",
            "}",
        ]
        .join("\n"),
    );
    contents.insert(
        (prod.into(), "/srv/netcatty/service.toml".into()),
        [
            "[server]",
            "bind = \"0.0.0.0:8080\"",
            "workers = 8",
            "graceful_shutdown_secs = 30",
            "",
            "[sftp]",
            "max_concurrent_transfers = 4",
            "chunk_size_kb = 256",
            "preserve_permissions = true",
            "",
            "[telemetry]",
            "prometheus_endpoint = \"127.0.0.1:9102\"",
        ]
        .join("\n"),
    );
    contents.insert(
        (prod.into(), "/srv/netcatty/healthcheck.sh".into()),
        [
            "#!/usr/bin/env bash",
            "set -euo pipefail",
            "",
            "ENDPOINT=\"${1:-http://127.0.0.1:8080/healthz}\"",
            "status=$(curl -fsS -o /dev/null -w '%{http_code}' \"$ENDPOINT\")",
            "if [ \"$status\" != \"200\" ]; then",
            "  echo \"healthcheck failed: HTTP $status\" >&2",
            "  exit 1",
            "fi",
            "echo \"ok ($status)\"",
        ]
        .join("\n"),
    );
    contents.insert(
        (prod.into(), "/srv/netcatty/运维手册.txt".into()),
        [
            "主机: prod-eu-01 (10.24.8.14)",
            "目录: /srv/netcatty",
            "日常巡检:",
            "1. 检查 logs/prod-error.log 是否有 5xx 异常",
            "2. 验证 healthcheck.sh 返回 ok (200)",
            "3. 定时归档 backup-2026-12.tar.gz 到对象存储",
        ]
        .join("\n"),
    );
}

#[cfg(test)]
fn seed_generic_remote_host(
    dirs: &mut BTreeMap<(String, String), Vec<SftpFileEntry>>,
    contents: &mut BTreeMap<(String, String), String>,
    fs_key: &str,
    home: &str,
    label: &str,
) {
    let normalized_home = absolute_sftp_path(home);
    dirs.insert(
        (fs_key.to_string(), "/".into()),
        vec![entry_dir(
            "home",
            1_764_950_000,
            "2026-12-04 10:00",
            0o755,
            "root",
        )],
    );
    dirs.insert(
        (fs_key.to_string(), normalized_home.clone()),
        vec![
            entry_dir("app", 1_765_000_000, "2026-12-05 09:00", 0o755, "ops"),
            entry_file(
                "motd.txt",
                256,
                1_765_000_010,
                "2026-12-05 09:05",
                0o644,
                "ops",
            ),
            entry_file(
                ".bashrc",
                1_280,
                1_764_920_000,
                "2026-12-03 18:00",
                0o644,
                "ops",
            ),
        ],
    );
    contents.insert(
        (
            fs_key.to_string(),
            join_posix_path(&normalized_home, "motd.txt"),
        ),
        format!("Welcome to {label} ({normalized_home})\nManaged by Netcatty SFTP.\n"),
    );
}


#[cfg(test)]
mod wave8b_tests {
    use super::entry_file;
    use super::super::{
        SftpAction, SftpModalState, SftpPaneSide, SftpPopover, SftpWorkspaceState,
        next_untitled_file_name, parse_chmod_octal,
    };

    #[test]
    fn untitled_file_suggestions_skip_case_variants_and_bound_numbered_names() {
        let existing = |name: &str| entry_file(name, 0, 0, "", 0o644, "fixture");
        assert_eq!(next_untitled_file_name(&[]), "untitled.txt");
        let mut entries = vec![existing("UNTITLED.TXT"), existing("Untitled (1).txt")];
        assert_eq!(next_untitled_file_name(&entries), "untitled (2).txt");
        entries.extend((2..1000).map(|index| existing(&format!("Untitled ({index}).TXT"))));
        let suggestion = next_untitled_file_name(&entries);
        let timestamp = suggestion.strip_prefix("untitled_").unwrap().strip_suffix(".txt").unwrap();
        assert!(timestamp.parse::<i64>().is_ok());
    }

    #[test]
    fn parse_chmod_octal_handles_3_and_4_digit_inputs() {
        assert_eq!(parse_chmod_octal("755"), Some(0o755));
        assert_eq!(parse_chmod_octal("0755"), Some(0o755));
        assert_eq!(parse_chmod_octal(" 0600 "), Some(0o600));
        assert_eq!(parse_chmod_octal("000"), Some(0o000));
        assert_eq!(parse_chmod_octal("7"), None);
        assert_eq!(parse_chmod_octal("75"), None);
        assert_eq!(parse_chmod_octal("888"), None);
        assert_eq!(parse_chmod_octal("1755"), None);
        assert_eq!(parse_chmod_octal("abc"), None);
    }

    #[test]
    fn chmod_octal_input_syncs_bidirectionally_with_rwx_bits() {
        let mut ws = SftpWorkspaceState::seeded_for_test();
        ws.apply(SftpAction::OpenChmodModal {
            side: SftpPaneSide::Right,
            name: "nginx.conf".into(),
        });
        assert_eq!(ws.chmod_octal_input, "0644");

        ws.apply(SftpAction::SetChmodOctalInput("0750".into()));
        assert_eq!(ws.chmod_octal_input, "0750");
        match &ws.active_modal {
            Some(SftpModalState::Chmod { mode, .. }) => assert_eq!(*mode, 0o750),
            other => panic!("expected chmod modal, got {other:?}"),
        }

        // Toggling Others-Read bit updates both mode and octal text live.
        ws.apply(SftpAction::ToggleChmodBit(0o004));
        assert_eq!(ws.chmod_octal_input, "0754");
        match &ws.active_modal {
            Some(SftpModalState::Chmod { mode, .. }) => assert_eq!(*mode, 0o754),
            other => panic!("expected chmod modal, got {other:?}"),
        }
    }

    #[test]
    fn host_picker_query_survives_close_and_is_scoped_to_pane_and_entry() {
        use super::super::HostPickerEntry::{EmptyPane, SwitchTab};
        use SftpPaneSide::{Left, Right};
        let mut ws = SftpWorkspaceState::default();
        let picker = SftpPopover::HostPicker(Left, EmptyPane);
        ws.apply(SftpAction::TogglePopover(picker.clone()));
        ws.apply(SftpAction::SetHostPickerQuery(Left, EmptyPane, "prod-eu".into()));
        ws.host_picker_selected_index.set(2);

        ws.apply(SftpAction::ClosePopover);
        assert!(ws.active_popover.is_none());
        ws.apply(SftpAction::TogglePopover(picker));
        assert_eq!(ws.host_picker_selected_index.get(), 0);
        assert_eq!(ws.host_picker_query(Left, EmptyPane), "prod-eu");
        assert_eq!(ws.host_picker_query(Right, EmptyPane), "");
        assert_eq!(ws.host_picker_query(Left, SwitchTab), "");
        ws.apply(SftpAction::SetHostPickerQuery(Right, EmptyPane, "stale".into()));
        assert_eq!(ws.host_picker_query(Right, EmptyPane), "");
    }

    #[test]
    fn add_tab_opens_an_empty_tab_whose_picker_fills_it_in_place() {
        use super::super::HostPickerEntry::SwitchTab;
        let mut ws = SftpWorkspaceState::default();
        ws.apply(SftpAction::OpenLocalTab(SftpPaneSide::Left));
        let before = ws.pane(SftpPaneSide::Left).tabs.len();
        ws.apply(SftpAction::AddEmptyTab(SftpPaneSide::Left));
        let pane = ws.pane(SftpPaneSide::Left);
        assert_eq!(pane.tabs.len(), before + 1);
        let new_id = pane.active_tab_id.clone();
        assert!(pane.tabs.iter().any(|t| t.id == new_id && t.is_disconnected_placeholder()));
        assert_eq!(
            ws.active_popover,
            Some(SftpPopover::HostPicker(SftpPaneSide::Left, SwitchTab))
        );
        ws.apply(SftpAction::ClosePopover);
        assert_eq!(ws.pane(SftpPaneSide::Left).tabs.len(), before + 1);
        ws.apply(SftpAction::AddEmptyTab(SftpPaneSide::Left));
        ws.apply(SftpAction::SwitchTabTarget {
            side: SftpPaneSide::Left,
            tab_id: ws.pane(SftpPaneSide::Left).active_tab_id.clone(),
            target: super::super::SftpSwitchTarget::Local,
        });
        let pane = ws.pane(SftpPaneSide::Left);
        assert_eq!(pane.tabs.len(), before + 2);
        assert_eq!(pane.active_tab().map(|t| t.label.as_str()), Some("Local"));
        assert!(ws.active_popover.is_none());
    }

    #[test]
    fn visible_tree_rows_emits_inline_loading_and_error_rows_at_child_depth() {
        use super::entry_dir;
        use super::super::{SftpViewMode, SftpVisibleRow};
        let mut ws = SftpWorkspaceState::seeded_for_test();
        ws.set_directory_entries(
            super::super::LOCAL_FS_KEY,
            "/Users/ops/workspace",
            vec![
                entry_dir("loading-dir", 0, "--", 0o755, "ops"),
                entry_dir("error-dir", 0, "--", 0o755, "ops"),
            ],
        );
        if let Some(tab) = ws.left.active_tab_mut() {
            tab.view_mode = SftpViewMode::Tree;
            tab.expanded_tree_paths.insert("/Users/ops/workspace/loading-dir".into());
            tab.loading_tree_paths.insert("/Users/ops/workspace/loading-dir".into());
            tab.expanded_tree_paths.insert("/Users/ops/workspace/error-dir".into());
            tab.error_tree_paths.insert("/Users/ops/workspace/error-dir".into());
        }
        let rows = ws.visible_tree_rows(ws.left.active_tab().unwrap());
        assert!(rows.contains(&SftpVisibleRow::TreeLoading {
            parent_path: "/Users/ops/workspace/loading-dir".into(),
            depth: 1,
        }));
        assert!(rows.contains(&SftpVisibleRow::TreeError {
            parent_path: "/Users/ops/workspace/error-dir".into(),
            depth: 1,
        }));
    }

    #[test]
    fn kind_sorting_uses_lowercase_extensions_and_respects_directories_first() {
        use super::entry_dir;
        use super::super::{SftpSortField, SftpSortOrder, sort_entries};
        let mut items = vec![
            entry_file("BUILD", 0, 100, "--", 0o644, "ops"),
            entry_dir("src", 100, "--", 0o755, "ops"),
            entry_file("archive.zip", 0, 100, "--", 0o644, "ops"),
        ];

        sort_entries(&mut items, SftpSortField::Kind, SftpSortOrder::Asc, true);
        assert_eq!(
            items.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["src", "BUILD", "archive.zip"]
        );

        sort_entries(&mut items, SftpSortField::Kind, SftpSortOrder::Desc, true);
        assert_eq!(
            items.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["src", "archive.zip", "BUILD"]
        );

        sort_entries(&mut items, SftpSortField::Kind, SftpSortOrder::Asc, false);
        assert_eq!(
            items.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["BUILD", "src", "archive.zip"]
        );
    }

    #[test]
    fn toggle_column_visibility_keeps_name_visible_and_toggles_others() {
        use super::super::super::column_layout::SftpColumnKey;
        let mut ws = SftpWorkspaceState::default();
        ws.apply(SftpAction::ToggleColumnVisibility(SftpColumnKey::Name));
        assert!(ws.column_visibility.name);
        ws.apply(SftpAction::ToggleColumnVisibility(SftpColumnKey::Modified));
        assert!(!ws.column_visibility.modified);
        ws.apply(SftpAction::ToggleColumnVisibility(SftpColumnKey::Owner));
        assert!(!ws.column_visibility.owner);
    }

    #[test]
    fn select_dual_pane_host_prefers_dead_matching_tab_over_earlier_idle_and_splits_on_port_change() {
        use super::super::{ConnectionStatus, make_tab};
        use crate::model::{HostEntry, HostProtocol};
        let mut ws = SftpWorkspaceState::default();
        let host = HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: 0,
            notes: None,
            avatar: None,
            id: "host-1".into(),
            label: "Prod".into(),
            hostname: "10.0.0.1".into(),
            username: "ops".into(),
            port: 2222,
            distro: String::new(),
            protocol: HostProtocol::Ssh,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: 0,
        };
        let idle = make_tab("right-idle", "New Tab", false, None, "", "/", false);
        let mut dead = make_tab("right-dead", "Prod", false, Some("host-1".into()), "host:host-1#old", "/", false);
        dead.connection_status = ConnectionStatus::Failed;
        ws.right.tabs = vec![idle, dead];
        ws.right.active_tab_id = "right-idle".into();

        assert!(ws.select_dual_pane_host(&host, "host:host-1#new"));
        assert_eq!(ws.right.active_tab_id, "right-dead");
        assert_eq!(ws.right.tabs.len(), 2);

        // Once all tabs are live at old endpoints, changing port opens a new tab instead of reusing stale live tab.
        ws.right.tabs[0].connection_status = ConnectionStatus::Connected;
        ws.right.tabs[0].fs_key = "host:other#live".into();
        ws.right.tabs[0].host_id = Some("other".into());
        ws.right.tabs[1].connection_status = ConnectionStatus::Connected;
        ws.right.tabs[1].fs_key = "host:host-1#old-live".into();
        assert!(ws.select_dual_pane_host(&host, "host:host-1#port-2222"));
        assert_eq!(ws.right.tabs.len(), 3);
        assert_ne!(ws.right.active_tab_id, "right-dead");
        assert_eq!(
            ws.right.active_tab().unwrap().fs_key,
            "host:host-1#port-2222"
        );
    }
}

#[cfg(test)]
mod listing_settle_tests {
    use super::*;
    use super::super::*;

    #[test]
    fn sidebar_delete_keeps_failed_and_unrelated_targets() {
        let mut ws = SftpWorkspaceState::default();
        let mut tab = make_tab("s", "Sidebar", true, None, "fixture", "/lab", false);
        tab.selected_names = ["apple", "applebox", "berry"].map(String::from).into();
        tab.last_selected_name = Some("apple".into());
        tab.keyboard_focus = tab.last_selected_name.clone();
        let paths = ["/lab/apple".into(), "/lab/berry".into()];
        tab.reconcile_deleted(&paths, &paths);
        assert_eq!(tab.last_selected_name.as_deref(), Some("apple"));
        assert_eq!(tab.selected_names.len(), 3);
        tab.reconcile_deleted(&paths, &paths[1..]);
        assert_eq!(tab.last_selected_name.as_deref(), Some("applebox"));
        assert!(tab.keyboard_focus.is_none());
        ws.sidebar.tabs = vec![tab];
        // A replacement at the deleted path must not inherit the old selection.
        ws.set_directory_entries("fixture", "/lab", ["apple", "applebox", "berry"]
            .map(|name| entry_file(name, 1, 0, "--", 0o644, "fixture")).to_vec());
        assert_eq!(ws.selected_paths(SftpPaneSide::Sidebar), ["/lab/applebox", "/lab/berry"]);
        let tab = ws.sidebar.active_tab_mut().unwrap();
        tab.reconcile_deleted(&["/lab/applebox".into(), "/lab/berry".into()], &[]);
        assert!(tab.last_selected_name.is_none() && tab.selected_names.is_empty());
    }

    #[test]
    fn sidebar_tree_delete_prunes_descendants_only() {
        let mut tab = make_tab("s", "Sidebar", true, None, "fixture", "/lab", false);
        tab.view_mode = SftpViewMode::Tree;
        tab.selected_tree_paths = ["/lab/a/x", "/lab/ab/x"].map(String::from).into();
        tab.last_selected_tree_path = Some("/lab/a/x".into());
        tab.keyboard_focus = tab.last_selected_tree_path.clone();
        tab.reconcile_deleted(&["/lab/a".into()], &[]);
        assert_eq!(tab.selected_tree_paths.len(), 1);
        assert_eq!(tab.last_selected_tree_path.as_deref(), Some("/lab/ab/x"));
        assert!(tab.keyboard_focus.is_none());
    }

    #[test]
    fn sidebar_filter_tracks_replaced_listing() {
        let count = |ws: &SftpWorkspaceState| {
            let tab = ws.sidebar.active_tab().unwrap();
            ws.filtered_entries(tab, &tab.current_path).count()
        };
        let mut ws = SftpWorkspaceState::default();
        let tab = make_tab("s", "Sidebar", true, None, "fixture", "/lab", false);
        ws.sidebar.tabs = vec![tab];
        let file = |name| entry_file(name, 1, 0, "--", 0o644, "fixture");
        ws.set_directory_entries("fixture", "/lab", vec![file("a")]);
        assert_eq!(count(&ws), 1);
        ws.set_directory_entries("fixture", "/lab", vec![file(".."), file("a"), file("a.tar.gz"), file(".hidden")]);
        assert_eq!(count(&ws), 2);
        ws.sidebar.active_tab_mut().unwrap().filter_query = "TAR".into();
        assert_eq!(count(&ws), 1);
        ws.set_directory_entries("fixture", "/lab", vec![file("a")]);
        assert_eq!(count(&ws), 0);
    }

    #[test]
    fn home_alias_listing_stays_wanted_after_connect_resolved_the_path() {
        let mut tab = make_tab("t", "Remote", false, None, "host:x", "/root", false);
        assert!(tab.listing_still_wanted("~"));
        assert!(tab.listing_still_wanted(""));
        assert!(tab.listing_still_wanted("/root"));
        tab.current_path = "/root/projects".into();
        assert!(!tab.listing_still_wanted("/root"));
    }
}

#[path = "windows_path_tests.rs"]
mod windows_path_tests;

#[path = "listing_order_tests.rs"]
mod listing_order_tests;

#[test]
fn browsing_bounds_directory_history_without_losing_visible_or_pending_paths() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let tab = ws.left.active_tab_mut().unwrap();
    let key = tab.fs_key.clone();
    let path = tab.current_path.clone();
    let child = join_posix_path(&path, "open");
    tab.expanded_tree_paths.insert(child.clone());
    let row = entry_dir("visible", 0, "--", 0o755, "ops");
    ws.set_directory_entries(&key, &path, vec![row.clone()]);
    ws.set_directory_entries(&key, &child, vec![row.clone()]);
    ws.left.active_tab_mut().unwrap().navigate_to("/waiting");
    for i in 0..250 {
        ws.set_directory_entries(&key, &format!("/folder-{i}"), vec![row.clone()]);
    }
    assert!(ws.fs_dirs.len() < 100, "{} retained directories", ws.fs_dirs.len());
    assert_eq!(ws.raw_entries(&key, &path), &[row.clone()]);
    assert_eq!(ws.raw_entries(&key, "/folder-249"), &[row.clone()]);
    assert!(ws.raw_entries(&key, "/folder-0").is_empty());
    ws.set_directory_entries(&key, "/large", vec![row.clone(); 20_000]);
    assert_eq!(ws.raw_entries(&key, "/large").len(), 20_000);
    ws.set_directory_entries(&key, "/next", vec![row.clone()]);
    assert!(ws.raw_entries(&key, "/large").is_empty());
    assert_eq!(ws.raw_entries(&key, &path), &[row]);
}

#[test]
fn browsing_bounds_directory_history_on_collapse_and_close() {
    let mut ws = SftpWorkspaceState::seeded_for_test();
    let side = SftpPaneSide::Left;
    let tab = ws.left.active_tab_mut().unwrap();
    let tab_id = tab.id.clone();
    let key = tab.fs_key.clone();
    let path = tab.current_path.clone();
    let child = join_posix_path(&path, "open");
    tab.expanded_tree_paths.insert(child.clone());
    let row = entry_dir("open", 0, "--", 0o755, "ops");
    ws.set_directory_entries(&key, &child, vec![row.clone(); 15_000]);
    ws.set_directory_entries(&key, &path, vec![row; 15_000]);
    assert_eq!(ws.raw_entries(&key, &child).len(), 15_000);
    ws.apply(SftpAction::ToggleTreeDir { side, dir_path: child.clone() });
    assert!(ws.raw_entries(&key, &child).is_empty());
    assert_eq!(ws.raw_entries(&key, &path).len(), 15_000);
    ws.apply(SftpAction::CloseTab { side, tab_id });
    assert!(ws.raw_entries(&key, &path).is_empty());
}

#[test]
fn toolbar_display_path_holds_previous_confirmed_path_during_same_connection_loading_sftp_235() {
    assert_eq!(
        next_sftp_toolbar_display_path("/srv/old", Some("conn-1"), Some("conn-1"), "/srv/new", true),
        "/srv/old"
    );
    assert_eq!(
        next_sftp_toolbar_display_path("/srv/old", Some("conn-1"), Some("conn-2"), "/srv/new", true),
        "/srv/new"
    );
    assert_eq!(
        next_sftp_toolbar_display_path("/srv/old", Some("conn-1"), Some("conn-1"), "/srv/new", false),
        "/srv/new"
    );

    let mut ws = SftpWorkspaceState::seeded_for_test();
    let tab = ws.right.active_tab_mut().unwrap();
    tab.current_path = "/srv/old".into();
    tab.loading = false;
    tab.listing_request = None;
    assert_eq!(tab.toolbar_display_path(), "/srv/old");

    // Navigate to a new directory on the same connection while loading (even without listing_request):
    ws.apply(SftpAction::NavigateTo {
        side: SftpPaneSide::Right,
        path: "/srv/new".into(),
    });
    let tab = ws.right.active_tab_mut().unwrap();
    tab.loading = true;
    assert_eq!(tab.current_path, "/srv/new");
    assert_eq!(
        tab.toolbar_display_path(),
        "/srv/old",
        "must hold previous confirmed path while same-connection reload is loading (sftp-235)"
    );

    tab.loading = false;
    tab.confirm_directory();
    assert_eq!(tab.toolbar_display_path(), "/srv/new");
}

