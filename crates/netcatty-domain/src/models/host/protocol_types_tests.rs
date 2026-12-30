use super::*;

#[test]
fn sftp_filename_encoding_round_trips_all_supported_whatwg_charsets() {
    let all_supported = [
        ("auto", SftpFilenameEncoding::Auto, "Auto"),
        ("utf-8", SftpFilenameEncoding::Utf8, "UTF-8"),
        ("gb18030", SftpFilenameEncoding::Gb18030, "GB18030"),
        ("gbk", SftpFilenameEncoding::Named(encoding_rs::GBK), "GBK"),
        ("big5", SftpFilenameEncoding::Named(encoding_rs::BIG5), "Big5"),
        ("shift_jis", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS), "Shift_JIS"),
        ("euc-jp", SftpFilenameEncoding::Named(encoding_rs::EUC_JP), "EUC-JP"),
        ("euc-kr", SftpFilenameEncoding::Named(encoding_rs::EUC_KR), "EUC-KR"),
        ("windows-1250", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1250), "windows-1250"),
        ("windows-1251", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1251), "windows-1251"),
        ("windows-1252", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1252), "windows-1252"),
        ("windows-1253", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1253), "windows-1253"),
        ("windows-1254", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1254), "windows-1254"),
        ("windows-1255", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1255), "windows-1255"),
        ("windows-1256", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1256), "windows-1256"),
        ("windows-1257", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1257), "windows-1257"),
        ("windows-1258", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1258), "windows-1258"),
        ("windows-874", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_874), "windows-874"),
        ("iso-8859-2", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_2), "ISO-8859-2"),
        ("iso-8859-3", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_3), "ISO-8859-3"),
        ("iso-8859-4", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_4), "ISO-8859-4"),
        ("iso-8859-5", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_5), "ISO-8859-5"),
        ("iso-8859-6", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_6), "ISO-8859-6"),
        ("iso-8859-7", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_7), "ISO-8859-7"),
        ("iso-8859-8", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_8), "ISO-8859-8"),
        ("iso-8859-10", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_10), "ISO-8859-10"),
        ("iso-8859-13", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_13), "ISO-8859-13"),
        ("iso-8859-14", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_14), "ISO-8859-14"),
        ("iso-8859-15", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_15), "ISO-8859-15"),
        ("iso-8859-16", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_16), "ISO-8859-16"),
        ("ibm866", SftpFilenameEncoding::Named(encoding_rs::IBM866), "IBM866"),
        ("koi8-r", SftpFilenameEncoding::Named(encoding_rs::KOI8_R), "KOI8-R"),
        ("koi8-u", SftpFilenameEncoding::Named(encoding_rs::KOI8_U), "KOI8-U"),
        ("macintosh", SftpFilenameEncoding::Named(encoding_rs::MACINTOSH), "macintosh"),
        ("x-mac-cyrillic", SftpFilenameEncoding::Named(encoding_rs::X_MAC_CYRILLIC), "x-mac-cyrillic"),
    ];

    for (wire, expected, display) in all_supported {
        let parsed = SftpFilenameEncoding::from_label(wire).expect(wire);
        assert_eq!(parsed, expected, "from_label({wire})");
        assert_eq!(parsed.as_str(), wire, "as_str({wire})");
        assert_eq!(parsed.display_label(), display, "display_label({wire})");
        let json = serde_json::to_string(&parsed).unwrap();
        assert_eq!(json, format!("\"{wire}\""));
        let decoded: SftpFilenameEncoding = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, expected);
    }
}

