use super::*;

#[test]
fn terminal_os_uses_system_facts_and_explicit_overrides() {
    let mut host = Host {
        hostname: "localhost".into(),
        os: "linux".into(),
        distro_mode: Some("manual".into()),
        manual_distro: Some("ubuntu".into()),
        ..Host::default()
    };
    assert_eq!(resolve_host_os(&host), "unknown");

    host.distro = Some("debian".into());
    assert_eq!(resolve_host_os(&host), "linux");
    host.distro = Some("freebsd".into());
    assert_eq!(resolve_host_os(&host), "freebsd");
    host.device_type = Some("network".into());
    assert_eq!(resolve_host_os(&host), "unknown");

    host.os = "windows".into();
    assert_eq!(resolve_host_os(&host), "windows");
    host.os_override = Some("auto".into());
    assert_eq!(resolve_host_os(&host), "unknown");
    host.os_override = Some("macos".into());
    assert_eq!(resolve_host_os(&host), "macos");
    host.os_override = Some("unknown".into());
    assert_eq!(resolve_host_os(&host), "unknown");

    host.protocol = Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local));
    assert_eq!(resolve_host_os(&host), "windows");
}
use crate::models::{HostChainConfig, ProxyConfig, ProxyType, SyncPayload};
use std::collections::HashSet;

#[test]
fn openvpn_group_route_round_trips_and_allows_explicit_direct_override() {
    let payload: SyncPayload = serde_json::from_value(serde_json::json!({
        "proxyProfiles": [{"id":"vpn", "label":"Office", "createdAt":1,
            "config":{"type":"openvpn","host":"local-reference","port":0}}],
        "groupConfigs": [{"path":"prod","proxyProfileId":"vpn"}]
    })).unwrap();
    let payload: SyncPayload = serde_json::from_value(serde_json::to_value(payload).unwrap()).unwrap();
    assert_eq!(payload.proxy_profiles[0].config.kind, ProxyType::OpenVpn);
    let resolve = |h: &Host| resolve_connection_host(h, &payload.group_configs, None, &payload.proxy_profiles);
    let mut host = Host { group: Some("prod/web".into()), ..Default::default() };
    assert_eq!(resolve(&host).proxy_profile_id.as_deref(), Some("vpn"));
    host.direct_proxy = Some(true);
    assert!(resolve(&host).proxy_profile_id.is_none());
}

#[test]
fn resolve_effective_host_filters_stale_proxy_profile_ids() {
    let parent_inline = ProxyConfig {
        kind: ProxyType::Http,
        host: "parent-proxy.example".into(),
        port: 3128,
        command: None,
        username: None,
        password: None,
        identity_id: None,
        extras: Default::default(),
    };
    let groups = vec![
        GroupConfig {
            path: "Prod".into(),
            proxy_config: Some(parent_inline.clone()),
            ..Default::default()
        },
        GroupConfig {
            path: "Prod/Web".into(),
            proxy_profile_id: Some("deleted-profile".into()),
            ..Default::default()
        },
    ];
    let host = Host {
        id: "h1".into(),
        label: "Web".into(),
        hostname: "10.0.0.1".into(),
        group: Some("Prod/Web".into()),
        ..Default::default()
    };
    let valid = HashSet::from(["live-profile".to_string()]);
    // Stale child group proxyProfileId blocks parent inline proxy fallback (`domain/groupConfig.ts:200-207`).
    let effective = resolve_effective_host_with_profiles(
        &host,
        &groups,
        Some("deleted-global"),
        Some(&valid),
    );
    assert_eq!(effective.effective_proxy, None);

    // Valid global default applies when neither host nor group sets a proxy.
    let ungrouped = Host {
        id: "h2".into(),
        label: "Standalone".into(),
        hostname: "10.0.0.2".into(),
        ..Default::default()
    };
    let with_global = resolve_effective_host_with_profiles(
        &ungrouped,
        &groups,
        Some("live-profile"),
        Some(&valid),
    );
    assert_eq!(
        with_global.effective_proxy,
        Some(ProxySelection::Profile("live-profile".into()))
    );
    let with_stale_global = resolve_effective_host_with_profiles(
        &ungrouped,
        &groups,
        Some("deleted-global"),
        Some(&valid),
    );
    assert_eq!(with_stale_global.effective_proxy, None);
}

