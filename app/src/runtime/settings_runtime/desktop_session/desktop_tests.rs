use super::*;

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
