use netcatty_transport::ai::approval_gate::{ApprovalGate, ApprovalRequest};
use netcatty_transport::ai::permission_grants::*;

fn granted(host: &str) -> bool {
    ApprovalGate::is_granted_by_rules(&ApprovalRequest {
        tool_call_id: "check".into(),
        tool_name: "terminal_execute".into(),
        args: serde_json::json!({"hostId": host, "sessionId": "test", "command": "echo hello"}),
        chat_session_id: None,
        capability_id: Some("terminal.execute".into()),
        source: None,
        item_id: None,
        allow_session: None,
        interaction_kind: None,
        target: None,
    })
}

#[test]
fn grant_storage_commits_before_publishing() {
    let dir = tempfile::tempdir().unwrap();
    configure_permission_grants_dir(Some(dir.path().to_owned()));
    let path = permission_grants_file_path(dir.path());
    let add = |i| {
        let mut rule = new_grant_rule("terminal.execute", 123);
        rule.session_pattern = format!("host:{i}");
        add_permission_grant_to_dir(None, rule);
    };
    add(0);
    assert_eq!(get_active_permission_grants().len(), 1);
    assert!(granted("0"));
    assert!(!granted("1"));
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    add(1);
    let after_failure = get_active_permission_grants().len();
    assert_eq!(read_permission_grants_file(&path).len(), 1);
    std::fs::remove_dir(&tmp).unwrap();
    std::fs::remove_file(&path).unwrap();
    let after_delete = granted("0");

    let start = std::sync::Barrier::new(16);
    std::thread::scope(|scope| {
        for i in 0..16 {
            let start = &start;
            scope.spawn(move || {
                start.wait();
                add(i);
            });
        }
    });
    let disk = read_permission_grants_file(&path);
    assert_eq!((after_failure, after_delete, disk.len()), (1, false, 16));
    assert_eq!(disk, get_active_permission_grants());
    for i in 0..16 {
        assert!(
            disk.iter()
                .any(|r| r.session_pattern == format!("host:{i}"))
        );
    }

    let mut stale = disk.clone();
    stale[0].session_pattern = "host:x".into();
    let conflict = save_permission_grants_if_unchanged(&path, &stale, &[]).unwrap_err();
    assert_eq!(conflict.kind(), std::io::ErrorKind::WouldBlock);
    std::fs::create_dir(&tmp).unwrap();
    assert!(save_permission_grants_if_unchanged(&path, &disk, &[]).is_err());
    assert_eq!(disk, get_active_permission_grants());
    assert_eq!(disk, read_permission_grants_file(&path));
    std::fs::remove_dir(tmp).unwrap();
    save_permission_grants_if_unchanged(&path, &disk, &[]).unwrap();
    assert!(get_active_permission_grants().is_empty());
    assert!(!granted("0"));

    let legacy_path = permission_grants_file_path(&dir.path().join("legacy"));
    migrate_legacy_grants(&legacy_path, &disk).unwrap();
    assert_eq!(read_permission_grants_file(&legacy_path), disk);
    std::fs::remove_file(&legacy_path).unwrap();
    migrate_legacy_grants(&legacy_path, &disk).unwrap();
    assert!(!legacy_path.exists());
}
