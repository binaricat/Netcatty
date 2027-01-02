use super::*;

#[cfg(test)]
mod session_restore_flag_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn archived_serial_device_keeps_port_options_without_credentials() {
        let raw = json!({
            "tabId":"serial", "title":"Console", "protocol":"serial", "hostId":"lab",
            "serialConfig":{"path":"/dev/pts/9","baudRate":19200,"dataBits":7,"stopBits":2,
                "parity":"even","flowControl":"xon/xoff","localEcho":true,"lineMode":true,
                "backspaceBehavior":"ctrl-h","byteOrientedBackspace":true,"password":"private"}
        });
        let tab: SessionRestoreTab = serde_json::from_value(raw.clone()).unwrap();
        let stored = serde_json::to_value(&tab).unwrap();
        let mut expected = raw;
        expected["serialConfig"].as_object_mut().unwrap().remove("password");
        expected["serialConfig"]["stopBits"] = json!(2.0);
        assert_eq!(stored["serialConfig"], expected["serialConfig"]);
        let mut malformed = expected;
        let device = &mut malformed["serialConfig"];
        device["dataBits"] = json!(36);
        device["parity"] = json!("invalid");
        device["backspaceBehavior"] = json!("unexpected");
        device["lineMode"] = json!("string");
        let repaired: SessionRestoreTab = serde_json::from_value(malformed).unwrap();
        let config = repaired.serial_config.unwrap();
        assert_eq!(config.path, "/dev/pts/9");
        assert_eq!(config.baud_rate, 19200);
        assert_eq!(config.stop_bits, Some(2.));
        assert!(config.data_bits.is_none() && config.parity.is_none());
        assert!(config.backspace_behavior.is_none() && config.line_mode.is_none());
        let old: SessionRestoreTab = serde_json::from_value(json!({"tabId":"old","title":"Old","protocol":"serial"})).unwrap();
        assert!(old.serial_config.is_none());
        assert!(serde_json::to_value(old).unwrap().get("serialConfig").is_none());
    }

    #[test]
    fn only_true_marks_a_restored_session_as_requiring_a_fresh_connection() {
        for flag in [None, Some(json!(false)), Some(json!(null)), Some(json!("yes")), Some(json!(true))] {
            let mut record = json!({"tabId": "session", "title": "Restored", "protocol": "ssh"});
            if let Some(value) = &flag {
                record["requireFreshConnection"] = value.clone();
            }
            let pane: SessionRestoreTab = serde_json::from_value(record).unwrap();
            let fresh = flag == Some(json!(true));
            assert_eq!(pane.require_fresh_connection, fresh);
            let saved = serde_json::to_value(pane).unwrap();
            assert_eq!(saved.get("requireFreshConnection"), fresh.then_some(&Value::Bool(true)));
        }
    }
}

#[cfg(test)]
mod mouse_settings_tests {
    use super::*;

    #[test]
    fn legacy_middle_click_flag_only_applies_without_a_supported_explicit_action() {
        let mut saved = serde_json::to_value(TerminalSettings::default()).unwrap();
        let action = |value: &Value| serde_json::from_value::<TerminalSettings>(value.clone()).unwrap().middle_click_action();
        saved.as_object_mut().unwrap().remove("middleClickBehavior");
        assert_eq!(action(&saved),"paste");
        saved["middleClickPaste"]=false.into();
        assert_eq!(action(&saved),"disabled");
        saved["middleClickBehavior"]="unsupported".into();
        assert_eq!(action(&saved),"disabled");
        for explicit in ["paste","disabled","context-menu"] {
            saved["middleClickBehavior"]=explicit.into();
            assert_eq!(action(&saved),explicit);
        }
    }
}


#[cfg(test)]
mod ssh_reconnect_settings_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reconnect_defaults_and_restored_intervals_follow_the_source() {
        let defaults = TerminalSettings::default();
        assert!(defaults.ssh_auto_reconnect_enabled);
        assert_eq!(defaults.ssh_auto_reconnect_interval, 5);
        let mut saved = serde_json::to_value(defaults).unwrap();
        saved.as_object_mut().unwrap().remove("sshAutoReconnectEnabled");
        saved.as_object_mut().unwrap().remove("sshAutoReconnectInterval");
        let old: TerminalSettings = serde_json::from_value(saved.clone()).unwrap();
        assert!(old.ssh_auto_reconnect_enabled);
        assert_eq!(old.ssh_auto_reconnect_interval, 5);
        for (value, seconds) in [(json!(null),5),(json!("300"),5),(json!(true),5),(json!({}),5),
            (json!(-3),5),(json!(30.4),30),(json!(30.7),31),(json!(10),10),(json!(9000),3600)] {
            saved["sshAutoReconnectInterval"] = value;
            saved["sshAutoReconnectEnabled"] = json!(false);
            let reopened: TerminalSettings = serde_json::from_value(saved.clone()).unwrap();
            assert_eq!(reopened.ssh_auto_reconnect_interval, seconds);
            assert!(!reopened.ssh_auto_reconnect_enabled);
        }
    }
}

