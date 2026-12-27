use super::*;

#[test]
fn mode_edits_require_the_shown_revision_and_revoke_clears_grants() {
    let mut panel = PluginPermissionPanel::new();
    panel.set_clock(1_700_000_000_000);
    panel.sync_package(
        "com.example.tool",
        "1.2.0",
        true,
        &["terminal.read".into(), "sftp.write".into()],
    );
    panel.grant(
        "com.example.tool",
        "terminal.read",
        "session:1",
        "session",
        Some("session-1".into()),
        Some("1.2.0".into()),
    );
    panel.grant(
        "com.example.tool",
        "sftp.write",
        "secret-token",
        "always",
        None,
        Some("0.9.0".into()),
    );
    let snap = panel.snapshot("com.example.tool", Some("1.2.0")).unwrap();
    assert_eq!(snap.policy_revision, "1");
    assert_eq!(snap.grants.len(), 2);
    assert!(snap
        .grants
        .iter()
        .any(|grant| grant.scope == "always" && !grant.matches_current_activation));
    assert!(snap
        .grants
        .iter()
        .any(|grant| grant.matches_current_activation && grant.session_id.as_deref() == Some("session-1")));
    assert!(panel
        .set_mode("com.example.tool", "terminal.read", "allow", "0")
        .unwrap_err()
        .contains("refresh"));
    panel
        .set_mode(
            "com.example.tool",
            "terminal.read",
            "deny",
            &snap.policy_revision,
        )
        .unwrap();
    let changed = panel.snapshot("com.example.tool", Some("0.1.0")).unwrap();
    assert_eq!(changed.policy_revision, "2");
    assert!(changed
        .policies
        .iter()
        .any(|policy| policy.permission == "terminal.read" && policy.mode == "deny"));
    assert!(changed
        .grants
        .iter()
        .all(|grant| !grant.matches_current_activation));
    assert!(changed
        .audit
        .iter()
        .any(|entry| entry.event == "mode" && entry.mode.as_deref() == Some("deny")));
    panel.revoke("com.example.tool").unwrap();
    let cleared = panel.snapshot("com.example.tool", Some("1.2.0")).unwrap();
    assert!(cleared.grants.is_empty());
    assert!(cleared.audit.iter().any(|entry| entry.event == "revoke"));
    assert!(panel.snapshot("missing", None).is_err());
}

#[test]
fn audit_projection_drops_reasons_and_unknown_actions() {
    let mut panel = PluginPermissionPanel::new();
    panel.sync_package("com.example.tool", "1", true, &["network.fetch".into()]);
    panel.push_audit(
        "com.example.tool",
        "decision",
        serde_json::json!({
            "permission": "network.fetch",
            "mode": "ask",
            "action": "not-a-real-action",
            "reason": "user typed a password",
            "operationId": "op-1"
        }),
    );
    let snap = panel.snapshot("com.example.tool", Some("1")).unwrap();
    let entry = snap.audit.last().unwrap();
    assert_eq!(entry.permission.as_deref(), Some("network.fetch"));
    assert!(entry.action.is_none());
    let rendered = format!("{entry:?}");
    assert!(!rendered.contains("password"));
    assert!(!rendered.contains("op-1"));
}

#[test]
fn audit_log_caps_at_100_entries_and_round_trips_json() {
    let mut panel = PluginPermissionPanel::new();
    panel.sync_package("com.example.cap", "1.0.0", true, &["vault.hostExec".into()]);
    for i in 0..135i64 {
        panel.set_clock(1_700_000_000_000 + i);
        panel.record_audit(
            "com.example.cap",
            "rpc",
            serde_json::json!({
                "permission": "vault.hostExec",
                "mode": "allow",
                "action": "allowed",
                "secret": "never-persist"
            }),
        );
    }
    let exported = panel.export_audit("com.example.cap");
    assert_eq!(exported.len(), AUDIT_LIMIT);
    assert_eq!(exported.first().unwrap().created_at, 1_700_000_000_035);
    assert_eq!(exported.last().unwrap().created_at, 1_700_000_000_134);

    let json = panel.audit_file_json("com.example.cap").unwrap();
    assert!(!json.contains("never-persist"));

    let mut reloaded = PluginPermissionPanel::new();
    let count = reloaded
        .load_audit_file_json("com.example.cap", &json)
        .unwrap();
    assert_eq!(count, AUDIT_LIMIT);
    reloaded.sync_package("com.example.cap", "1.0.0", true, &["vault.hostExec".into()]);
    let snap = reloaded.snapshot("com.example.cap", Some("1.0.0")).unwrap();
    assert_eq!(snap.audit.len(), AUDIT_LIMIT);
    assert_eq!(snap.audit.first().unwrap().created_at, 1_700_000_000_035);
    assert_eq!(snap.audit.last().unwrap().created_at, 1_700_000_000_134);
}