#[test]
fn connection_route_retains_a_missing_profile_but_ignores_a_stale_global_default() {
    let groups: Vec<GroupConfig> = serde_json::from_value(serde_json::json!([
        {"path":"prod","proxyConfig":{"type":"http","host":"parent.invalid","port":3128}},
        {"path":"prod/web","proxyProfileId":"deleted"}
    ])).unwrap();
    let profiles = serde_json::from_value::<Vec<crate::models::ProxyProfile>>(serde_json::json!([
        {"id":"live","label":"Default","createdAt":1,
         "config":{"type":"socks5","host":"live.invalid","port":1080}}
    ])).unwrap();
    let resolve = |host: &Host| resolve_connection_host(host, &groups, Some("live"), &profiles);
    let mut host = Host::default();
    assert_eq!(resolve(&host).proxy_profile_id.as_deref(), Some("live"));
    assert_eq!(
        resolve_connection_host(&host, &groups, Some("deleted"), &profiles).direct_proxy,
        Some(true),
    );
    host.group = Some("prod/web".into());
    let inherited = resolve(&host);
    assert_eq!(inherited.proxy_profile_id.as_deref(), Some("deleted"));
    assert!(inherited.proxy_config.is_none());
    assert_ne!(inherited.direct_proxy, Some(true));
    host.proxy_profile_id = Some("host-missing".into());
    assert_eq!(resolve(&host).proxy_profile_id.as_deref(), Some("host-missing"));
    host.proxy_profile_id = Some("live".into());
    assert_eq!(resolve(&host).proxy_profile_id.as_deref(), Some("live"));
    host.proxy_profile_id = None;
    host.proxy_config = groups[0].proxy_config.clone();
    assert_eq!(resolve(&host).proxy_config, groups[0].proxy_config);
    host.direct_proxy = Some(true);
    let direct = resolve(&host);
    assert!(direct.proxy_config.is_none() && direct.proxy_profile_id.is_none());
    assert_eq!(direct.direct_proxy, Some(true));
}

#[test]
fn prune_jump_references_clears_removed_hosts_from_hosts_and_group_configs() {
    let mut payload = SyncPayload::default();
    payload.hosts.push(Host {
        id: "target".into(),
        host_chain: Some(HostChainConfig {
            host_ids: vec!["bastion-1".into(), "bastion-2".into()],
            ..Default::default()
        }),
        ..Default::default()
    });
    payload.group_configs.push(GroupConfig {
        path: "Prod".into(),
        host_chain: Some(HostChainConfig {
            host_ids: vec!["bastion-1".into()],
            ..Default::default()
        }),
        ..Default::default()
    });
    let removed = BTreeSet::from(["bastion-1".to_string()]);
    assert!(prune_vault_jump_host_references(&mut payload, &removed));
    assert!(!prune_vault_jump_host_references(&mut payload, &removed));
    assert_eq!(
        payload.hosts[0].host_chain.as_ref().unwrap().host_ids,
        vec!["bastion-2".to_string()]
    );
    assert!(payload.group_configs[0]
        .host_chain
        .as_ref()
        .unwrap()
        .host_ids
        .is_empty());
}