#[test]
fn sftp_external_save_upload_requires_explicit_opt_in() {
    assert!(!AppSettings::default().sftp_auto_sync);
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value.as_object_mut().unwrap().remove("sftpAutoSync");
    assert!(!serde_json::from_value::<AppSettings>(value.clone()).unwrap().sftp_auto_sync);
    value["sftpAutoSync"] = serde_json::json!(true);
    assert!(serde_json::from_value::<AppSettings>(value).unwrap().sftp_auto_sync);
}

#[test]
fn editor_word_wrap_defaults_off_and_respects_saved_choice() {
    assert!(!AppSettings::default().editor_word_wrap);
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    assert!(value.as_object_mut().unwrap().remove("editorWordWrap").is_some());
    let decoded = |data| serde_json::from_value::<AppSettings>(data).unwrap().editor_word_wrap;
    assert!(!decoded(value.clone()));
    for enabled in [true, false] {
        value["editorWordWrap"] = serde_json::json!(enabled);
        assert_eq!(decoded(value.clone()), enabled);
    }
}

#[test]
fn terminal_input_settings_normalize_malformed_fields_without_losing_other_choices() {
    use serde_json::json;
    let defaults: TerminalSettings = serde_json::from_value(json!({})).unwrap();
    assert!(defaults.shift_enter_newline_enabled);
    assert_eq!(defaults.shift_enter_newline_text, r"\e\r");
    assert_eq!(defaults.shift_enter_force_text, cfg!(windows));
    assert!(defaults.kitty_keyboard_protocol_enabled);
    let opted_out: TerminalSettings = serde_json::from_value(json!({
        "shiftEnterNewlineEnabled": false,
        "shiftEnterForceText": false,
        "kittyKeyboardProtocolEnabled": false,
    })).unwrap();
    assert!(!opted_out.shift_enter_newline_enabled);
    assert!(!opted_out.shift_enter_force_text);
    assert!(!opted_out.kitty_keyboard_protocol_enabled);
    assert!(!defaults.confirm_before_multiline_paste);
    assert_eq!(defaults.multiline_paste_confirm_min_lines, 2);

    for (raw, lines) in [
        (json!(null), 2), (json!("7"), 2), (json!(true), 2), (json!([]), 2),
        (json!(-3.5), 1), (json!(0), 1), (json!(3.49), 3), (json!(3.5), 4),
        (json!(1001), 1000), (json!(1e100), 1000),
    ] {
        let prefs: TerminalSettings = serde_json::from_value(json!({
            "shiftEnterNewlineText": raw, "multilinePasteConfirmMinLines": raw,
            "confirmBeforeMultilinePaste": true, "scrollback": 7777
        })).unwrap();
        assert_eq!(prefs.shift_enter_newline_text, raw.as_str().unwrap_or(r"\e\r"));
        assert_eq!(prefs.multiline_paste_confirm_min_lines, lines);
        assert!(prefs.confirm_before_multiline_paste);
        assert_eq!(prefs.scrollback, 7777);
    }
    for text in ["", "\n", r"\n", "  \r\n"] {
        let prefs: TerminalSettings = serde_json::from_value(json!({"shiftEnterNewlineText":text})).unwrap();
        assert_eq!(prefs.shift_enter_newline_text, text);
    }
}

#[test]
fn tree_double_click_preserves_valid_modes_and_defaults_bad_input_without_losing_siblings() {
    use serde_json::json;
    let mut data = serde_json::to_value(AppSettings::default()).unwrap();
    data["sftpShowHiddenFiles"] = json!(true);
    data.as_object_mut().unwrap().remove("sftpTreeDoubleClickBehavior");
    let parse = |data: &Value| serde_json::from_value::<AppSettings>(data.clone()).unwrap();
    assert_eq!(parse(&data).sftp_tree_double_click_behavior, "navigate");
    for value in [json!("open"), json!("invalid"), json!(""), json!(null), json!(1), json!({})] {
        data["sftpTreeDoubleClickBehavior"] = value;
        let settings = parse(&data);
        assert_eq!(settings.sftp_tree_double_click_behavior, "navigate");
        assert!(settings.sftp_show_hidden_files);
    }
    for value in ["expand", "navigate"] {
        data["sftpTreeDoubleClickBehavior"] = json!(value);
        assert_eq!(parse(&data).sftp_tree_double_click_behavior, value);
    }
}
