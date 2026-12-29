use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        assert_cloud_provider_id, clean_onedrive_error_message, format_last_sync_at,
        format_sync_date_time, has_provider_connection_data, is_builtin_cloud_provider,
        is_onedrive_reauth_required_message, is_plugin_cloud_provider_id,
        is_provider_ready_for_sync, normalize_durable_plugin_sync_credential_ref,
        provider_connection_storage_key, BrowserBookmark, BrowserBookmarkScope, Host, Identity,
        IdentityAuthMethod, KeyCategory, KeySource, KeyType, KnownHost, Note,
        PluginSyncCredentialRefKind, PortForwardRule, PortForwardStatus, PortForwardType,
        ProviderConnection, ProviderConnectionStatus, ProxyConfig, ProxyProfile, ProxyType,
        Snippet, SshKey,
    };
    use crate::plugin_sync_sidecar::{PluginSyncSidecarEntry, PluginSyncSidecarKind};
    use serde_json::json;

    fn make_host(id: &str) -> Host {
        Host {
            id: id.into(),
            label: id.into(),
            hostname: format!("{id}.example"),
            port: Some(22),
            username: "root".into(),
            ..Host::default()
        }
    }

    fn make_hosts(n: usize) -> Vec<Host> {
        (0..n).map(|i| make_host(&format!("h{i}"))).collect()
    }

    #[test]
    fn canonical_hash_distinguishes_absent_and_explicit_ssh_input_choices() {
        let mut local = SyncPayload::default();
        local.hosts.push(make_host("old-ssh"));
        let mut downloaded: SyncPayload =
            serde_json::from_value(serde_json::to_value(&local).unwrap()).unwrap();
        assert_eq!(local.hosts[0].ssh_input_compatibility, None);
        assert_eq!(downloaded.hosts[0].ssh_input_compatibility, None);
        let hash = canonical_payload_hash(&local).unwrap();
        assert_eq!(hash, canonical_payload_hash(&downloaded).unwrap());
        downloaded.hosts[0].ssh_input_compatibility = Some(true);
        assert_ne!(hash, canonical_payload_hash(&downloaded).unwrap());
        downloaded.hosts[0].ssh_input_compatibility = Some(false);
        assert_ne!(hash, canonical_payload_hash(&downloaded).unwrap());
    }

    fn make_keys(n: usize) -> Vec<SshKey> {
        (0..n)
            .map(|i| SshKey {
                id: format!("k{i}"),
                label: format!("k{i}"),
                key_type: KeyType::Ed25519,
                key_size: None,
                private_key: "x".into(),
                public_key: None,
                certificate: None,
                passphrase: None,
                save_passphrase: None,
                source: KeySource::Imported,
                category: KeyCategory::Key,
                created: 1,
                file_path: None,
                order: None,
                extras: BTreeMap::new(),
            })
            .collect()
    }

    fn make_bookmark(id: &str) -> BrowserBookmark {
        BrowserBookmark {
            id: id.into(),
            title: id.into(),
            url: format!("https://{id}.example.com/"),
            scope: BrowserBookmarkScope::Host,
            host_id: Some("host-1".into()),
            icon: "A".into(),
            icon_mode: None,
            icon_data_url: None,
            color: "#247969".into(),
            order: 0,
            created_at: 1,
            updated_at: 1,
        }
    }

    // ---- cloudProviderIds & sync.ts helpers ----

    #[test]
    fn cloud_provider_id_and_connection_helpers_match_official() {
        assert!(is_builtin_cloud_provider("github"));
        assert!(is_builtin_cloud_provider("s3"));
        assert!(!is_builtin_cloud_provider("com.example.sync"));
        assert!(is_plugin_cloud_provider_id("com.example.sync"));
        assert!(!is_plugin_cloud_provider_id("github"));
        assert!(!is_plugin_cloud_provider_id("a.b/c"));
        assert!(!is_plugin_cloud_provider_id("nodot"));
        assert!(assert_cloud_provider_id("github").is_ok());
        assert!(assert_cloud_provider_id("").is_err());
        assert!(assert_cloud_provider_id("bad\0id").is_err());
        assert_eq!(
            provider_connection_storage_key("github"),
            "netcatty_provider_github_v1"
        );
        assert_eq!(
            provider_connection_storage_key("com.example.sync"),
            "netcatty_provider_plugin_v1:com.example.sync"
        );

        // OneDrive reauth error marker
        let msg = "Error: ONEDRIVE_REAUTH_REQUIRED: OneDrive session expired";
        assert!(is_onedrive_reauth_required_message(msg));
        assert_eq!(clean_onedrive_error_message(msg), "OneDrive session expired");

        // Durable PluginSyncCredentialRef
        let valid = normalize_durable_plugin_sync_credential_ref(&json!({
            "kind": "secret",
            "id": "sec-1",
            "key": "sync-credential"
        }))
        .unwrap();
        assert_eq!(valid.kind, PluginSyncCredentialRefKind::Secret);
        assert_eq!(valid.id, "sec-1");
        assert!(normalize_durable_plugin_sync_credential_ref(&json!({"kind": "lease", "id": "x"})).is_none());
        assert!(normalize_durable_plugin_sync_credential_ref(&json!([])).is_none());

        // hasProviderConnectionData with falsy/null config
        let conn = ProviderConnection {
            provider: "com.example.sync".into(),
            status: ProviderConnectionStatus::Error,
            account: None,
            tokens: None,
            config: Some(Value::Null),
            credential: None,
            last_sync: None,
            last_sync_version: None,
            resource_id: None,
            error: Some("transient".into()),
        };
        assert!(has_provider_connection_data(&conn));
        assert!(is_provider_ready_for_sync(&conn));

        // formatSyncDateTime & formatLastSync
        let now = 1_700_000_000_000;
        assert_eq!(format_last_sync_at(None, now), "Never synced");
        assert_eq!(format_last_sync_at(Some(now - 5_000), now), "Just now");
        assert_eq!(format_last_sync_at(Some(now - 180_000), now), "3 min ago");
        assert_eq!(format_sync_date_time(now).len(), 13);
    }

    // ---- syncStrategy.test.ts ----

    #[test]
    fn sync_strategy_normalization_and_conflict_action_match_official() {
        assert_eq!(
            normalize_cloud_sync_strategy(Some("preferCloud")),
            CloudSyncStrategy::PreferCloud
        );
        assert_eq!(
            normalize_cloud_sync_strategy(Some("preferLocal")),
            CloudSyncStrategy::PreferLocal
        );
        assert_eq!(
            normalize_cloud_sync_strategy(Some("smartMerge")),
            CloudSyncStrategy::SmartMerge
        );
        assert_eq!(
            normalize_cloud_sync_strategy(Some("smartMergePreserve")),
            CloudSyncStrategy::SmartMergePreserve
        );
        assert!(is_preserve_deletions_strategy(
            CloudSyncStrategy::SmartMergePreserve
        ));
        assert!(!is_preserve_deletions_strategy(
            CloudSyncStrategy::SmartMerge
        ));
        assert_eq!(
            normalize_cloud_sync_strategy(Some("downloadOnly")),
            DEFAULT_CLOUD_SYNC_STRATEGY
        );
        assert_eq!(
            normalize_cloud_sync_strategy(None),
            DEFAULT_CLOUD_SYNC_STRATEGY
        );

        assert_eq!(
            resolve_cloud_sync_conflict_action(CloudSyncStrategy::SmartMerge, true, true),
            CloudSyncConflictAction::SmartMerge
        );
        assert_eq!(
            resolve_cloud_sync_conflict_action(CloudSyncStrategy::PreferCloud, true, true),
            CloudSyncConflictAction::DownloadRemote
        );
        assert_eq!(
            resolve_cloud_sync_conflict_action(CloudSyncStrategy::PreferLocal, true, true),
            CloudSyncConflictAction::UploadLocal
        );
        assert_eq!(
            resolve_cloud_sync_conflict_action(CloudSyncStrategy::PreferCloud, false, true),
            CloudSyncConflictAction::UploadLocal
        );
    }

    // ---- syncGuards.test.ts ----

    #[test]
    fn sync_guards_match_all_official_sync_guards_tests() {
        // null base, no remote -> safe
        assert!(!detect_suspicious_shrink(
            &SyncPayload { hosts: make_hosts(1), ..Default::default() },
            None,
            None
        ).suspicious);

        // null base + populated remote + empty outgoing -> suspicious via remote (#779)
        let remote_keys = SyncPayload { keys: make_keys(8), ..Default::default() };
        let res = detect_suspicious_shrink(&SyncPayload::default(), None, Some(&remote_keys));
        assert!(res.suspicious);
        assert_eq!(res.entity_type, Some(CloudSyncPayloadEntityKey::Keys));
        assert!(res.via_remote);
        assert_eq!(res.lost, 8);

        // base takes precedence over remote
        let base10 = SyncPayload { hosts: make_hosts(10), ..Default::default() };
        assert!(!detect_suspicious_shrink(&base10, Some(&base10), Some(&SyncPayload::default())).suspicious);

        // bulk-shrink 50% AND absolute 3
        let base6 = SyncPayload { hosts: make_hosts(6), ..Default::default() };
        let out3 = SyncPayload { hosts: make_hosts(3), ..Default::default() };
        let b_res = detect_suspicious_shrink(&out3, Some(&base6), None);
        assert!(b_res.suspicious);
        assert_eq!(b_res.reason, Some(ShrinkReason::BulkShrink));
        assert_eq!(b_res.entity_type, Some(CloudSyncPayloadEntityKey::Hosts));
        assert_eq!(b_res.lost, 3);

        // bulk-shrink 50% but absolute 2 -> NOT suspicious
        let base4 = SyncPayload { hosts: make_hosts(4), ..Default::default() };
        let out2 = SyncPayload { hosts: make_hosts(2), ..Default::default() };
        assert!(!detect_suspicious_shrink(&out2, Some(&base4), None).suspicious);

        // large-shrink >= 10 takes priority over bulk-shrink
        let base20 = SyncPayload { hosts: make_hosts(20), ..Default::default() };
        let out10 = SyncPayload { hosts: make_hosts(10), ..Default::default() };
        let l_res = detect_suspicious_shrink(&out10, Some(&base20), None);
        assert!(l_res.suspicious);
        assert_eq!(l_res.reason, Some(ShrinkReason::LargeShrink));

        // groupConfigs wipe while hosts remain -> suspicious (#2757)
        let base_gc = SyncPayload {
            hosts: make_hosts(1),
            group_configs: vec![GroupConfig { path: "prod".into(), ..Default::default() }],
            ..Default::default()
        };
        let out_gc = SyncPayload { hosts: make_hosts(1), ..Default::default() };
        let gc_res = detect_suspicious_shrink(&out_gc, Some(&base_gc), None);
        assert!(gc_res.suspicious);
        assert_eq!(gc_res.entity_type, Some(CloudSyncPayloadEntityKey::GroupConfigs));
        assert_eq!(gc_res.reason, Some(ShrinkReason::BulkShrink));
        assert_eq!(gc_res.lost, 1);

        // Fully empty outgoing against trusted baseline is allowed (#2757)
        assert!(!detect_suspicious_shrink(&SyncPayload::default(), Some(&base_gc), None).suspicious);

        // knownHosts shrink is ignored because known hosts are local-only
        let kh: Vec<KnownHost> = (0..12)
            .map(|i| KnownHost {
                id: format!("kh{i}"),
                hostname: format!("h{i}"),
                port: 22,
                key_type: "ssh-ed25519".into(),
                public_key: "x".into(),
                fingerprint: None,
                discovered_at: 1,
                last_seen: None,
                converted_to_host_id: None,
                order: None,
                extras: BTreeMap::new(),
            })
            .collect();
        let base_kh = SyncPayload { known_hosts: kh.clone(), ..Default::default() };
        let out_kh = SyncPayload { known_hosts: kh[..2].to_vec(), ..Default::default() };
        assert!(!detect_suspicious_shrink(&out_kh, Some(&base_kh), None).suspicious);
    }

    // ---- syncReliability.test.ts ----

    #[test]
    fn sync_reliability_summary_deletions_and_legacy_omission_match_official() {
        let base = SyncPayload {
            hosts: vec![make_host("host-1")],
            custom_groups: vec!["prod".into()],
            group_configs: vec![GroupConfig { path: "prod".into(), username: Some("root".into()), ..Default::default() }],
            ..Default::default()
        };
        let mut local = base.clone();
        local.hosts[0].label = "New".into();
        let summary = summarize_sync_changes(Some(&base), &local, None);
        assert!(summary.has_local_changes);
        assert_eq!(summary.by_entity[&SyncChangeEntityKey::Hosts].modified.local, 1);

        // Collect deletions including groupConfigs by path
        let deletions = collect_sync_deletions(Some(&base), &SyncPayload::default(), 123, Some("device-a"));
        assert!(deletions.iter().any(|d| d.entity_type == CloudSyncPayloadEntityKey::Hosts && d.id == "host-1"));
        assert!(deletions.iter().any(|d| d.entity_type == CloudSyncPayloadEntityKey::CustomGroups && d.id == "prod"));
        assert!(deletions.iter().any(|d| d.entity_type == CloudSyncPayloadEntityKey::GroupConfigs && d.id == "prod"));

        // Omitted optional arrays on legacy remote do not register as deletions
        let mut legacy_remote = base.clone();
        legacy_remote.group_configs.clear();
        legacy_remote.mark_optional_omitted(CloudSyncPayloadEntityKey::GroupConfigs);
        let leg_sum = summarize_sync_changes(Some(&base), &base, Some(&legacy_remote));
        assert!(!leg_sum.has_remote_changes);
        assert!(!leg_sum.by_entity.contains_key(&SyncChangeEntityKey::GroupConfigs));

        // lastConnectedAt-only diffs ignored
        let mut base_ts = SyncPayload { hosts: vec![make_host("h1")], ..Default::default() };
        base_ts.hosts[0].last_connected_at = Some(10);
        let local_ts = SyncPayload { hosts: vec![make_host("h1")], ..Default::default() };
        let mut remote_ts = SyncPayload { hosts: vec![make_host("h1")], ..Default::default() };
        remote_ts.hosts[0].last_connected_at = Some(99);
        let ts_sum = summarize_sync_changes(Some(&base_ts), &local_ts, Some(&remote_ts));
        assert!(!ts_sum.has_local_changes);
        assert!(!ts_sum.has_remote_changes);
        assert!(!ts_sum.has_conflicts);

        // withSyncReliabilityMeta carries deletions until recreated
        let enriched = with_sync_reliability_meta(&SyncPayload::default(), Some(&base), Some("device-a"), 100);
        assert!(enriched.sync_meta.as_ref().unwrap().deletions.iter().any(|d| d.id == "host-1"));
        let recreated = with_sync_reliability_meta(
            &SyncPayload { hosts: vec![make_host("host-1")], sync_meta: enriched.sync_meta.clone(), ..Default::default() },
            Some(&enriched),
            Some("device-a"),
            200,
        );
        assert!(!recreated.sync_meta.as_ref().unwrap().deletions.iter().any(|d| d.id == "host-1"));

        // Omitted aiSessions vs explicit empty []
        let ai_base = SyncPayload {
            ai_sessions: Some(vec![json!({"id": "chat-1", "messages": [], "updatedAt": 1})]),
            ..Default::default()
        };
        let ai_omitted = SyncPayload::default(); // ai_sessions: None
        let ai_cleared = SyncPayload { ai_sessions: Some(vec![]), ..Default::default() };
        assert!(collect_sync_deletions(Some(&ai_base), &ai_omitted, 2, None).is_empty());
        assert_eq!(collect_sync_deletions(Some(&ai_base), &ai_cleared, 2, None).len(), 1);
    }

    // ---- syncMerge.test.ts + hostGroups + preserveDeletions + aiSessions ----

    #[test]
    fn sync_merge_excludes_known_hosts_strips_last_connected_and_handles_legacy_omissions() {
        // knownHosts excluded from cloud merge
        let kh = KnownHost {
            id: "kh-0".into(),
            hostname: "h.example.com".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            public_key: "AAA".into(),
            fingerprint: None,
            discovered_at: 1,
            last_seen: None,
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        };
        let merged_kh = merge_sync_payloads(
            Some(&SyncPayload { known_hosts: vec![kh.clone()], ..Default::default() }),
            &SyncPayload::default(),
            &SyncPayload { known_hosts: vec![kh], ..Default::default() },
            MergeSyncPayloadsOptions::default(),
        );
        assert!(merged_kh.payload.known_hosts.is_empty());
        let serialized = serde_json::to_value(&merged_kh.payload).unwrap();
        assert!(serialized.get("knownHosts").is_none());

        // lastConnectedAt normalized across all 3 sides so remote edit is not shadowed
        let mut b_h = make_host("host-1");
        b_h.last_connected_at = Some(1000);
        let l_h = make_host("host-1");
        let mut r_h = make_host("host-1");
        r_h.last_connected_at = Some(1000);
        r_h.label = "prod-renamed-by-remote".into();
        let res = merge_sync_payloads(
            Some(&SyncPayload { hosts: vec![b_h], ..Default::default() }),
            &SyncPayload { hosts: vec![l_h], ..Default::default() },
            &SyncPayload { hosts: vec![r_h], ..Default::default() },
            MergeSyncPayloadsOptions::default(),
        );
        assert_eq!(res.payload.hosts[0].label, "prod-renamed-by-remote");
        assert_eq!(res.payload.hosts[0].last_connected_at, None);
        assert_eq!(res.summary.modified_local, 0);
        assert_eq!(res.summary.modified_remote, 1);

        // Legacy omission fallback on optional arrays (identities, snippetPackages, portForwardingRules, groupConfigs, browserBookmarks)
        let identity = Identity {
            id: "id-1".into(),
            label: "Prod".into(),
            username: "root".into(),
            domain: None,
            auth_method: IdentityAuthMethod::Password,
            password: None,
            key_id: None,
            created: 1,
            order: None,
            extras: BTreeMap::new(),
        };
        let rule = PortForwardRule {
            id: "rule-1".into(),
            label: "Web".into(),
            order: None,
            kind: PortForwardType::Local,
            local_port: 8080,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(80),
            host_id: Some("host-1".into()),
            auto_start: None,
            auto_reconnect: None,
            status: PortForwardStatus::Inactive,
            error: None,
            created_at: 1,
            last_used_at: None,
            extras: BTreeMap::new(),
        };
        let base_full = SyncPayload {
            identities: vec![identity.clone()],
            snippet_packages: vec!["ops".into()],
            port_forwarding_rules: vec![rule.clone()],
            group_configs: vec![GroupConfig { path: "prod".into(), username: Some("root".into()), ..Default::default() }],
            browser_bookmarks: Some(vec![make_bookmark("app")]),
            ..Default::default()
        };
        let legacy_remote: SyncPayload = serde_json::from_str(
            r#"{"hosts":[],"keys":[],"snippets":[],"customGroups":[],"syncedAt":0}"#,
        )
        .unwrap();
        let merged_leg = merge_sync_payloads(
            Some(&base_full),
            &base_full,
            &legacy_remote,
            MergeSyncPayloadsOptions::default(),
        );
        assert_eq!(merged_leg.payload.identities, vec![identity]);
        assert_eq!(merged_leg.payload.snippet_packages, vec!["ops".to_string()]);
        assert_eq!(merged_leg.payload.port_forwarding_rules, vec![rule]);
        assert_eq!(merged_leg.payload.group_configs.len(), 1);
        assert_eq!(merged_leg.payload.browser_bookmarks.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn sync_merge_settings_deep_first_merge_resets_and_auto_close_guard() {
        // First merge without base adopts cloud on conflict while keeping one-sided keys
        let local: SyncPayload = serde_json::from_value(json!({
            "hosts": [], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0,
            "settings": {
                "customCSS": ".terminal { opacity: 0.9; }",
                "theme": "dark",
                "customKeyBindings": { "copy": { "mac": "meta+c", "pc": "ctrl+c" } },
                "terminalSettings": { "cursorBlink": true, "copyOnSelect": true },
                "ai": {
                    "agentModelMap": { "codex": "gpt-local" },
                    "activeModelId": "local-model",
                    "providers": [
                        { "id": "shared", "name": "Local shared" },
                        { "id": "local-only", "name": "Local only" }
                    ]
                }
            }
        }))
        .unwrap();
        let remote: SyncPayload = serde_json::from_value(json!({
            "hosts": [], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0,
            "settings": {
                "theme": "light",
                "customKeyBindings": {},
                "terminalSettings": { "cursorBlink": false },
                "ai": {
                    "agentModelMap": {},
                    "activeProviderId": "cloud-provider",
                    "providers": [
                        { "id": "shared", "name": "Cloud shared" },
                        { "id": "cloud-only", "name": "Cloud only" }
                    ]
                }
            }
        }))
        .unwrap();

        let merged = merge_sync_payloads(None, &local, &remote, MergeSyncPayloadsOptions::default());
        let s = merged.payload.raw_settings_json.as_ref().unwrap();
        assert_eq!(s["theme"], "light");
        assert_eq!(s["customCSS"], ".terminal { opacity: 0.9; }");
        assert_eq!(s["customKeyBindings"], json!({}));
        assert_eq!(s["terminalSettings"]["cursorBlink"], false);
        assert_eq!(s["terminalSettings"]["copyOnSelect"], true);
        assert_eq!(s["ai"]["agentModelMap"], json!({}));
        assert_eq!(s["ai"]["activeModelId"], "local-model");
        assert_eq!(s["ai"]["activeProviderId"], "cloud-provider");
        assert_eq!(
            s["ai"]["providers"],
            json!([
                { "id": "shared", "name": "Cloud shared" },
                { "id": "cloud-only", "name": "Cloud only" },
                { "id": "local-only", "name": "Local only" }
            ])
        );

        // The selected remote value wins independently of unrelated metadata.
        let l_mig: SyncPayload = serde_json::from_value(json!({
            "hosts": [], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0,
            "settings": {
                "autoCloseOnExitDefaultMigrated": true,
                "terminalSettings": { "autoCloseOnExit": false, "scrollback": 3000 }
            }
        }))
        .unwrap();
        let r_leg: SyncPayload = serde_json::from_value(json!({
            "hosts": [], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0,
            "settings": {
                "terminalSettings": { "autoCloseOnExit": true, "scrollback": 3000 }
            }
        }))
        .unwrap();
        let m_ac = merge_sync_payloads(None, &l_mig, &r_leg, MergeSyncPayloadsOptions::default());
        assert_eq!(
            m_ac.payload.raw_settings_json.as_ref().unwrap()["terminalSettings"]["autoCloseOnExit"],
            true
        );

        // Migrated explicit opt-in from remote IS kept
        let r_opt: SyncPayload = serde_json::from_value(json!({
            "hosts": [], "keys": [], "snippets": [], "customGroups": [], "syncedAt": 0,
            "settings": {
                "autoCloseOnExitDefaultMigrated": true,
                "terminalSettings": { "autoCloseOnExit": true }
            }
        }))
        .unwrap();
        let m_opt = merge_sync_payloads(None, &l_mig, &r_opt, MergeSyncPayloadsOptions::default());
        assert_eq!(
            m_opt.payload.raw_settings_json.as_ref().unwrap()["terminalSettings"]["autoCloseOnExit"],
            true
        );
    }

    #[test]
    fn sync_merge_4344_occupied_groups_and_preserve_deletions() {
        let before_move = |group: &str| {
            let mut h1 = make_host("h1");
            h1.group = Some(group.into());
            let mut h2 = make_host("h2");
            h2.group = Some(group.into());
            let mut groups = vec!["A".to_string(), "B".to_string()];
            if group != "A" {
                groups.push(group.into());
            }
            SyncPayload {
                hosts: vec![h1, h2],
                custom_groups: groups,
                group_configs: vec![
                    GroupConfig { path: "A".into(), username: Some("deploy".into()), order: Some(1000), ..Default::default() },
                    GroupConfig { path: "B".into(), order: Some(2000), ..Default::default() },
                ],
                synced_at: 1_700_000_000_000,
                ..Default::default()
            }
        };
        let moved_remote = |base: &SyncPayload| {
            let mut next = base.clone();
            for h in &mut next.hosts {
                if let Some(g) = &h.group {
                    h.group = Some(format!("B/{g}"));
                }
            }
            next.custom_groups = base
                .custom_groups
                .iter()
                .map(|p| if p == "B" { p.clone() } else { format!("B/{p}") })
                .collect();
            next.group_configs = base
                .group_configs
                .iter()
                .map(|c| {
                    if c.path == "B" {
                        c.clone()
                    } else {
                        let mut c2 = c.clone();
                        c2.path = format!("B/{}", c.path);
                        c2
                    }
                })
                .collect();
            with_sync_reliability_meta(&next, Some(base), Some("PC1"), base.synced_at + 10)
        };

        // Null-base merge retains occupied group A + defaults for local-winning hosts
        let local = before_move("A");
        let remote = moved_remote(&local);
        let merged = merge_sync_payloads(None, &local, &remote, MergeSyncPayloadsOptions::default()).payload;
        assert!(merged.custom_groups.contains(&"A".to_string()));
        assert!(merged.custom_groups.contains(&"B/A".to_string()));
        assert_eq!(
            merged.group_configs.iter().find(|c| c.path == "A").unwrap().username.as_deref(),
            Some("deploy")
        );
        assert!(!merged
            .sync_meta
            .as_ref()
            .is_some_and(|m| m.deletions.iter().any(|d| d.id == "A")));

        // Nested host retains ancestor group A + A/child + A's defaults
        let local_nested = before_move("A/child");
        let merged_nested = merge_sync_payloads(
            None,
            &local_nested,
            &moved_remote(&local_nested),
            MergeSyncPayloadsOptions::default(),
        )
        .payload;
        assert!(merged_nested.custom_groups.contains(&"A".to_string()));
        assert!(merged_nested.custom_groups.contains(&"A/child".to_string()));
        assert!(merged_nested.group_configs.iter().any(|c| c.path == "A"));

        // Unoccupied old group IS deleted without baseline
        let mut empty_local = before_move("A");
        empty_local.hosts.clear();
        let merged_unocc = merge_sync_payloads(
            None,
            &empty_local,
            &moved_remote(&empty_local),
            MergeSyncPayloadsOptions::default(),
        )
        .payload;
        assert!(!merged_unocc.custom_groups.contains(&"A".to_string()));

        // preserveDeletions keeps one-sided deleted entities & ignores no-base tombstones
        let base_pd = SyncPayload { hosts: vec![make_host("a"), make_host("b")], ..Default::default() };
        let local_pd = SyncPayload { hosts: vec![make_host("a")], ..Default::default() };
        let preserved = merge_sync_payloads(
            Some(&base_pd),
            &local_pd,
            &base_pd,
            MergeSyncPayloadsOptions { preserve_deletions: true },
        );
        assert_eq!(preserved.payload.hosts.len(), 2);
        assert_eq!(preserved.summary.deleted.local, 1);

        // Plugin sidecars 3-way reset & legacy omission
        let sc = PluginSyncSidecarEntry {
            plugin_id: "com.example.p".into(),
            kind: PluginSyncSidecarKind::Settings,
            key: "com.example.p.theme\0application\0application".into(),
            value: json!("dark"),
            updated_at: 1,
        };
        let sc_base = SyncPayload {
            plugin_sidecars: Some(PluginSyncSidecarBundle { version: 1, entries: vec![sc.clone()] }),
            ..Default::default()
        };
        let sc_reset = SyncPayload {
            plugin_sidecars: Some(PluginSyncSidecarBundle { version: 1, entries: vec![] }),
            ..Default::default()
        };
        let sc_merged = merge_sync_payloads(
            Some(&sc_base),
            &sc_reset,
            &sc_base,
            MergeSyncPayloadsOptions::default(),
        );
        assert_eq!(
            sc_merged.payload.plugin_sidecars,
            Some(PluginSyncSidecarBundle { version: 1, entries: vec![] })
        );
    }

    #[test]
    fn chat_deletion_ignores_local_binding_but_keeps_new_messages() {
        let mut chat = json!({
            "id":"chat", "scope":{"type":"terminal","targetId":"local-2"},
            "scopeOrigin":{"type":"terminal","hostIds":["original"]},
            "messages":[{"id":"one","role":"user","content":"hello"}]
        });
        let payload = |rows| SyncPayload { ai_sessions: Some(rows), ..Default::default() };
        let base = payload(strip_ai_session_payload_for_sync(std::slice::from_ref(&chat)));
        let deleted = payload(vec![]);
        let merge = |l, r| merge_sync_payloads(Some(&base), l, r, MergeSyncPayloadsOptions::default())
            .payload.ai_sessions.unwrap();
        let stale = payload(vec![chat.clone()]);
        assert!(merge(&stale, &deleted).is_empty());
        assert!(merge(&deleted, &stale).is_empty());
        chat["messages"].as_array_mut().unwrap().push(json!({"id":"two","role":"user","content":"new"}));
        assert_eq!(merge(&payload(vec![chat.clone()]), &deleted), vec![chat]);
    }

    #[test]
    fn ai_session_append_only_merge_and_sanitization_match_official() {
        let msg = |id: &str, ts: i64| json!({ "id": id, "role": "user", "content": id, "timestamp": ts });
        let sess = |id: &str, upd: i64, msgs: Value| json!({
            "id": id, "title": id, "agentId": "catty", "scope": { "type": "global" },
            "messages": msgs, "createdAt": 0, "updatedAt": upd
        });

        let s_local = sess("s1", 200, json!([msg("m1", 10), msg("m2", 20)]));
        let s_remote = sess("s1", 300, json!([msg("m1", 10), msg("m3", 30)]));
        let merged = merge_ai_session_lists(&[s_local], &[s_remote]);
        let ids: Vec<&str> = merged[0]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["m1", "m2", "m3"]);

        // Strip device state & attachment blobs
        let raw = json!({
            "id": "s1",
            "title": "t",
            "externalSessionId": "thread-1",
            "workspaceNameSnapshot": "Prod (local)",
            "messages": [{
                "id": "a1",
                "role": "assistant",
                "content": "Saved tool-output-source-123",
                "statusText": "Waiting",
                "executionStatus": "running",
                "pendingApproval": { "approvalId": "ap1" },
                "attachments": [{
                    "base64Data": "U0VDUkVU",
                    "mediaType": "text/plain",
                    "filename": "terminal.txt",
                    "previewText": "SECRET",
                    "filePath": "/private/file"
                }]
            }]
        });
        let stripped = strip_ai_session_payload_for_sync(&[raw]);
        assert!(stripped[0].get("externalSessionId").is_none());
        assert!(stripped[0].get("workspaceNameSnapshot").is_none());
        assert_eq!(stripped[0]["messages"][0]["executionStatus"], "cancelled");
        assert!(stripped[0]["messages"][0].get("pendingApproval").is_none());
        assert!(!stripped[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("tool-output-source-123"));
        let att = &stripped[0]["messages"][0]["attachments"][0];
        assert_eq!(att["base64Data"], "");
        assert_eq!(att["contentUnavailable"], true);
        assert!(att.get("previewText").is_none());
        assert!(att.get("filePath").is_none());

        // Retain local attachment bytes when newer metadata-only cloud message arrives
        let local_att = json!({
            "id": "s1",
            "updatedAt": 100,
            "messages": [{
                "id": "m1",
                "role": "user",
                "content": "hi",
                "timestamp": 1,
                "attachments": [{
                    "base64Data": "U0VDUkVU",
                    "mediaType": "image/png",
                    "filename": "a.png",
                    "previewText": "preview"
                }]
            }]
        });
        let mut cloud_att = strip_ai_session_payload_for_sync(&[local_att.clone()])[0].clone();
        cloud_att["updatedAt"] = json!(200);
        let merged_att = merge_ai_session_lists(&[local_att], &[cloud_att]);
        assert_eq!(
            merged_att[0]["messages"][0]["attachments"][0]["base64Data"],
            "U0VDUkVU"
        );
    }

    #[test]
    fn sync_merge_monitor_panels_field_merge_and_delete_wins() {
        let base = SyncPayload {
            monitor_panels: Some(vec![json!({"id": "p1", "title": "Base", "width": 100, "height": 50})]),
            ..Default::default()
        };
        let local = SyncPayload {
            monitor_panels: Some(vec![json!({"id": "p1", "title": "LocalTitle", "width": 100, "height": 50})]),
            ..Default::default()
        };
        let remote = SyncPayload {
            monitor_panels: Some(vec![json!({"id": "p1", "title": "Base", "width": 200, "height": 50})]),
            ..Default::default()
        };
        let merged = merge_sync_payloads(Some(&base), &local, &remote, MergeSyncPayloadsOptions::default());
        let p = &merged.payload.monitor_panels.as_ref().unwrap()[0];
        assert_eq!(p["title"], "LocalTitle");
        assert_eq!(p["width"], 200);
        assert!(!merged.had_conflicts);

        // deleteWins on monitorPanels: local delete beats remote edit
        let local_del = SyncPayload {
            monitor_panels: Some(vec![]),
            ..Default::default()
        };
        let merged_del = merge_sync_payloads(Some(&base), &local_del, &remote, MergeSyncPayloadsOptions::default());
        assert!(merged_del.payload.monitor_panels.as_ref().unwrap().is_empty());
    }

    #[test]
    fn sync_merge_keeps_proxy_profiles_and_notes_and_dangling_refs() {
        let proxy = ProxyProfile {
            id: "proxy-1".into(),
            label: "Office Proxy".into(),
            config: ProxyConfig {
                kind: ProxyType::Http,
                host: "proxy.example.com".into(),
                port: 3128,
                username: None,
                password: None,
                identity_id: None,
                command: None,
                extras: BTreeMap::new(),
            },
            order: None,
            created_at: 1,
            updated_at: None,
            extras: BTreeMap::new(),
        };
        let note_l = Note {
            id: "local".into(),
            title: "Local".into(),
            content: String::new(),
            group: None,
            tags: None,
            linked_host_ids: None,
            created_at: 1,
            updated_at: 2,
            order: None,
            is_pinned: None,
            extras: BTreeMap::new(),
        };
        let note_r = Note {
            id: "remote".into(),
            title: "Remote".into(),
            content: String::new(),
            group: None,
            tags: None,
            linked_host_ids: None,
            created_at: 1,
            updated_at: 3,
            order: None,
            is_pinned: None,
            extras: BTreeMap::new(),
        };
        let mut h_ref = make_host("host-1");
        h_ref.proxy_profile_id = Some("proxy-1".into());
        let base = SyncPayload {
            hosts: vec![h_ref.clone()],
            proxy_profiles: vec![proxy],
            group_configs: vec![GroupConfig {
                path: "prod".into(),
                proxy_profile_id: Some("proxy-1".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let local = SyncPayload {
            hosts: vec![h_ref.clone()],
            proxy_profiles: vec![],
            notes: vec![note_l],
            note_groups: vec!["Local".into()],
            group_configs: base.group_configs.clone(),
            ..Default::default()
        };
        let remote = SyncPayload {
            hosts: vec![h_ref],
            proxy_profiles: vec![],
            notes: vec![note_r],
            note_groups: vec!["Remote".into()],
            group_configs: base.group_configs.clone(),
            ..Default::default()
        };
        let merged = merge_sync_payloads(Some(&base), &local, &remote, MergeSyncPayloadsOptions::default()).payload;
        assert_eq!(merged.hosts[0].proxy_profile_id.as_deref(), Some("proxy-1"));
        assert_eq!(merged.group_configs[0].proxy_profile_id.as_deref(), Some("proxy-1"));
        assert_eq!(merged.notes.len(), 2);
        assert_eq!(merged.note_groups.len(), 2);

        // Snippet sanity
        let _s = Snippet {
            id: "s1".into(),
            label: "S".into(),
            command: "echo".into(),
            tags: None,
            package: None,
            targets: None,
            target_groups: None,
            targets_all_hosts: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: None,
            kind: None,
            language: None,
            description: None,
            trigger: None,
            trigger_pattern: None,
            extras: BTreeMap::new(),
        };
    }

    #[test]
    fn sync_anchor_decision_and_v3_signature_match_official_specs() {
        // Port of `infrastructure/services/syncAnchorDecision.test.mjs` (11a2-111..115)
        let d1 = decide_remote_changed(None, None, None, false);
        assert!(!d1.remote_changed);
        assert_eq!(d1.reason.as_str(), "no-anchor-no-remote");

        let d2 = decide_remote_changed(Some("v3:sig-remote"), Some("gist-1"), None, true);
        assert!(d2.remote_changed);
        assert_eq!(d2.reason.as_str(), "no-anchor-remote-has-data");

        let d3 = decide_remote_changed(None, Some("gist-1"), None, true);
        assert!(d3.remote_changed);
        assert_eq!(d3.reason.as_str(), "unreadable-remote");

        let a_match = RemoteAnchor {
            signature: Some("v3:sig-A".into()),
            resource_id: Some("gist-1".into()),
        };
        let d4 = decide_remote_changed(Some("v3:sig-A"), Some("gist-1"), Some(&a_match), true);
        assert!(!d4.remote_changed);
        assert_eq!(d4.reason.as_str(), "anchor-matches");

        // Resource ID drift overrides matching signature (11a2-113)
        let d5 = decide_remote_changed(Some("v3:sig-A"), Some("gist-NEW"), Some(&a_match), true);
        assert!(d5.remote_changed);
        assert_eq!(d5.reason.as_str(), "resource-id-changed");

        let a_null_res = RemoteAnchor {
            signature: Some("v3:sig-A".into()),
            resource_id: None,
        };
        assert_eq!(
            decide_remote_changed(Some("v3:sig-A"), Some("gist-1"), Some(&a_null_res), true)
                .reason
                .as_str(),
            "resource-id-changed"
        );
        assert_eq!(
            decide_remote_changed(Some("v3:sig-A"), None, Some(&a_match), true)
                .reason
                .as_str(),
            "resource-id-changed"
        );

        // Signature mismatch & legacy v2 -> v3 migration (11a2-114)
        let d6 = decide_remote_changed(Some("v3:sig-NEW"), Some("gist-1"), Some(&a_match), true);
        assert!(d6.remote_changed);
        assert_eq!(d6.reason.as_str(), "signature-mismatch");

        let v2_anchor = RemoteAnchor {
            signature: Some("v2:legacy-prefix".into()),
            resource_id: Some("gist-1".into()),
        };
        let d7 = decide_remote_changed(
            Some("v3:{\"version\":1}|len=5|sha256=abc"),
            Some("gist-1"),
            Some(&v2_anchor),
            true,
        );
        assert!(d7.remote_changed);
        assert_eq!(d7.reason.as_str(), "signature-mismatch");

        // Both null signature + same resourceId -> anchor-matches (11a2-115)
        let empty_anchor = RemoteAnchor {
            signature: None,
            resource_id: Some("id-1".into()),
        };
        let d8 = decide_remote_changed(None, Some("id-1"), Some(&empty_anchor), false);
        assert!(!d8.remote_changed);
        assert_eq!(d8.reason.as_str(), "anchor-matches");

        // Port of `infrastructure/services/syncSignature.test.mjs` (11a2-116..117, 119)
        assert_eq!(create_synced_file_signature(None), None);

        let make_file = |iv: &str, algo: &str, payload: &str| crate::models::SyncedFile {
            meta: crate::models::SyncFileMeta {
                version: 1,
                updated_at: 1_700_000_000_000,
                device_id: "device-a".into(),
                device_name: Some("Device A".into()),
                app_version: "1.0.0".into(),
                iv: iv.into(),
                salt: "BASE64_SALT".into(),
                algorithm: algo.into(),
                kdf: "PBKDF2".into(),
                kdf_iterations: Some(600_000),
                sync_schema_version: None,
                extras: BTreeMap::new(),
            },
            payload: payload.into(),
        };

        let prefix = "x".repeat(64);
        let f_a = make_file("IV_A", "AES-256-GCM", &format!("{prefix}AAAAAAAAAAAAAAAA"));
        let f_b = make_file("IV_A", "AES-256-GCM", &format!("{prefix}BBBBBBBBBBBBBBBB"));
        let sig_a = create_synced_file_signature(Some(&f_a)).unwrap();
        let sig_b = create_synced_file_signature(Some(&f_b)).unwrap();
        assert!(sig_a.starts_with("v3:"));
        assert_ne!(sig_a, sig_b, "tail mutation of long ciphertext must flip v3 signature");

        let f_algo = make_file("IV_A", "ChaCha20-Poly1305", &f_a.payload);
        assert_ne!(sig_a, create_synced_file_signature(Some(&f_algo)).unwrap());

        // Key-insertion order independence & empty payload defense
        let mut m1 = Map::new();
        m1.insert("z".into(), Value::String("1".into()));
        m1.insert("a".into(), Value::String("2".into()));
        let mut m2 = Map::new();
        m2.insert("a".into(), Value::String("2".into()));
        m2.insert("z".into(), Value::String("1".into()));
        assert_eq!(
            create_synced_file_signature_from_parts(&m1, Some("abc")),
            create_synced_file_signature_from_parts(&m2, Some("abc"))
        );
        let empty_sig = create_synced_file_signature_from_parts(&m1, None).unwrap();
        assert!(empty_sig.contains("|len=0|sha256=empty"));
    }

    #[test]
    fn auto_sync_hash_decision_schedule_provider_order_restore_barrier_and_pf_hash() {
        // 10b-120: resolveAutoSyncHashDecision (`autoSyncHashDecision.test.ts:6-37`)
        assert_eq!(
            resolve_auto_sync_hash_decision("h-applied", "h-old", Some("h-applied")),
            AutoSyncHashDecision::SkipApplied
        );
        // User edit reverting to old lastSyncedHash while appliedSkipHash differs MUST sync
        assert_eq!(
            resolve_auto_sync_hash_decision("h-old", "h-old", Some("h-applied")),
            AutoSyncHashDecision::Sync
        );
        assert_eq!(
            resolve_auto_sync_hash_decision("h-same", "h-same", None),
            AutoSyncHashDecision::Unchanged
        );
        assert_eq!(
            resolve_auto_sync_hash_decision("h-new", "h-same", None),
            AutoSyncHashDecision::Sync
        );

        // 10b-121 + 10b-122: runtime remote check cadence
        assert_eq!(get_runtime_remote_check_interval_ms(0), 30_000);
        assert_eq!(get_runtime_remote_check_interval_ms(1), 30_000);
        assert_eq!(get_runtime_remote_check_interval_ms(5), 150_000);
        assert_eq!(get_runtime_remote_check_interval_ms(20), 300_000);
        let base_in = RuntimeRemoteCheckInput {
            has_any_connected_provider: true,
            auto_sync_enabled: true,
            is_unlocked: true,
            startup_remote_check_done: true,
            is_syncing: false,
            is_sync_running: false,
            remote_check_in_flight: false,
            force: false,
            now_ms: 200_000,
            last_remote_check_at_ms: Some(100_000),
            min_interval_ms: 150_000,
        };
        assert!(!should_run_runtime_remote_check(&base_in));
        assert!(should_run_runtime_remote_check(&RuntimeRemoteCheckInput {
            force: true,
            ..base_in
        }));
        assert!(should_run_runtime_remote_check(&RuntimeRemoteCheckInput {
            now_ms: 250_000,
            ..base_in
        }));
        assert!(!should_run_runtime_remote_check(&RuntimeRemoteCheckInput {
            startup_remote_check_done: false,
            force: true,
            ..base_in
        }));

        // 10b-144: built-in provider priority order before plugins
        assert_eq!(
            pick_connected_auto_sync_provider(["acme.cloud", "s3", "webdav", "google"]),
            Some("google")
        );
        assert_eq!(
            pick_connected_auto_sync_provider(["acme.cloud"]),
            Some("acme.cloud")
        );
        assert_eq!(pick_connected_auto_sync_provider([]), None);

        // 10b-145: restore barrier TTL (<= now or > 10min corrupt -> clear)
        let now = 1_700_000_000_000i64;
        assert_eq!(evaluate_restore_in_progress(None, now), (false, false));
        assert_eq!(evaluate_restore_in_progress(Some(now + 30_000), now), (true, false));
        assert_eq!(evaluate_restore_in_progress(Some(now - 1), now), (false, true));
        assert_eq!(
            evaluate_restore_in_progress(Some(now + RESTORE_BARRIER_MAX_TTL_MS + 1), now),
            (false, true)
        );

        // 10b-146: canonical_payload_hash ignores port-forwarding runtime status/error/lastUsedAt
        let mut p1 = SyncPayload::default();
        p1.port_forwarding_rules.push(PortForwardRule {
            id: "pf-1".into(),
            label: "Web".into(),
            order: Some(0),
            kind: PortForwardType::Local,
            local_port: 8080,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(80),
            host_id: Some("h1".into()),
            auto_start: None,
            auto_reconnect: None,
            status: PortForwardStatus::Active,
            error: Some("transient".into()),
            created_at: 100,
            last_used_at: Some(9999),
            extras: BTreeMap::new(),
        });
        let mut p2 = p1.clone();
        p2.port_forwarding_rules[0].status = PortForwardStatus::Inactive;
        p2.port_forwarding_rules[0].error = None;
        p2.port_forwarding_rules[0].last_used_at = None;
        assert_eq!(
            canonical_payload_hash(&p1).unwrap(),
            canonical_payload_hash(&p2).unwrap()
        );
    }

    #[test]
    fn provider_connection_null_config_and_four_conflict_kinds_and_carry_forward_deletions() {
        // 10b-008: explicit JSON {"config": null} deserializes as Some(Value::Null), while absent is None.
        let with_null: ProviderConnection = serde_json::from_value(json!({
            "provider": "acme.cloud",
            "status": "error",
            "config": null
        }))
        .unwrap();
        assert_eq!(with_null.config, Some(serde_json::Value::Null));
        assert!(has_provider_connection_data(&with_null));
        assert!(is_provider_ready_for_sync(&with_null));

        let without_config: ProviderConnection = serde_json::from_value(json!({
            "provider": "acme.cloud",
            "status": "error"
        }))
        .unwrap();
        assert_eq!(without_config.config, None);
        assert!(!has_provider_connection_data(&without_config));

        // 10b-047: summarize_sync_changes emits all 4 SyncConflictKind variants.
        let h_shared_mod = make_host("h-mod");
        let h_local_del = make_host("h-ldel");
        let h_remote_del = make_host("h-rdel");
        let mut base = SyncPayload::default();
        base.hosts = vec![h_shared_mod.clone(), h_local_del.clone(), h_remote_del.clone()];

        let mut local = SyncPayload::default();
        let mut l_mod = h_shared_mod.clone();
        l_mod.label = "Local Mod".into();
        let mut l_rdel = h_remote_del.clone();
        l_rdel.label = "Local Kept".into();
        let mut l_both = make_host("h-both-add");
        l_both.label = "Local Added".into();
        local.hosts = vec![l_mod, l_rdel, l_both];

        let mut remote = SyncPayload::default();
        let mut r_mod = h_shared_mod.clone();
        r_mod.label = "Remote Mod".into();
        let mut r_ldel = h_local_del.clone();
        r_ldel.label = "Remote Kept".into();
        let mut r_both = make_host("h-both-add");
        r_both.label = "Remote Added".into();
        remote.hosts = vec![r_mod, r_ldel, r_both];

        let summary = summarize_sync_changes(Some(&base), &local, Some(&remote));
        let kinds: Vec<SyncConflictKind> = summary.conflicts.iter().map(|c| c.kind).collect();
        assert!(kinds.contains(&SyncConflictKind::BothModified));
        assert!(kinds.contains(&SyncConflictKind::LocalDeletedRemoteModified));
        assert!(kinds.contains(&SyncConflictKind::RemoteDeletedLocalModified));
        assert!(kinds.contains(&SyncConflictKind::BothAdded));

        // 10b-050: carry_forward_sync_deletions keeps surviving tombstones and prunes recreated entities.
        let mut merged_payload = SyncPayload::default();
        merged_payload.hosts.push(make_host("h-recreated"));
        let mut with_dels_a = SyncPayload::default();
        with_dels_a.sync_meta = Some(SyncReliabilityMeta {
            schema_version: 1,
            generated_at: 1000,
            device_id: Some("dev-a".into()),
            base_synced_at: None,
            local_changed: true,
            change_summary: SyncChangeSummary::default(),
            deletions: vec![
                SyncDeletionRecord {
                    entity_type: CloudSyncPayloadEntityKey::Hosts,
                    id: "h-gone".into(),
                    deleted_at: 1000,
                    device_id: Some("dev-a".into()),
                },
                SyncDeletionRecord {
                    entity_type: CloudSyncPayloadEntityKey::Hosts,
                    id: "h-recreated".into(),
                    deleted_at: 900,
                    device_id: Some("dev-a".into()),
                },
            ],
        });
        let carried = carry_forward_sync_deletions(
            &merged_payload,
            &[&with_dels_a],
            2000,
            Some("dev-a"),
        );
        let meta = carried.sync_meta.expect("sync_meta should retain surviving deletion");
        assert!(meta.deletions.iter().any(|d| d.id == "h-gone"));
        assert!(!meta.deletions.iter().any(|d| d.id == "h-recreated"));
    }
}
