use super::*;

#[test]
fn charset_normalization_maps_gb_aliases_and_locale_codesets() {
    for raw in [
        "gb18030",
        "GBK",
        "gb2312",
        "cp936",
        "MS936",
        "zh_CN.GBK",
        "zh_CN.gb2312@euro",
    ] {
        assert_eq!(normalize_terminal_encoding(Some(raw)), "gb18030", "{raw}");
    }
    for raw in ["utf-8", "UTF8", "en_US.UTF-8", "unknown-codec", ""] {
        assert_eq!(normalize_terminal_encoding(Some(raw)), "utf-8", "{raw}");
    }
    assert_eq!(normalize_terminal_encoding(None), "utf-8");
    assert_eq!(normalize_terminal_encoding(Some("Shift_JIS")), "Shift_JIS");
    assert_eq!(normalize_terminal_encoding(Some("cp932")), "Shift_JIS");
    assert_eq!(normalize_terminal_encoding(Some("ja_JP.SJIS")), "Shift_JIS");
    assert_eq!(
        normalize_terminal_encoding(Some("ja_JP.eucJP@euro")),
        "EUC-JP"
    );
    assert_eq!(normalize_terminal_encoding(Some("Big5")), "Big5");
    assert_eq!(normalize_terminal_encoding(Some("cp950")), "Big5");
    assert_eq!(normalize_terminal_encoding(Some("EUC-KR")), "EUC-KR");
    assert_eq!(normalize_terminal_encoding(Some("cp949")), "EUC-KR");
    assert_eq!(
        normalize_terminal_encoding(Some("windows-1252")),
        "windows-1252"
    );
    assert_eq!(
        normalize_terminal_encoding(Some("ISO-8859-1")),
        "windows-1252"
    );
    assert_eq!(
        normalize_terminal_encoding(Some("ISO-8859-2")),
        "ISO-8859-2"
    );
    assert_eq!(normalize_terminal_encoding(Some("KOI8-R")), "KOI8-R");
    assert_eq!(
        normalize_terminal_encoding(Some("windows-1251")),
        "windows-1251"
    );
    assert_eq!(
        normalize_terminal_encoding(Some("windows_1252")),
        "windows-1252"
    );
    assert_eq!(
        normalize_terminal_encoding(Some("iso_8859_2")),
        "ISO-8859-2"
    );
    assert_eq!(normalize_terminal_encoding(Some("koi8_r")), "KOI8-R");
    assert_eq!(normalize_terminal_encoding(Some("ibm_866")), "IBM866");
    assert_eq!(normalize_terminal_encoding(Some("big-5")), "Big5");
    assert_eq!(normalize_terminal_encoding(Some("euc_jp")), "EUC-JP");
    assert_eq!(normalize_terminal_encoding(Some("csiso2022kr")), "utf-8");
    assert!(!is_supported_terminal_encoding("unknown-codec"));
    assert!(!is_supported_terminal_encoding("csiso2022kr"));
    assert!(is_supported_terminal_encoding("Shift_JIS"));
    assert!(is_supported_terminal_encoding("windows_1252"));
    assert_eq!(
        detect_terminal_encoding_from_locale(Some("zh_CN.GB18030")),
        TerminalEncoding::Gb18030
    );
}

#[test]
fn output_decoder_preserves_split_multibyte_chunks_and_live_switches_charset() {
    let mut decoder = TerminalOutputDecoder::new("gb18030");
    let (gb_bytes, _, _) = GB18030.encode("你好世界");
    let split_at = 3; // mid-character boundary in GB18030 (2 bytes per BMP CJK char)
    let part1 = decoder.decode_chunk(&gb_bytes[..split_at]);
    let part2 = decoder.decode_chunk(&gb_bytes[split_at..]);
    assert_eq!(format!("{part1}{part2}"), "你好世界");

    // Switch live to Shift_JIS, Big5, EUC-KR, KOI8-R, and UTF-8 mid-session (`11b3-026`, `11b4-081`)
    for (label, sample) in [
        ("Shift_JIS", "日本語テスト\r\n"),
        ("Big5", "繁體中文測試\r\n"),
        ("EUC-JP", "日本語文字列\r\n"),
        ("EUC-KR", "한국어테스트\r\n"),
        ("KOI8-R", "Привет мир\r\n"),
        ("windows-1252", "café naïve\r\n"),
    ] {
        decoder.set_encoding(label);
        assert_eq!(decoder.encoding(), normalize_terminal_encoding(Some(label)));
        let encoded = encode_terminal_input(sample, label);
        let split = (encoded.len() / 2).max(1);
        let a = decoder.decode_chunk(&encoded[..split]);
        let b = decoder.decode_chunk(&encoded[split..]);
        assert_eq!(format!("{a}{b}"), sample, "round-trip failed for {label}");
    }

    // Switch back to GB18030, confirm trailing partial byte buffers, then switch to UTF-8.
    decoder.set_encoding("gb18030");
    assert!(decoder.decode_chunk(&gb_bytes[..1]).is_empty());
    decoder.set_encoding("utf-8");
    assert_eq!(decoder.encoding(), "utf-8");
    let utf8 = "终端编码".as_bytes();
    let u1 = decoder.decode_chunk(&utf8[..4]);
    let u2 = decoder.decode_chunk(&utf8[4..]);
    assert_eq!(format!("{u1}{u2}"), "终端编码");
}

