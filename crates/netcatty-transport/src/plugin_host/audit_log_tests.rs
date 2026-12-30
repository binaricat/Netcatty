use super::*;

#[test]
fn audit_log_persists_latest_100_entries_across_reload() {
    let root = tempfile::tempdir().unwrap();
    let mut panel = PluginPermissionPanel::new();
    let id = "com.example.audit";
    panel.sync_package(id, "1.0.0", true, &["vault.hostExec".into()]);
    for i in 0..120i64 {
        panel.set_clock(1_700_000_000_000 + i);
        panel.record_audit(
            id,
            "rpc",
            json!({ "permission": "vault.hostExec", "mode": "allow", "action": "allowed" }),
        );
    }
    save_plugin_audit(root.path(), id, &panel).unwrap();

    let mut loaded = PluginPermissionPanel::new();
    load_all_plugin_audits(root.path(), &mut loaded);
    loaded.sync_package(id, "1.0.0", true, &["vault.hostExec".into()]);
    let snap = loaded.snapshot(id, Some("1.0.0")).unwrap();
    assert_eq!(snap.audit.len(), 100);
    assert_eq!(snap.audit.first().unwrap().created_at, 1_700_000_000_020);
    assert_eq!(snap.audit.last().unwrap().created_at, 1_700_000_000_119);
}

#[test]
fn plugin_log_writer_respects_toggle_level_redaction_and_clear() {
    let root = tempfile::tempdir().unwrap();
    let writer = PluginLogWriter::new(root.path());
    // Disabled by default: writes nothing
    writer.write_host_audit("com.example.a", "revoke", None, None, None);
    assert_eq!(writer.status().file_count, 0);

    // Enable at Warn level
    writer.configure(true, "Warn");
    writer.write_plugin_message("com.example.a", "debug", "ignored debug");
    writer.write_plugin_message("com.example.a", "info", "ignored info");
    writer.write_plugin_message(
        "com.example.a",
        "warn",
        "auth failed Authorization: Bearer super-secret-token",
    );
    writer.write_host_audit(
        "com.example.a",
        "mode",
        Some("sftp.write"),
        Some("deny"),
        None,
    );

    let status = writer.status();
    assert!(status.enabled);
    assert_eq!(status.file_count, 1);
    assert!(status.bytes_on_disk > 0);
    let content = fs::read_to_string(writer.directory().join("plugin-host.jsonl")).unwrap();
    assert!(!content.contains("ignored debug"));
    assert!(!content.contains("ignored info"));
    assert!(!content.contains("super-secret-token"));
    assert!(content.contains("[REDACTED]"));
    assert!(content.contains("sftp.write"));

    let cleared = writer.clear().unwrap();
    assert_eq!(cleared.file_count, 0);
    assert_eq!(cleared.bytes_on_disk, 0);
}

#[test]
fn redact_plugin_text_redacts_every_secret_on_multi_secret_line_and_strips_bidi() {
    let line = "token=first-tok-111 password=second-pwd-222 api_key=sk_live_333 secret: \"quoted four\" Authorization: Bearer fifth-tok-555\u{202E}ok";
    let redacted = redact_plugin_text(line);
    for leaked in [
        "first-tok-111",
        "second-pwd-222",
        "sk_live_333",
        "quoted four",
        "fifth-tok-555",
    ] {
        assert!(
            !redacted.contains(leaked),
            "leaked secret {leaked:?} in {redacted:?}"
        );
    }
    assert!(redacted.matches("[REDACTED]").count() >= 5);
    assert!(!redacted.contains('\u{202E}'));
    assert!(redacted.contains("ok"));

    // PEM private key block is fully replaced
    assert_eq!(
        redact_plugin_text("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----"),
        "[REDACTED PRIVATE KEY]"
    );
}

