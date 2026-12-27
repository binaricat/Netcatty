//! Pure domain models, vault persistence codecs, AES-256-GCM / PBKDF2-SHA256
//! sync crypto, workspace/side-panel tree operations, TOTP, and vault importers.
//!
//! Zero GPUI or Tokio runtime dependencies.

pub mod ai_context_window;
pub mod session_exit;
pub mod session_log;
pub mod terminal_archives;
pub mod terminal_encoding;
pub mod terminal_images;
pub mod plugin_theme;
pub mod plugin_semantic;
pub mod pane_magnification;
pub mod pinyin;
pub mod completion_history;
pub mod locale;
pub mod appearance;
pub mod credentials;
pub mod browser_bookmarks;
pub mod convergent_sync;
pub mod crypto;
pub mod error;
pub mod host_search;
pub mod host_tree;
pub mod vault_search;
pub mod collation;
pub mod importers;
pub mod models;
pub mod plugin_sync;
pub mod plugin_sync_sidecar;
pub mod plugin_connection;
pub mod plugin_shortcut;
pub mod deep_link;
pub mod launch_args;
pub mod protocol;
pub mod remote_desktop;
pub mod side_panel;
pub mod snippets;
pub mod snippet_parameters;
pub mod snippet_targets;
pub mod host_connect_scripts;
pub mod script_completion;
pub mod script_form;
pub mod script_permission;
pub mod sdk_session_identity;
pub mod catty_vault_tools;
pub mod chat_text_file;
pub mod agent_activity;
pub mod agent_icon;
pub mod profile_directory;
pub mod storage;
pub mod sync;
pub mod totp;
pub mod ssh_auth;
pub mod ssh_login;
pub mod workspace;
pub mod closed_tab_history;

pub use crypto::{
    AppLockVerifier, CryptoService, DerivedMasterKey, EncryptMeta, WebCryptoCompatibleCrypto,
};
pub use error::DomainError;
pub use models::*;
pub use storage::{
    import_official_netcatty_backup, FileVaultStore, KeyringSecretStore, MemorySecretStore,
    SecretStore, VaultStore,
};

