use super::*;
const CREATE: &str = "vault_hosts_create";
const EDIT: &str = "vault_hosts_update";
const DELETE: &str = "vault_hosts_delete";
fn sample() -> SyncPayload {
    let mut p = SyncPayload::default();
    for name in ["gw", "web"] {
        p.hosts.push(Host {
            id: name.into(),
            label: name.into(),
            hostname: name.into(),
            port: Some(22),
            ..Default::default()
        });
    }
    p
}
fn reject(p: &mut SyncPayload, tool: &str, args: Value, expected: &str) {
    let before = p.clone();
    let error = apply(p, tool, &args).err().expect("invalid patch accepted");
    assert!(error.contains(expected), "{error}");
    assert!(p == &before);
}
#[test]
fn previews_are_ephemeral_and_actual_merge_uses_only_preexisting_sessions() {
    let mut p = sample();
    let rows = json!([
        {"hostname":"GW","keyPath":"/skip","passphrase":"fixture-skip"},
        {"name":" Web ","ip":"gw","group":" Ops // West ","keypath":"/add","passphrase":"fixture-add","tags":"a;b，b"},
        {"host":"gw","group":"Ops/West","tags":"[\"tag\",1]"},
        {"hostname":"bad host"},null,{"host":"rd","protocol":"rdp","password":"fixture-password"}
    ]);
    let preview = apply(
        &mut p,
        CREATE,
        &json!({"hosts":rows.to_string(),"dryRun":"YES"}),
    )
    .unwrap();
    assert!(!preview.changed && preview.passphrases.is_empty());
    assert_eq!(p.hosts.len(), 2);
    assert_eq!(preview.reply["validCount"], 4);
    assert!(!preview.reply.to_string().contains("fixture"));
    let saved = apply(&mut p, CREATE, &json!({"hosts":rows})).unwrap();
    assert_eq!(saved.reply["issues"][0]["index"], 3);
    assert_eq!(saved.reply["skippedExistingCount"], 1);
    assert_eq!(saved.reply["addedCount"], 3);
    assert_eq!(
        saved.passphrases,
        vec![("/add".into(), "fixture-add".into())]
    );
    assert_eq!(p.custom_groups, ["Ops/West"]);
    assert_eq!(p.hosts[2].tags, ["a", "b"]);
    assert_eq!(p.hosts[3].tags, ["tag", "1"]);
    assert_eq!(p.hosts[4].port, Some(3389));
    assert_eq!(p.hosts[4].auth_method, Some(HostAuthMethod::Password));
    assert!(!saved.reply.to_string().contains("fixture"));
}
#[test]
fn invalid_updates_do_not_modify_the_draft_or_detach_credentials() {
    let mut p = sample();
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","name":"x","passphrase":"bad"}),
        "keyPath",
    );
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","host":"foo\n"}),
        "line breaks",
    );
    reject(&mut p, EDIT, json!({"hostId":"gw","port":"+22"}), "integer");
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","password":"bad","savePassword":false}),
        "not to save",
    );
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","unknown":"x"}),
        "At least one",
    );
    reject(&mut p, CREATE, json!({"hosts":"["}), "JSON array string");
}
#[test]
fn group_overrides_and_jump_references_block_incompatible_changes() {
    let mut p = sample();
    p.group_configs.push(
        serde_json::from_value(
            json!({"path":"Team","hostChain":{"hostIds":["gw"]},"moshEnabled":true}),
        )
        .unwrap(),
    );
    reject(&mut p, DELETE, json!({"hostId":"gw"}), "group jump");
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","protocol":"telnet"}),
        "group jump",
    );
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"web","group":"Team","moshEnabled":true,"etEnabled":true}),
        "both",
    );
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","group":"Team"}),
        "itself",
    );
    // Enabling ET alone explicitly turns off inherited Mosh.
    apply(
        &mut p,
        EDIT,
        &json!({"hostId":"web","group":"Team","etEnabled":true}),
    )
    .unwrap();
    let h = effective(&p, &p.hosts[1]);
    assert_eq!((h.et_enabled, h.mosh_enabled), (Some(true), Some(false)));
    p.group_configs.clear();
    apply(&mut p, EDIT, &json!({"hostId":"web","jumpHostIds":["gw"]})).unwrap();
    reject(&mut p, DELETE, json!({"hostId":"gw"}), "jump host");
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","protocol":"rdp"}),
        "SSH connection",
    );
}
#[test]
fn managed_groups_check_referenced_jump_values_and_normalize_aliases() {
    let mut p = sample();
    p.extras.insert(
        "managedSources".into(),
        json!([{"type":"ssh_config","id":"local","groupName":"Managed"}]),
    );
    apply(
        &mut p,
        EDIT,
        &json!({"hostId":"web","label":"My Web","group":"Managed/West","jumpHostIds":["gw"]}),
    )
    .unwrap();
    assert_eq!(p.hosts[1].label, "MyWeb");
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","hostname":"someone@host"}),
        "unsafe",
    );
    reject(
        &mut p,
        EDIT,
        json!({"hostId":"gw","username":"foo,bar"}),
        "unsafe",
    );
}
#[test]
fn detaching_password_identity_requests_only_the_selected_secret() {
    let mut p = sample();
    p.identities.push(serde_json::from_value(json!({"id":"i","label":"login","username":"alice","authMethod":"password","created":0})).unwrap());
    let result = apply(
        &mut p,
        EDIT,
        &json!({"hostId":"web","identityId":"i","username":"bob"}),
    )
    .unwrap();
    assert_eq!(result.copy_identity_password.as_deref(), Some("i"));
    assert_eq!(p.hosts[1].identity_id.as_deref(), Some(""));
    assert_eq!(p.hosts[1].username, "bob");
    let result = apply(
        &mut p,
        EDIT,
        &json!({"hostId":"web","identityId":"i","username":"bob","password":""}),
    )
    .unwrap();
    assert_eq!(result.copy_identity_password, None);
    assert_eq!(p.hosts[1].save_password, Some(false));
}