#[test]
fn snippet_target_group_mutations_and_vault_group_deletion_match_official() {
    let mut snippets: Vec<crate::models::Snippet> = vec![
        serde_json::from_value(serde_json::json!({
            "id": "s1",
            "label": "Scoped",
            "command": "echo hi",
            "targetGroups": ["Prod\\Web", "Prod/Web/API", "Staging"]
        }))
        .unwrap(),
        serde_json::from_value(serde_json::json!({
            "id": "s2",
            "label": "OnlyProd",
            "command": "echo p",
            "targetGroups": ["Prod/Web"]
        }))
        .unwrap(),
        serde_json::from_value(serde_json::json!({
            "id": "s3",
            "label": "Unscoped",
            "command": "echo all"
        }))
        .unwrap(),
    ];

    assert!(remap_snippet_target_group_paths(&mut snippets, "Prod/Web", "Staging"));
    assert_eq!(
        snippets[0].target_groups.as_deref(),
        Some(&["Staging".to_string(), "Staging/API".to_string()][..])
    );
    assert_eq!(
        snippets[1].target_groups.as_deref(),
        Some(&["Staging".to_string()][..])
    );
    assert_eq!(snippets[2].target_groups, None);

    // Removing Staging preserves explicit Some([]) on s2 while keeping s3 as None
    assert!(remove_snippet_target_group_paths(
        &mut snippets,
        &["Staging".to_string()]
    ));
    assert_eq!(snippets[0].target_groups.as_deref(), Some(&[][..]));
    assert_eq!(snippets[1].target_groups.as_deref(), Some(&[][..]));
    assert_eq!(snippets[2].target_groups, None);

    // Vault group deletion (`domain/vaultGroupDeletion.test.ts`)
    let hosts = vec![
        Host {
            id: "h-managed-removed".into(),
            group: Some("Cloud/AWS".into()),
            managed_source_id: Some("ms-1".into()),
            ..Default::default()
        },
        Host {
            id: "h-plain".into(),
            group: Some("Team/Sub".into()),
            ..Default::default()
        },
        Host {
            id: "h-retained-parent".into(),
            group: Some("Parent/Child".into()),
            managed_source_id: Some("ms-parent".into()),
            ..Default::default()
        },
    ];
    let res = build_vault_group_deletion(
        &[
            "Cloud".into(),
            "Cloud/AWS".into(),
            "Team".into(),
            "Parent/Child".into(),
        ],
        false,
        &["Cloud".into(), "Cloud/AWS".into(), "Team/Sub".into(), "Parent".into(), "Parent/Child".into()],
        &hosts,
        &[
            GroupConfig { path: "Cloud/AWS".into(), ..Default::default() },
            GroupConfig { path: "Parent".into(), ..Default::default() },
        ],
        &[
            ("ms-1".into(), "Cloud/AWS".into()),
            ("ms-parent".into(), "Parent".into()),
        ],
    );
    assert_eq!(res.selected_roots, vec!["Team", "Cloud", "Parent/Child"]);
    assert_eq!(res.removed_managed_source_ids, vec!["ms-1"]);
    assert!(res.removed_host_ids.contains("h-managed-removed"));
    assert_eq!(res.hosts.len(), 2);
    assert_eq!(res.hosts[0].id, "h-plain");
    assert_eq!(res.hosts[0].group, None);
    assert_eq!(res.hosts[1].id, "h-retained-parent");
    assert_eq!(res.hosts[1].group, None);
    assert_eq!(res.hosts[1].managed_source_id.as_deref(), Some("ms-parent"));
    assert_eq!(res.custom_groups, vec!["Parent"]);
    assert_eq!(res.group_configs.len(), 1);

    // Host delete jump-reference guard (`10a-329`)
    let bastion = Host { id: "jump-1".into(), label: "Bastion".into(), ..Default::default() };
    let app = Host {
        id: "app-1".into(),
        label: "App".into(),
        group: Some("Prod".into()),
        ..Default::default()
    };
    let gc = GroupConfig {
        path: "Prod".into(),
        host_chain: Some(HostChainConfig { host_ids: vec!["jump-1".into()], ..Default::default() }),
        ..Default::default()
    };
    assert!(find_host_delete_jump_reference_error(&[bastion.clone(), app.clone()], &[gc], "jump-1").is_some());
    assert!(find_host_delete_jump_reference_error(&[bastion, app], &[], "jump-1").is_none());
}