/// Workspace crate version marker.
pub const CRATE_NAME: &str = "netcatty-domain";

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    use super::*;
    use crate::host_tree::{
        classify_distro_id, filter_and_sort_hosts, normalize_distro_id, rename_group_path,
        resolve_effective_host, DeviceClass, HostGroupTree, VaultSortMode,
    };
    use crate::importers::{
        detach_managed_source, CsvImporter, FinalShellImporter, MobaXtermImporter,
        NetcattyJsonImporter, OpenSshConfigImporter, PuttyRegImporter, RdpFileImporter,
        SecureCrtImporter, VaultImporter,
    };
    use crate::protocol::{connection_address, parse_quick_connect, preferred_transport};
    use crate::side_panel::{
        close_side_panel_pane, collect_side_panel_panes, create_side_panel_layout,
        split_side_panel_pane, BuiltinSidePanelTool, SidePanelTool, MAX_SIDE_PANEL_PANES,
    };
    use crate::snippets::{expand_snippet, extract_variables};
    use crate::sync::{
        apply_remote_with_checkpoint, canonical_payload_hash, create_recovery_checkpoint,
        detect_suspicious_shrink, next_revision_if_changed, restore_recovery_checkpoint,
        should_apply_mutation, three_way_merge, MutationOrigin, ShrinkReason, TombstoneMap,
    };
    use crate::totp::{TotpAutoSubmitDecision, TotpEngine};
    use crate::workspace::{
        collect_session_ids, insert_pane_into_workspace, move_pane_in_workspace,
        prune_workspace_node, SplitDirection, SplitHint, SplitPosition, Workspace, WorkspaceNode,
    };

    fn sample_host(id: &str, label: &str, hostname: &str) -> Host {
        Host {
            id: id.into(),
            label: label.into(),
            hostname: hostname.into(),
            port: Some(22),
            username: "root".into(),
            ..Host::default()
        }
    }

    #[test]
    fn host_camel_case_wire_and_extras_passthrough_roundtrip() {
        let json = r#"{
            "id": "h-1",
            "label": "Prod API",
            "hostname": "10.0.0.10",
            "port": 2222,
            "username": "deploy",
            "tags": ["prod", "api"],
            "os": "linux",
            "protocol": "ssh",
            "iconMode": "custom",
            "iconId": "server-cog",
            "iconColorMode": "manual",
            "iconColor": "cyan",
            "futureDesktopField": {"nested": 42}
        }"#;
        let host: Host = serde_json::from_str(json).expect("deserialize host");
        assert_eq!(host.icon_id, Some(HostIconId::ServerCog));
        assert_eq!(host.icon_color, Some(HostIconColorId::Cyan));
        assert_eq!(host.extras["futureDesktopField"]["nested"], 42);

        let reencoded = serde_json::to_string(&host).expect("re-serialize host");
        let reparsed: Host = serde_json::from_str(&reencoded).expect("roundtrip");
        assert_eq!(host, reparsed);
        assert_eq!(HostIconId::ALL.len(), 20);
        assert_eq!(HostIconColorId::ALL.len(), 16);
    }

    #[test]
    fn regression_10_host_sanitize_clears_identity_and_enforces_mosh_et_mutual_exclusion() {
        let mut host = sample_host("h-1", "Edge", "edge.internal");
        host.identity_id = Some("ident-stale".into());
        host.set_explicit_password(Some("s3cr3t".into()));
        assert_eq!(host.identity_id, None);
        assert_eq!(host.auth_policy_version, Some(1));

        // Mosh & ET mutual exclusion
        host.mosh_enabled = Some(true);
        host.et_enabled = Some(true);
        let cleaned = sanitize_host(host);
        assert_eq!(cleaned.et_enabled, Some(true));
        assert_eq!(cleaned.mosh_enabled, Some(false));

        let mut toggle = sample_host("h-2", "Toggle", "t.local");
        toggle.set_mosh_enabled(true);
        assert_eq!(toggle.et_enabled, Some(false));
        toggle.set_et_enabled(true);
        assert_eq!(toggle.mosh_enabled, Some(false));
    }

    #[test]
    fn regression_10_three_state_group_inheritance_respects_direct_proxy() {
        let group_cfgs = vec![
            GroupConfig {
                path: "Prod".into(),
                username: Some("ops".into()),
                proxy_profile_id: Some("corp-socks5".into()),
                ..GroupConfig::default()
            },
            GroupConfig {
                path: "Prod/EU".into(),
                port: Some(2200),
                ..GroupConfig::default()
            },
        ];

        // 1) Host inherits from group chain
        let mut h_inherit = sample_host("h-1", "Web", "10.1.0.5");
        h_inherit.username = String::new();
        h_inherit.port = None;
        h_inherit.group = Some("Prod/EU".into());
        let eff = resolve_effective_host(&h_inherit, &group_cfgs, Some("global-proxy"));
        assert_eq!(eff.host.username, "ops");
        assert_eq!(eff.host.port, Some(2200));
        assert_eq!(
            eff.effective_proxy,
            Some(ProxySelection::Profile("corp-socks5".into()))
        );

        // 2) Host explicitly selects Direct -> bypasses BOTH group and global proxy!
        let mut h_direct = h_inherit.clone();
        h_direct.set_proxy_override(FieldOverride::Direct);
        let eff_direct = resolve_effective_host(&h_direct, &group_cfgs, Some("global-proxy"));
        assert_eq!(eff_direct.effective_proxy, None);
    }

    #[test]
    fn regression_11_auto_close_on_exit_defaults_false_and_reconciles_legacy_snapshots() {
        let defaults = AppSettings::default();
        assert!(!defaults.terminal_settings.auto_close_on_exit);
        assert!(defaults.auto_close_on_exit_default_migrated);

        // Legacy payload: autoCloseOnExit = true without migration flag -> rewritten to false
        let legacy_json = r#"{
            "terminalSettings": { "autoCloseOnExit": true },
            "autoCloseOnExitDefaultMigrated": false
        }"#;
        let mut legacy: AppSettings = serde_json::from_str(legacy_json).unwrap();
        reconcile_inbound_auto_close_on_exit(&mut legacy);
        assert!(!legacy.terminal_settings.auto_close_on_exit);
        assert!(legacy.auto_close_on_exit_default_migrated);

        // Migrated explicit opt-in -> preserved as true
        let migrated_json = r#"{
            "terminalSettings": { "autoCloseOnExit": true },
            "autoCloseOnExitDefaultMigrated": true
        }"#;
        let mut migrated: AppSettings = serde_json::from_str(migrated_json).unwrap();
        reconcile_inbound_auto_close_on_exit(&mut migrated);
        assert!(migrated.terminal_settings.auto_close_on_exit);
    }

    #[test]
    fn distro_normalization_and_host_group_tree() {
        assert_eq!(normalize_distro_id(Some("Alibaba Cloud Linux 3")), "alinux");
        assert_eq!(normalize_distro_id(Some("OpenSSH_for_Windows_9.5")), "windows");
        assert_eq!(normalize_distro_id(Some("Huawei")), "huawei");
        assert_eq!(classify_distro_id(Some("huawei")), DeviceClass::NetworkDevice);
        assert_eq!(classify_distro_id(Some("ubuntu")), DeviceClass::LinuxLike);

        let mut hosts = vec![
            Host {
                group: Some("Prod/US".into()),
                tags: vec!["web".into()],
                ..sample_host("h1", "Alpha", "10.0.0.1")
            },
            Host {
                group: Some("Prod/EU".into()),
                pinned: Some(true),
                ..sample_host("h2", "Beta", "10.0.0.2")
            },
            sample_host("h3", "Ungrouped", "10.0.0.3"),
        ];
        let mut custom_groups = vec!["Prod/APAC".into()];
        let mut group_configs = vec![GroupConfig {
            path: "Prod/US".into(),
            ..GroupConfig::default()
        }];

        let tree = HostGroupTree::build(&hosts, &custom_groups, &group_configs);
        assert_eq!(tree.root_children["Prod"].total_host_count, 2);
        assert_eq!(tree.ungrouped_host_ids, vec!["h3"]);

        rename_group_path(
            &mut hosts,
            &mut custom_groups,
            &mut group_configs,
            "Prod",
            "Cloud",
        );
        assert_eq!(hosts[0].group.as_deref(), Some("Cloud/US"));
        assert_eq!(custom_groups, vec!["Cloud/APAC"]);
        assert_eq!(group_configs[0].path, "Cloud/US");

        let filtered = filter_and_sort_hosts(&hosts, "proto:ssh", &[], VaultSortMode::NameAsc);
        assert_eq!(filtered[0].id, "h2"); // pinned floats first
        hosts[1].tags = vec!["Ops".into()];
        let selected = vec!["web".into(), "Ops".into()];
        let hits = filter_and_sort_hosts(&hosts, "", &selected, VaultSortMode::NameAsc);
        assert_eq!(hits.iter().map(|host| host.id.as_str()).collect::<Vec<_>>(), ["h2", "h1"]);
        assert!(filter_and_sort_hosts(&hosts, "", &["ops".into()], VaultSortMode::NameAsc).is_empty());
    }

    #[test]
    fn protocol_precedence_and_quick_connect_parsing() {
        let mut h = sample_host("h1", "Multi", "box.example.com");
        assert_eq!(
            preferred_transport(&h),
            HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)
        );
        h.mosh_enabled = Some(true);
        assert_eq!(
            preferred_transport(&h),
            HostProtocol::BuiltIn(BuiltInHostProtocol::Mosh)
        );
        h.et_enabled = Some(true);
        assert_eq!(
            preferred_transport(&h),
            HostProtocol::BuiltIn(BuiltInHostProtocol::Et)
        );
        h.telnet_enabled = Some(true);
        assert_eq!(
            preferred_transport(&h),
            HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet)
        );

        let ssh_q = parse_quick_connect("deploy@[2001:db8::1]:2222").unwrap();
        assert_eq!(ssh_q.protocol, BuiltInHostProtocol::Ssh);
        assert_eq!(ssh_q.username.as_deref(), Some("deploy"));
        assert_eq!(ssh_q.hostname, "2001:db8::1");
        assert_eq!(ssh_q.port, 2222);

        let rdp_q = parse_quick_connect("rdp://admin@192.168.1.50").unwrap();
        assert_eq!(rdp_q.protocol, BuiltInHostProtocol::Rdp);
        assert_eq!(rdp_q.port, 3389);

        let jms_q = parse_quick_connect("jms://eyJ0b2tlbiI6Inh5eiJ9").unwrap();
        assert_eq!(jms_q.protocol, BuiltInHostProtocol::Ssh);
        assert!(jms_q.raw_uri.is_some());

        let mut v6 = sample_host("v6", "v6", "2001:db8::1");
        v6.port = Some(2222);
        assert_eq!(connection_address(&v6), "root@[2001:db8::1]:2222");
    }

    #[test]
    fn workspace_and_side_panel_tree_operations() {
        let root = WorkspaceNode::Pane {
            id: "p1".into(),
            session_id: "s1".into(),
        };
        let split = insert_pane_into_workspace(
            &root,
            "s2".into(),
            &SplitHint {
                direction: SplitDirection::Vertical,
                position: SplitPosition::Right,
                target_session_id: Some("s1".into()),
            },
        );
        let split3 = insert_pane_into_workspace(
            &split,
            "s3".into(),
            &SplitHint {
                direction: SplitDirection::Horizontal,
                position: SplitPosition::Bottom,
                target_session_id: Some("s2".into()),
            },
        );
        assert_eq!(collect_session_ids(&split3), vec!["s1", "s2", "s3"]);

        let moved = move_pane_in_workspace(
            &split3,
            "s3",
            &SplitHint {
                direction: SplitDirection::Vertical,
                position: SplitPosition::Left,
                target_session_id: Some("s1".into()),
            },
        );
        assert_eq!(collect_session_ids(&moved), vec!["s3", "s1", "s2"]);

        let pruned = prune_workspace_node(&moved, "s3").unwrap();
        assert_eq!(collect_session_ids(&pruned), vec!["s1", "s2"]);

        let mut ws = Workspace {
            id: "ws1".into(),
            title: "Main".into(),
            root: pruned,
            view_mode: workspace::WorkspaceViewMode::Split,
            focused_session_id: Some("s1".into()),
            magnified_session_id: None,
            focus_session_order: vec![],
            snippet_id: None,
            auto_title: Some(true),
            generated_title: None,
            anchor_chat_id: None,
        };
        ws.toggle_magnify("s2");
        assert_eq!(ws.magnified_session_id.as_deref(), Some("s2"));
        ws.toggle_magnify("s2");
        assert_eq!(ws.magnified_session_id, None);

        // Side panel: up to MAX_SIDE_PANEL_PANES (8), unique tools, close collapse
        let mut sp = create_side_panel_layout(
            SidePanelTool::Builtin(BuiltinSidePanelTool::Sftp),
            "sp-0".into(),
        );
        let extra_tools = [
            BuiltinSidePanelTool::Ai,
            BuiltinSidePanelTool::System,
            BuiltinSidePanelTool::Scripts,
            BuiltinSidePanelTool::History,
            BuiltinSidePanelTool::Theme,
            BuiltinSidePanelTool::Browser,
            BuiltinSidePanelTool::Notes,
        ];
        for (i, tool) in extra_tools.iter().enumerate() {
            sp = split_side_panel_pane(
                &sp,
                &sp.focused_pane_id.clone(),
                SidePanelTool::Builtin(*tool),
                SplitDirection::Horizontal,
                format!("sp-{}", i + 1),
                format!("split-{}", i + 1),
                400.0,
            );
        }
        assert_eq!(collect_side_panel_panes(&sp.root).len(), MAX_SIDE_PANEL_PANES);
        // 9th pane blocked by MAX_SIDE_PANEL_PANES
        let sp_blocked = split_side_panel_pane(
            &sp,
            "sp-0",
            SidePanelTool::PluginView("plugin-view:extra".into()),
            SplitDirection::Horizontal,
            "sp-8".into(),
            "split-8".into(),
            400.0,
        );
        assert_eq!(collect_side_panel_panes(&sp_blocked.root).len(), MAX_SIDE_PANEL_PANES);

        let sp_closed = close_side_panel_pane(&sp, "sp-7").unwrap();
        assert_eq!(collect_side_panel_panes(&sp_closed.root).len(), 7);
    }

    #[test]
    fn webcrypto_aes_256_gcm_pbkdf2_sha256_interop_vector() {
        // Known vector cross-verifiable with Node.js/WebCrypto `crypto.subtle`:
        // password = "netcatty-master-password", salt = [0x01; 32], iterations = 1000 (fast test),
        // iv = [0x02; 12], plaintext = b"{\"hosts\":[]}".
        let crypto = WebCryptoCompatibleCrypto;
        let salt = [0x01u8; 32];
        let iv = [0x02u8; 12];
        let key = crypto
            .derive_key("netcatty-master-password", &salt, 1_000)
            .unwrap();
        let verify_hash = crypto.verification_hash(&key);
        // Exact byte-for-byte match against Electron / Node.js `crypto.subtle` WebCrypto output:
        assert_eq!(
            verify_hash,
            "C3T8pz9J4WaF8g+68KR35HUcOsJh0C9kZ67NgKf1kaU="
        );
        assert!(crypto.verify_password(
            "netcatty-master-password",
            &BASE64.encode(salt),
            1_000,
            &verify_hash
        ));
        assert!(!crypto.verify_password(
            "wrong-password",
            &BASE64.encode(salt),
            1_000,
            &verify_hash
        ));

        let ct =
            WebCryptoCompatibleCrypto::encrypt_raw_with_iv(b"{\"hosts\":[]}", &key.raw_key, &iv)
                .unwrap();
        // Ciphertext length == plaintext (12) + GCM tag (16) = 28 bytes (WebCrypto layout).
        assert_eq!(ct.len(), 28);
        assert_eq!(
            BASE64.encode(&ct),
            "nCH10UGtJ0K/bKC+ES+3NxrLo6HYmkV6u1N0tA=="
        );
        let pt = WebCryptoCompatibleCrypto::decrypt_raw(&ct, &key.raw_key, &iv).unwrap();
        assert_eq!(pt, b"{\"hosts\":[]}");

        // Full SyncPayload -> SyncedFile -> decrypt round-trip
        let payload = SyncPayload {
            hosts: vec![sample_host("h1", "Web", "10.0.0.1")],
            synced_at: 1_700_000_000_000,
            ..SyncPayload::default()
        };
        let synced = crypto
            .encrypt_sync_payload(
                &payload,
                &key,
                EncryptMeta {
                    version: 3,
                    updated_at: 1_700_000_000_000,
                    device_id: "dev-1".into(),
                    device_name: Some("Mac".into()),
                    app_version: "0.1.0".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap();
        assert_eq!(synced.meta.algorithm, "AES-256-GCM");
        assert_eq!(synced.meta.kdf, "PBKDF2");

        let decrypted = crypto
            .decrypt_sync_payload(&synced, "netcatty-master-password")
            .unwrap();
        assert_eq!(decrypted.hosts.len(), 1);
        assert_eq!(decrypted.hosts[0].hostname, "10.0.0.1");
        assert!(crypto.decrypt_sync_payload(&synced, "bad-pwd").is_err());
    }

    #[test]
    fn totp_rfc6238_vector_rollover_and_prompt_safety() {
        // RFC 6238 SHA1 test secret ("12345678901234567890" -> GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ)
        let uri = "otpauth://totp/Netcatty:alice@example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&algorithm=SHA1&digits=8&period=30&issuer=Netcatty";
        let parsed = TotpEngine::parse_input(uri).unwrap();
        assert_eq!(parsed.issuer, "Netcatty");
        assert_eq!(parsed.label, "alice@example.com");
        // RFC 6238 T=59s -> "94287082"
        let code = TotpEngine::generate_at(&parsed, 59_000).unwrap();
        assert_eq!(code.code, "94287082");

        // Near-expiry rollover (<= 2000ms remaining -> waits for next window)
        let plan = TotpEngine::plan_submission(&parsed, 29_000).unwrap();
        assert_eq!(plan.delay_ms, 1_000);

        // Prompt safety: built-in TOTP allowed, SMS/RADIUS excluded
        assert!(matches!(
            TotpEngine::plan_auto_submit(
                uri,
                &["Verification code:"],
                "",
                "",
                None,
                Some(true),
                59_000
            ),
            TotpAutoSubmitDecision::Submit(_)
        ));
        assert_eq!(
            TotpEngine::plan_auto_submit(
                uri,
                &["Enter SMS verification code:"],
                "",
                "",
                None,
                Some(true),
                59_000
            ),
            TotpAutoSubmitDecision::Skip
        );
        // Reject HOTP and otpauth-migration
        assert!(TotpEngine::parse_input("otpauth://hotp/Test?secret=GEZDGNBVGY3TQOJQ").is_err());
        assert!(TotpEngine::parse_input("otpauth-migration://offline?data=abc").is_err());
    }

    #[test]
    fn regression_1_and_14_sync_guards_checkpoint_hash_and_echo_prevention() {
        let populated = SyncPayload {
            hosts: (0..6)
                .map(|i| sample_host(&format!("h{i}"), &format!("H{i}"), "10.0.0.1"))
                .collect(),
            group_configs: vec![GroupConfig {
                path: "Prod".into(),
                ..GroupConfig::default()
            }],
            synced_at: 1000,
            ..SyncPayload::default()
        };
        let empty = SyncPayload::default();

        // Guard #1: empty local vault MUST NOT overwrite populated remote when base is absent
        let empty_finding = detect_suspicious_shrink(&empty, None, Some(&populated));
        assert!(empty_finding.suspicious);
        assert_eq!(empty_finding.reason, Some(ShrinkReason::BulkShrink));
        assert!(empty_finding.via_remote);

        // Guard #1: groupConfigs wipe while hosts remain is flagged (#2757)
        let mut wiped_groups = populated.clone();
        wiped_groups.group_configs.clear();
        let gc_finding = detect_suspicious_shrink(&wiped_groups, Some(&populated), None);
        assert!(gc_finding.suspicious);
        assert_eq!(
            gc_finding.entity_type,
            Some(CloudSyncPayloadEntityKey::GroupConfigs)
        );

        // Guard #1: applying remote without recovery checkpoint fails closed (#4677)
        let key = [0x5Au8; 32];
        assert!(apply_remote_with_checkpoint(&populated, &populated, None).is_err());
        let cp = create_recovery_checkpoint(&populated, &key, 2000).unwrap();
        let restored = restore_recovery_checkpoint(&cp, &key).unwrap();
        assert_eq!(restored.hosts.len(), 6);
        assert!(apply_remote_with_checkpoint(&populated, &populated, Some(&cp)).is_ok());

        // Guard #14: volatile syncedAt / lastConnectedAt must NOT bump revision hash (#3519)
        let mut volatile_copy = populated.clone();
        volatile_copy.synced_at = 999_999;
        volatile_copy.hosts[0].last_connected_at = Some(888_888);
        let h1 = canonical_payload_hash(&populated).unwrap();
        assert_eq!(
            next_revision_if_changed(5, Some(&h1), &volatile_copy).unwrap(),
            None
        );

        // Guard #14: echo-loop prevention ignores self origin
        let self_origin = MutationOrigin {
            origin_id: "win-main".into(),
            version: 6,
        };
        assert!(!should_apply_mutation("win-main", 5, &h1, &self_origin, "different-hash"));

        // Convergent 3-way merge honors tombstones & preserves additions from both sides
        let mut local = populated.clone();
        local.hosts.push(sample_host("h-local", "Local", "10.0.0.9"));
        let mut remote = populated.clone();
        remote.hosts.push(sample_host("h-remote", "Remote", "10.0.0.8"));
        let mut tombstones = TombstoneMap::default();
        tombstones.mark_deleted("h0", 5000);
        let merged = three_way_merge(Some(&populated), &local, &remote, &tombstones);
        assert!(!merged.hosts.iter().any(|h| h.id == "h0"));
        assert!(merged.hosts.iter().any(|h| h.id == "h-local"));
        assert!(merged.hosts.iter().any(|h| h.id == "h-remote"));
    }

    #[test]
    fn regression_9_ssh_config_repeated_blocks_and_non_destructive_unmanage() {
        let cfg = r#"
Host prod-web
    HostName 10.20.30.40
    User deploy

Host prod-web
    User root
    Port 2222
    ForwardAgent yes

Host *
    IdentityFile ~/.ssh/id_ed25519
"#;
        let importer = OpenSshConfigImporter {
            managed_source_id: Some("src-ssh-config".into()),
            default_group: Some("Imported".into()),
        };
        let res = importer.import_str(cfg).unwrap();
        assert_eq!(res.hosts.len(), 1);
        let h = &res.hosts[0];
        // Repeated literal aliases keep the first User and add the later Port. The original vault importer ignores ForwardAgent and wildcard IdentityFile directives.
        assert_eq!(h.hostname, "10.20.30.40");
        assert_eq!(h.username, "deploy");
        assert_eq!(h.port, Some(2222));
        assert_eq!(h.agent_forwarding, None);
        assert!(h.identity_file_paths.is_none());
        assert_eq!(h.managed_source_id.as_deref(), Some("src-ssh-config"));

        // Export back to SSH config
        let exported = importer.export_hosts(&res.hosts).unwrap();
        assert!(exported.contains("Host prod-web"));
        assert!(exported.contains("Port 2222"));

        // Unmanaging ONLY detaches metadata
        let mut hosts = res.hosts;
        assert_eq!(detach_managed_source(&mut hosts, "src-ssh-config"), 1);
        assert_eq!(hosts[0].managed_source_id, None);
    }

    #[test]
    fn other_vault_importers_and_snippet_variables() {
        let csv = "label,hostname,port,username,protocol,group,tags\nDB,10.0.1.5,22,pg,ssh,Infra,db;prod\n";
        let csv_res = CsvImporter.import_str(csv).unwrap();
        assert_eq!(csv_res.hosts.len(), 1);
        assert_eq!(csv_res.hosts[0].tags, vec!["db", "prod"]);

        let putty = "[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Web%20Box]\n\"HostName\"=\"192.168.1.9\"\n\"PortNumber\"=dword:000008ae\n\"UserName\"=\"ubuntu\"\n\"Protocol\"=\"ssh\"\n";
        let putty_res = PuttyRegImporter.import_str(putty).unwrap();
        assert_eq!(putty_res.hosts[0].label, "Web Box");
        assert_eq!(putty_res.hosts[0].port, Some(2222));

        let moba = "[Bookmarks]\nSubRep=Ops\\Core\nApp=#109#0%10.1.1.1%22%admin%\n";
        let moba_res = MobaXtermImporter.import_str(moba).unwrap();
        assert_eq!(moba_res.hosts[0].group.as_deref(), Some("Ops/Core"));

        let scrt = "S:\"Hostname\"=sw01.lab\nS:\"Username\"=netops\nD:\"[SSH2] Port\"=00000016\n";
        let scrt_res = SecureCrtImporter.import_str(scrt).unwrap();
        assert_eq!(scrt_res.hosts[0].port, Some(22));

        let fs = r#"{"name":"K8s","host":"10.9.9.9","port":22,"user_name":"root","conection_type":100}"#;
        let fs_res = FinalShellImporter.import_str(fs).unwrap();
        assert_eq!(fs_res.hosts[0].label, "K8s");

        let rdp = "full address:s:win11.local:3390\nusername:s:Administrator\ndomain:s:CORP\ndesktopwidth:i:1920\ndesktopheight:i:1080\n";
        let rdp_res = RdpFileImporter.import_str(rdp).unwrap();
        assert_eq!(rdp_res.hosts[0].port, Some(3390));
        assert_eq!(
            rdp_res.hosts[0].rdp_config.as_ref().unwrap().domain.as_deref(),
            Some("CORP")
        );

        let json_out = NetcattyJsonImporter.export_hosts(&csv_res.hosts).unwrap();
        let json_in = NetcattyJsonImporter.import_str(&json_out).unwrap();
        assert_eq!(json_in.hosts.len(), 1);

        // Snippet template variables
        let tmpl = "kubectl -n {{ns|default}} logs deploy/{{app}} --tail={{lines|100}}";
        let vars = extract_variables(tmpl);
        assert_eq!(vars.len(), 3);
        let mut vals = BTreeMap::new();
        vals.insert("app".into(), "api".into());
        let expanded = expand_snippet(tmpl, &vals).unwrap();
        assert_eq!(expanded, "kubectl -n default logs deploy/api --tail=100");
        assert!(expand_snippet(tmpl, &BTreeMap::new()).is_err());
    }

    #[test]
    fn atomic_file_vault_store_backup_restore_and_memory_secrets() {
        let tmp_dir = std::env::temp_dir().join(format!("netcatty-domain-test-{}", uuid::Uuid::new_v4()));
        let store = FileVaultStore::with_dir(tmp_dir.clone());

        let mut snap = VaultSnapshot::default();
        snap.payload.hosts.push(sample_host("h1", "Alpha", "10.0.0.1"));
        store.save_snapshot(&snap).unwrap();

        let loaded = store.load_snapshot().unwrap();
        assert_eq!(loaded.payload.hosts.len(), 1);

        let backup_path = store.create_backup("pre-upgrade", 20, &[7u8; 32]).unwrap().unwrap();
        let backups = store.list_backups().unwrap();
        assert_eq!(backups.len(), 1);

        // Overwrite live snapshot, then restore backup
        store.save_snapshot(&VaultSnapshot::default()).unwrap();
        assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 0);
        let restored = store.restore_backup(&backup_path, &[7u8; 32]).unwrap();
        assert_eq!(restored.payload.hosts.len(), 1);

        // Official backup importer (plaintext & encrypted SyncedFile)
        let plain_json = serde_json::to_string(&snap.payload).unwrap();
        let imported = import_official_netcatty_backup(&plain_json, None).unwrap();
        assert_eq!(imported.hosts.len(), 1);

        let salt = [0x03u8; 32];
        let key = WebCryptoCompatibleCrypto
            .derive_key("backup-pass", &salt, 1_000)
            .unwrap();
        let enc_file = WebCryptoCompatibleCrypto
            .encrypt_sync_payload(
                &snap.payload,
                &key,
                EncryptMeta {
                    version: 1,
                    updated_at: 1_700_000_000_000,
                    device_id: "dev".into(),
                    device_name: None,
                    app_version: "0.1.0".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap();
        let enc_json = serde_json::to_string(&enc_file).unwrap();
        assert!(import_official_netcatty_backup(&enc_json, None).is_err());
        assert!(import_official_netcatty_backup(&enc_json, Some("wrong")).is_err());
        let imported_enc = import_official_netcatty_backup(&enc_json, Some("backup-pass")).unwrap();
        assert_eq!(imported_enc.hosts.len(), 1);

        let secrets = MemorySecretStore::default();
        secrets.set_secret("host:h1:pw", "hunter2").unwrap();
        assert_eq!(secrets.get_secret("host:h1:pw").unwrap().as_deref(), Some("hunter2"));
        secrets.delete_secret("host:h1:pw").unwrap();
        assert_eq!(secrets.get_secret("host:h1:pw").unwrap(), None);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

pub mod ai_error;
pub mod ai_privacy;
pub mod external_mcp_http;
pub mod default_key_passphrases;
pub mod cli_runtime;
pub mod plugin_market;
pub mod plugin_permission_panel;
pub mod release_check;
pub mod model_redaction;
pub mod model_vision;
pub mod model_reasoning;
pub mod shell_args;
pub mod system_disk;