#[test]
fn host_audit_hashes_target_ids_with_ephemeral_hmac_salt() {
    let root = tempfile::tempdir().unwrap();
    let writer_a = PluginLogWriter::new(root.path());
    let writer_b = PluginLogWriter::new(root.path());
    writer_a.configure(true, "Info");

    let secret_path = "/Users/alice/.ssh/prod_id_ed25519";
    writer_a.write_host_audit_with_targets(
        "com.example.fs",
        "filesystem.readFile",
        Some("filesystem.read"),
        Some("allow"),
        Some("allowed"),
        &[secret_path, "/etc/hosts"],
    );

    let raw = fs::read_to_string(writer_a.directory().join("plugin-host.jsonl")).unwrap();
    assert!(!raw.contains(secret_path));
    assert!(!raw.contains("/etc/hosts"));
    let parsed: Value = serde_json::from_str(raw.trim()).unwrap();
    assert_eq!(parsed["trust"], "host-observed");
    let targets = parsed["targetIds"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    let expected_a = writer_a.hash_target_id(secret_path);
    assert_eq!(targets[0].as_str().unwrap(), expected_a);
    assert_eq!(expected_a.len(), 64);
    // Ephemeral salt differs across restarts/instances
    assert_ne!(expected_a, writer_b.hash_target_id(secret_path));
}

#[test]
fn verbose_diagnostics_reset_to_false_on_restart_requiring_fresh_consent() {
    let root = tempfile::tempdir().unwrap();
    let first = PluginLogWriter::new(root.path());
    let st = first.configure_preferences(true, true).unwrap();
    assert!(st.enabled);
    assert!(st.verbose);
    first.write_plugin_diagnostic("com.example.diag", "debug", "diagnostic-one");
    let raw = fs::read_to_string(first.directory().join("plugin-host.jsonl")).unwrap();
    assert!(raw.contains("diagnostic-one"));

    // Persisted preferences file must NOT contain verbose=true
    let prefs_raw = fs::read_to_string(root.path().join("local-logging.json")).unwrap();
    assert!(prefs_raw.contains("saveToDisk"));
    assert!(!prefs_raw.contains("verbose"));

    // After restart, saveToDisk stays enabled, but verbose resets to false
    let restarted = PluginLogWriter::new(root.path());
    assert!(restarted.is_enabled());
    assert!(!restarted.is_verbose());
    restarted.write_plugin_diagnostic("com.example.diag", "debug", "should-be-dropped");
    let raw_after = fs::read_to_string(restarted.directory().join("plugin-host.jsonl")).unwrap();
    assert!(!raw_after.contains("should-be-dropped"));

    // Disabling saveToDisk also forces verbose=false
    let off = restarted.configure_preferences(false, true).unwrap();
    assert!(!off.enabled);
    assert!(!off.verbose);
}

#[test]
fn retention_days_pruning_and_export_logs_enforce_safety_guards() {
    let root = tempfile::tempdir().unwrap();
    let writer = PluginLogWriter::new(root.path());
    writer.set_retention_days(7).unwrap();
    let day0 = 1_700_000_000_000i64;
    writer.set_clock_for_test(Some(day0));
    writer.configure(true, "Info");
    writer.write_host_audit("com.example.a", "old_event", None, None, None);
    assert_eq!(writer.status().file_count, 1);

    // Export destination inside the log directory MUST be rejected
    let inside_dest = writer.directory().join("exported.jsonl");
    assert!(writer.export_logs(&inside_dest).is_err());

    // Valid export outside the log folder succeeds and includes retained records
    let outside_dir = tempfile::tempdir().unwrap();
    let outside_dest = outside_dir.path().join("export.jsonl");
    writer.export_logs(&outside_dest).unwrap();
    let exported = fs::read_to_string(&outside_dest).unwrap();
    assert!(exported.contains("old_event"));

    // Advance clock past 7-day retention -> prune removes expired log file
    writer.set_clock_for_test(Some(day0 + 8 * MILLIS_PER_DAY));
    let pruned = writer.prune().unwrap();
    assert_eq!(pruned.file_count, 0);
    assert_eq!(pruned.bytes_on_disk, 0);

    // Write fresh record at day 8, export succeeds with only the fresh record
    writer.write_host_audit("com.example.a", "fresh_event", None, None, None);
    let outside_dest2 = outside_dir.path().join("export2.jsonl");
    writer.export_logs(&outside_dest2).unwrap();
    let exported2 = fs::read_to_string(&outside_dest2).unwrap();
    assert!(!exported2.contains("old_event"));
    assert!(exported2.contains("fresh_event"));

    // Symlink in log directory refuses export
    #[cfg(unix)]
    {
        let decoy = outside_dir.path().join("decoy.txt");
        fs::write(&decoy, b"secret").unwrap();
        let rotated = writer.directory().join("plugin-host.1.jsonl");
        std::os::unix::fs::symlink(&decoy, &rotated).unwrap();
        let bad_export = outside_dir.path().join("export-bad.jsonl");
        assert!(writer.export_logs(&bad_export).is_err());
        assert!(!bad_export.exists());
        fs::remove_file(&rotated).unwrap();

        // Symlink as destination also rejected
        let link_dest = outside_dir.path().join("link-dest.jsonl");
        std::os::unix::fs::symlink(&decoy, &link_dest).unwrap();
        assert!(writer.export_logs(&link_dest).is_err());
    }
}