#[test]
fn input_encoder_is_symmetric_and_rejects_ascii_incompatible_encodings() {
    let gb_encoded = encode_terminal_input("你好\r\x1b[A", "gb18030");
    let mut dec = TerminalOutputDecoder::new("gb18030");
    assert_eq!(dec.decode_chunk(&gb_encoded), "你好\r\x1b[A");

    let sjis_encoded = encode_terminal_input("東京\r\x1b[B", "cp932");
    let mut sjis_dec = TerminalOutputDecoder::new("Shift_JIS");
    assert_eq!(sjis_dec.decode_chunk(&sjis_encoded), "東京\r\x1b[B");
    assert_eq!(
        encode_terminal_input_bytes("東京\r".as_bytes(), "Shift_JIS"),
        encode_terminal_input("東京\r", "Shift_JIS")
    );

    // UTF-16LE / ISO-2022-JP are ASCII-incompatible -> fall back to UTF-8
    assert!(!is_ascii_compatible_encoding("utf-16le"));
    assert!(!is_ascii_compatible_encoding("iso-2022-jp"));
    assert_eq!(encode_terminal_input("hi\r", "utf-16le"), b"hi\r");
    assert_eq!(encode_terminal_input("hi\r", "iso-2022-jp"), b"hi\r");

    // Serial byte-oriented backspace expansion (`11b3-028`)
    assert_eq!(
        expand_serial_backspace("\x7f", "中", "utf-8"),
        "\x7f\x7f\x7f"
    );
    assert_eq!(expand_serial_backspace("\x7f", "中", "gb18030"), "\x7f\x7f");
    assert_eq!(
        expand_serial_backspace("\x7f", "あ", "Shift_JIS"),
        "\x7f\x7f"
    );
    assert_eq!(expand_serial_backspace("a", "中", "utf-8"), "a");
}

#[test]
fn encoding_preference_priority_attach_sync_and_storage_key_match_spec() {
    assert_eq!(
        resolve_terminal_encoding_preference(Some("gbk"), Some("utf-8"), Some("gb18030")),
        "utf-8"
    );
    assert_eq!(
        resolve_terminal_encoding_preference(Some("cp936"), None, Some("utf-8")),
        "gb18030"
    );
    assert_eq!(
        resolve_terminal_encoding_preference(Some("Shift_JIS"), None, Some("utf-8")),
        "Shift_JIS"
    );
    assert!(should_sync_terminal_encoding_on_attach(Some("ssh")));
    assert!(should_sync_terminal_encoding_on_attach(Some("telnet")));
    assert!(should_sync_terminal_encoding_on_attach(Some("serial")));
    assert!(!should_sync_terminal_encoding_on_attach(Some("local")));
    assert!(!should_sync_terminal_encoding_on_attach(Some("mosh")));
    assert!(!should_sync_terminal_encoding_on_attach(Some("et")));
    assert_eq!(
        create_terminal_encoding_storage_key(
            Some("h1"),
            Some("ssh"),
            Some("a"),
            Some(22),
            Some("root")
        ),
        "netcatty_terminal_encoding_by_host_v1:h1"
    );
    assert_eq!(
        create_terminal_encoding_storage_key(
            None,
            Some("SSH"),
            Some("Prod.Host"),
            Some(2222),
            Some("ops")
        ),
        "netcatty_terminal_encoding_by_host_v1:SSH%7Cops%7CProd.Host%7C2222"
    );
}
#[test]
fn electron_encoding_keys_and_unrelated_charsets_are_preserved() {
    assert_eq!(
        create_terminal_encoding_storage_key(Some("  甲 !@() "), None, None, None, None),
        "netcatty_terminal_encoding_by_host_v1:%E7%94%B2%20!%40()"
    );
    assert_eq!(
        create_terminal_encoding_storage_key(None, None, Some("a:b"), None, Some("test")),
        "netcatty_terminal_encoding_by_host_v1:ssh%7Ctest%7Ca%3Ab%7C"
    );
    for (host, stored, expected) in [
        ("cp932", "gb18030", "Shift_JIS"),
        ("en.UTF", "gb18030", "gb18030"),
        ("zh_CN.GBK", "utf-8", "utf-8"),
        ("gb2312", "unrecognized", "gb18030"),
        ("", "gb18030", "gb18030"),
        ("unknown", "gb18030", "utf-8"),
    ] {
        assert_eq!(
            resolve_terminal_encoding_preference(Some(host), Some(stored), None),
            expected
        );
    }
}
