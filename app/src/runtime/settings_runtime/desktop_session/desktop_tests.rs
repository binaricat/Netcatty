use super::*;

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn detached_import_keeps_the_layout_but_not_launch_authority_or_deleted_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut data: Value = serde_json::from_str(include_str!("../../electron/session-v1.json")).unwrap();
    data["sessions"][0]["hostId"] = json!("local-terminal");
    data["sessions"][0]["localShellArgs"] = json!(["-c", "forbidden"]);
    data["sessions"][0]["localShell"] = json!("forbidden");
    data["sessions"][1]["password"] = json!("forbidden");
    let mut payload = netcatty_domain::models::SyncPayload::default();
    payload.hosts.push(serde_json::from_value(json!({
        "id":"host-a", "label":"Lab a", "hostname":"a.invalid", "username":"user"
    })).unwrap());
    let raw = data.to_string();
    let seed = || assert!(import_journals(root, &payload, Some(&raw), None));
    seed();
    let settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
    let snapshot = settings.load_session_restore().unwrap();
    assert_eq!(snapshot.workspaces["grid"].awaiting_reconnect, ["a"]);
    assert_eq!(snapshot.workspaces["grid"].focused_session_id, "a");
    assert_eq!(snapshot.workspaces["local"].awaiting_reconnect, ["sess-local"]);
    assert!(!serde_json::to_string(&snapshot).unwrap().contains("forbidden"));
    settings.save_session_restore(None, &[]).unwrap();
    seed();
    assert!(settings.load_session_restore().unwrap().tabs.is_empty());
    settings.clear_session_restore().unwrap();
    seed();
    assert!(!root.join(SESSION_RESTORE_FILE_NAME).exists());
}

#[test]
fn desktop_companion_import_keeps_only_the_config_for_the_session_protocol() {
    let mut row = json!({
        "id":"desk", "hostId":"source", "hostLabel":"Lab", "hostname":"server.invalid",
        "username":"guest", "remoteDesktopCompanion":true,
        "rdpConfig":{"port":3391, "width":1600, "sharedFolders":["secret"], "password":"secret",
                     "localDrives":["secret"], "customToken":"secret"},
        "vncConfig":{"quality":12,"viewOnly":true,"password":"secret","sharePath":"secret"}
    });
    for protocol in ["rdp", "vnc", "ssh"] {
        row["protocol"] = json!(protocol);
        let tab = session(&row).unwrap();
        let value = serde_json::to_value(&tab).unwrap();
        assert!(!value.to_string().contains("secret"));
        let config = &value["desktopCompanion"];
        match protocol {
            "rdp" => assert_eq!(config, &json!({"rdp":{"port":3391,"width":1600}})),
            "vnc" => assert_eq!(config, &json!({"vnc":{"viewOnly":true,"quality":9}})),
            _ => assert!(config.is_null()),
        }
    }
    row["protocol"] = json!("rdp");
    row["remoteDesktopCompanion"] = json!("true");
    assert!(session(&row).unwrap().desktop_companion.is_none());
    row["remoteDesktopCompanion"] = json!(true);
    row["rdpConfig"] = Value::Null;
    assert_eq!(
        session(&row).unwrap().desktop_companion.unwrap().protocol(),
        "rdp"
    );
}
