use super::*;

fn sample() -> SyncPayload {
    let mut p = SyncPayload::default();
    p.custom_groups = ["Ops", "Ops/West", "Other"].map(str::to_owned).into();
    p.hosts.push(Host {
        id: "gw".into(),
        label: "Gateway".into(),
        hostname: "demo.invalid".into(),
        group: Some("Ops/West".into()),
        ..Default::default()
    });
    p.snippets.push(
        serde_json::from_value(
            json!({"id":"s","label":"test","command":"ok","targetGroups":["Ops/West"]}),
        )
        .unwrap(),
    );
    p
}
fn config(p: &mut SyncPayload, v: Value) {
    p.group_configs.push(serde_json::from_value(v).unwrap())
}
fn call(p: &mut SyncPayload, action: &str, args: Value) -> Value {
    apply_catalog_tool(p, &format!("vault_groups_{action}"), &args).unwrap()
}
fn rejected(p: &mut SyncPayload, action: &str, args: Value, reason: &str) {
    let before = p.clone();
    let reply = call(p, action, args);
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply["error"].as_str().unwrap().contains(reason), "{reply}");
    assert!(p == &before, "rejected edit changed vault state");
}

#[test]
fn paths_remap_whole_subtree_in_order_and_detect_descendant_collisions() {
    let mut p = sample();
    p.extras.insert(
        "managedSources".into(),
        json!([{"id":"managed","groupName":"Ops/West"}]),
    );
    config(&mut p, json!({"path":"Ops/West","port":1200}));
    config(&mut p, json!({"path":"Taken/West"}));
    rejected(&mut p, "create", json!({"path":"Ops"}), "already exists");
    rejected(&mut p, "update", json!({"path":"Missing"}), "was not found");
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops","newPath":"Ops/Nested"}),
        "inside itself",
    );
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops","newPath":"Taken"}),
        "Taken/West",
    );
    let r = call(
        &mut p,
        "update",
        json!({"path":" / Ops /","newPath":" Live \\ Blue "}),
    );
    assert_eq!(r["group"]["path"], "Live/Blue", "{r}");
    assert_eq!(p.custom_groups, ["Live/Blue", "Live/Blue/West", "Other"]);
    assert_eq!(p.hosts[0].group.as_deref(), Some("Live/Blue/West"));
    assert_eq!(p.group_configs[0].path, "Live/Blue/West");
    assert_eq!(p.extras["managedSources"][0]["groupName"], "Live/Blue/West");
    assert_eq!(
        p.snippets[0].target_groups,
        Some(vec!["Live/Blue/West".into()])
    );
    rejected(
        &mut p,
        "delete",
        json!({"path":"Live/Blue"}),
        "Managed groups",
    );
}

#[test]
fn direct_proxy_identity_and_environment_patch_do_not_expose_saved_secrets() {
    let mut p = sample();
    config(
        &mut p,
        json!({"path":"Ops","username":"old","identityId":"i","password":"sealed","savePassword":true,"identityFileId":"file","proxyProfileId":"p"}),
    );
    let r = call(
        &mut p,
        "update",
        json!({"path":"Ops","defaults":{"username":"new","directProxy":"yes","etPort":"9876","environmentVariables":{"TOKEN":"secret"},"startupCommand":"sensitive"}}),
    );
    assert_eq!(
        r["group"],
        json!({"path":"Ops","username":"new","identityId":"","directProxy":true,"etPort":9876}),
        "{r}"
    );
    let g = &p.group_configs[0];
    assert!(g.password.is_none() && g.identity_file_id.is_none() && g.proxy_profile_id.is_none());
    assert_eq!(g.environment_variables.as_ref().unwrap()[0].value, "secret");
    let r = call(
        &mut p,
        "update",
        json!({"path":"Ops","defaults":r#"{"directProxy":false,"proxyProfileId":""}"#}),
    );
    assert!(r["group"].get("directProxy").is_none());
    assert!(p.group_configs[0].direct_proxy.is_none());
    for (defaults, reason) in [
        (json!({"identityId":"unknown"}), "Identity"),
        (json!({"proxyProfileId":"unknown"}), "Proxy profile"),
        (
            json!({"directProxy":true,"proxyProfileId":"p"}),
            "cannot both",
        ),
        (json!({"jumpHostIds":["gw","gw"]}), "duplicates"),
        (json!({"jumpHostIds":"[\"missing\"]"}), "not found"),
        (json!({"etPort":65536}), "between"),
        (json!({"moshEnabled":true,"etEnabled":true}), "cannot both"),
        (json!("bad"), "valid JSON object"),
    ] {
        rejected(
            &mut p,
            "update",
            json!({"path":"Ops","defaults":defaults}),
            reason,
        );
    }
}

#[test]
fn reject_only_new_inherited_transport_and_jump_errors() {
    let mut p = sample();
    config(
        &mut p,
        json!({"path":"Other","protocol":"telnet","moshEnabled":true}),
    );
    config(&mut p, json!({"path":"Ops","etEnabled":true}));
    let ok = call(
        &mut p,
        "update",
        json!({"path":"Ops/West","defaults":{"username":"prod"}}),
    );
    assert_eq!(ok["ok"], true, "{ok}");
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops/West","defaults":{"moshEnabled":true}}),
        "incompatible inherited",
    );
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops","defaults":{"jumpHostIds":["gw"]}}),
        "itself",
    );
    config(
        &mut p,
        json!({"path":"Empty","hostChain":{"hostIds":["gw"]}}),
    );
    config(&mut p, json!({"path":"Telnet","protocol":"telnet"}));
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops/West","newPath":"Telnet/Child"}),
        "must keep an SSH",
    );
    rejected(
        &mut p,
        "update",
        json!({"path":"Ops/West","newPath":"Telnet/Child","defaults":{"jumpHostIds":["gw"]}}),
        "does not support SSH",
    );
    rejected(
        &mut p,
        "delete",
        json!({"path":"Ops","deleteHosts":"yes"}),
        "still used as a group jump host",
    );
}

#[test]
fn delete_keeps_inherited_ownership_and_never_broadens_script_scope() {
    let mut p = sample();
    p.extras.insert(
        "managedSources".into(),
        json!([{"id":"m","groupName":"Ops"}]),
    );
    p.hosts[0].managed_source_id = Some("m".into());
    let r = call(&mut p, "delete", json!({"path":"Ops/West"}));
    assert_eq!(r["deletedHosts"], false, "{r}");
    assert!(p.hosts[0].group.is_none());
    assert_eq!(p.hosts[0].managed_source_id.as_deref(), Some("m"));
    assert_eq!(p.snippets[0].target_groups, Some(vec![]));
    let mut p = sample();
    rejected(
        &mut p,
        "delete",
        json!({"path":"Ops","deleteHosts":1}),
        "true or false",
    );
    p.hosts.push(Host {
        id: "other".into(),
        host_chain: Some(HostChainConfig {
            host_ids: vec!["gw".into()],
            extras: Default::default(),
        }),
        ..Default::default()
    });
    rejected(
        &mut p,
        "delete",
        json!({"path":"Ops","deleteHosts":true}),
        "not found",
    );
    p.hosts.pop();
    let r = call(&mut p, "delete", json!({"path":"Ops","deleteHosts":"true"}));
    assert_eq!(r["deletedHosts"], true);
    assert!(p.hosts.is_empty());
}