#[test]
fn group_proxy_layers_replace_routes_and_do_not_inherit_notes() {
    let parent = GroupConfig {
        path: "A".into(),
        notes: Some("parent only".into()),
        proxy_config: Some(serde_json::from_value(serde_json::json!({
            "type":"http", "host":"p.test", "port":80, "username":"u", "password":"synthetic"
        })).unwrap()),
        ..Default::default()
    };
    let direct = GroupConfig {
        path: "A/B".into(),
        direct_proxy: Some(true),
        proxy_profile_id: Some("leftover".into()),
        ..Default::default()
    };
    let named = GroupConfig {
        path: "A/B/C".into(),
        proxy_profile_id: Some("named".into()),
        ..Default::default()
    };
    let groups = [parent, direct, named];
    let child = inherited_group_config("A/B", &groups);
    assert_eq!(child.direct_proxy, Some(true));
    assert!(child.notes.is_none());
    assert!(child.proxy_profile_id.is_none());
    assert!(child.proxy_config.is_none());
    let grandchild = inherited_group_config("A/B/C", &groups);
    assert!(grandchild.direct_proxy.is_none());
    assert_eq!(grandchild.proxy_profile_id.as_deref(), Some("named"));
    assert!(grandchild.proxy_config.is_none());
    let host = Host { group: Some("A/B".into()), ..Default::default() };
    let effective = resolve_effective_host(&host, &groups, Some("global"));
    assert_eq!(effective.host.direct_proxy, Some(true));
    assert!(effective.effective_proxy.is_none());
    assert!(host.direct_proxy.is_none());
    assert!(groups[0].proxy_config.is_some());
}

#[test]
fn group_proxy_empty_profile_resets_route_without_reviving_parent_credentials() {
    use serde_json::json;
    let profile = |id: &str| Some(ProxySelection::Profile(id.to_owned()));
    let inline = json!({"proxyConfig":{"type":"http","host":"p.test","port":80}});
    let direct = json!({"directProxy":true});
    let empty = json!({"proxyProfileId":""});
    let off = json!({"directProxy":false});
    let cases = [
        (inline.clone(), empty.clone(), json!({}), profile("global"), false),
        (direct.clone(), empty.clone(), json!({}), profile("global"), false),
        (inline, json!({}), empty.clone(), profile("global"), false),
        (direct.clone(), json!({}), empty.clone(), None, true),
        (json!({"proxyProfileId":"named"}), json!({}), empty, profile("named"), false),
        (direct.clone(), json!({}), off.clone(), profile("global"), false),
        (direct, off, json!({}), None, true),
    ];
    for (mut parent, mut child, fields, expected, is_direct) in cases {
        parent["path"] = "A".into();
        child["path"] = "A/B".into();
        let groups: Vec<GroupConfig> = serde_json::from_value(json!([parent, child])).unwrap();
        let mut base = serde_json::to_value(Host::default()).unwrap();
        base["group"] = "A/B".into();
        base.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        let host: Host = serde_json::from_value(base).unwrap();
        let result = resolve_effective_host(&host, &groups, Some(" global "));
        assert_eq!(result.effective_proxy, expected, "{parent} {child} {fields}");
        assert_eq!(result.host.direct_proxy == Some(true), is_direct);
        assert!(result.host.proxy_config.is_none());
    }
}

#[test]
fn group_rename_preserves_stored_order_and_exact_descendant_suffixes() {
    let mut paths = ["Zulu", "Prod", "Prod/  Lab ", " Prod", "ProdX", "Alpha", "Zulu"]
        .map(String::from)
        .to_vec();
    let mut hosts = paths
        .iter()
        .map(|path| Host {
            group: Some(path.clone()),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut configs = paths
        .iter()
        .map(|path| GroupConfig {
            path: path.clone(),
            ..Default::default()
        })
        .collect::<Vec<_>>();

    rename_group_path(&mut hosts, &mut paths, &mut configs, "Prod", "Ops");
    let expected = ["Zulu", "Ops", "Ops/  Lab ", " Prod", "ProdX", "Alpha", "Zulu"];
    assert_eq!(paths, expected[..6]);
    for ((host, config), path) in hosts.iter().zip(&configs).zip(expected) {
        assert_eq!(host.group.as_deref(), Some(path));
        assert_eq!(config.path, path);
    }
}