#[test]
fn sftp_filename_encoding_normalizes_aliases_and_rejects_unsafe_labels() {
    for (alias, expected) in [
        ("UTF8", SftpFilenameEncoding::Utf8),
        ("utf_8", SftpFilenameEncoding::Utf8),
        ("GB2312", SftpFilenameEncoding::Named(encoding_rs::GBK)),
        ("cp932", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS)),
        ("sjis", SftpFilenameEncoding::Named(encoding_rs::SHIFT_JIS)),
        ("cp936", SftpFilenameEncoding::Named(encoding_rs::GBK)),
        ("cp949", SftpFilenameEncoding::Named(encoding_rs::EUC_KR)),
        ("cp950", SftpFilenameEncoding::Named(encoding_rs::BIG5)),
        ("cp54936", SftpFilenameEncoding::Gb18030),
        ("iso-8859-1", SftpFilenameEncoding::Named(encoding_rs::WINDOWS_1252)),
        ("iso-8859-8-i", SftpFilenameEncoding::Named(encoding_rs::ISO_8859_8)),
        ("euc_jp", SftpFilenameEncoding::Named(encoding_rs::EUC_JP)),
        ("euc_kr", SftpFilenameEncoding::Named(encoding_rs::EUC_KR)),
    ] {
        assert_eq!(
            SftpFilenameEncoding::from_label(alias),
            Some(expected),
            "alias {alias}"
        );
    }

    for invalid in [
        "",
        "   ",
        "utf-8\0",
        "not-a-real-encoding",
        "utf-16le",
        "utf-16be",
        "iso-2022-jp",
        "replacement",
        "hz-gb-2312",
        "x-user-defined",
    ] {
        assert_eq!(
            SftpFilenameEncoding::from_label(invalid),
            None,
            "should reject {invalid:?}"
        );
        assert!(
            serde_json::from_str::<SftpFilenameEncoding>(&serde_json::to_string(invalid).unwrap())
                .is_err(),
            "serde should reject {invalid:?}"
        );
    }
}

#[test]
fn host_first_class_auth_and_ephemeral_fields_round_trip_with_electron_json() {
    let raw = serde_json::json!({
        "id": "h-wire-1",
        "label": "Prod Box",
        "hostname": "prod.example.com",
        "username": "ops",
        "os": "linux",
        "addKeysToAgent": "yes",
        "useKeychain": true,
        "ephemeral": true,
        "backedBySavedHost": true,
        "autoOpenSftpPanel": true,
        "sshInputCompatibility": false
    });
    let host: crate::models::Host = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(host.add_keys_to_agent.as_deref(), Some("yes"));
    assert_eq!(host.use_keychain, Some(true));
    assert_eq!(host.ephemeral, Some(true));
    assert_eq!(host.backed_by_saved_host, Some(true));
    assert_eq!(host.auto_open_sftp_panel, Some(true));
    assert_eq!(host.ssh_input_compatibility, Some(false));
    assert!(host.is_ephemeral());
    assert!(host.is_backed_by_saved_host());
    assert_eq!(host.effective_add_keys_to_agent(), Some("yes"));
    assert_eq!(host.effective_use_keychain(), Some(true));
    assert_eq!(host.effective_auto_open_sftp_panel(), Some(true));
    // Must not duplicate into extras.
    for key in [
        "addKeysToAgent",
        "useKeychain",
        "ephemeral",
        "backedBySavedHost",
        "autoOpenSftpPanel",
    ] {
        assert!(!host.extras.contains_key(key), "key {key} should be first-class, not in extras");
    }

    let serialized = serde_json::to_value(&host).unwrap();
    assert_eq!(serialized["addKeysToAgent"], "yes");
    assert_eq!(serialized["useKeychain"], true);
    assert_eq!(serialized["ephemeral"], true);
    assert_eq!(serialized["backedBySavedHost"], true);
    assert_eq!(serialized["autoOpenSftpPanel"], true);

    // Default Host omits all 5 optional fields on wire.
    let minimal = serde_json::to_value(crate::models::Host::default()).unwrap();
    for key in [
        "addKeysToAgent",
        "useKeychain",
        "ephemeral",
        "backedBySavedHost",
        "autoOpenSftpPanel",
    ] {
        assert!(minimal.get(key).is_none(), "unset {key} must be omitted from JSON");
    }
}

