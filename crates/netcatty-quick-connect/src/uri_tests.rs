use super::{parse_quick_connect_input, QuickConnectProtocol};

#[test]
fn remote_desktop_uri_malformed_escape_preserves_the_entire_login() {
    for raw in [
        "ACME%5Cops%",
        "ACME%5Cops%2",
        "ACME%5Cops%GG",
        "ops%+1",
        "ops%20%ff",
        "ops%20%é",
    ] {
        for scheme in ["rdp", "vnc"] {
            let uri = format!("{scheme}://{raw}@relay");
            let target = parse_quick_connect_input(&uri).unwrap();
            assert_eq!(target.username.as_deref(), Some(raw), "{uri}");
            assert_eq!(target.domain, None, "{uri}");
        }
    }
}

#[test]
fn remote_desktop_uri_decodes_valid_user_info_once_before_domain_split() {
    let raw = "ACME%5c%E6%9D%8E%20ops%2520%40lab";
    let rdp = parse_quick_connect_input(&format!("rdp://{raw}@relay")).unwrap();
    assert_eq!(rdp.protocol, Some(QuickConnectProtocol::Rdp));
    assert_eq!(rdp.username.as_deref(), Some("李 ops%20@lab"));
    assert_eq!(rdp.domain.as_deref(), Some("ACME"));

    let vnc = parse_quick_connect_input(&format!("vnc://{raw}@relay:2")).unwrap();
    assert_eq!(vnc.protocol, Some(QuickConnectProtocol::Vnc));
    assert_eq!(vnc.username.as_deref(), Some("ACME\\李 ops%20@lab"));
    assert_eq!(vnc.domain, None);
    assert_eq!(vnc.port, Some(5902));
}

#[test]
fn pasted_bom_preserves_the_protocol_and_ssh_options() {
    let rdp = parse_quick_connect_input("\u{feff}rdp://ACME%5Cops@desk\u{feff}").unwrap();
    assert_eq!(rdp.protocol, Some(QuickConnectProtocol::Rdp));
    assert_eq!(rdp.domain.as_deref(), Some("ACME"));
    assert_eq!(rdp.username.as_deref(), Some("ops"));
    let decoded = parse_quick_connect_input("rdp://%EF%BB%BFACME%5Cops@desk").unwrap();
    assert_eq!(rdp, decoded);

    let ssh = parse_quick_connect_input("ssh\u{feff}-p2222\u{feff}user@edge").unwrap();
    assert_eq!(ssh.port, Some(2222));
    assert_eq!(ssh.username.as_deref(), Some("user"));
    assert!(super::is_switcher_quick_connect_input(
        "\u{feff}[::1]\u{feff}"
    ));
    assert!(!super::is_switcher_quick_connect_input("\u{feff}lab"));
}

#[test]
fn composite_login_rejects_unicode_separators_without_changing_direct_users() {
    for separator in ['\u{3000}', '\u{a0}', '\u{feff}'] {
        let user = format!("alice{separator}ops");
        assert!(parse_quick_connect_input(&format!("{user}@asset@jump")).is_none());
        let direct = parse_quick_connect_input(&format!("{user}@asset")).unwrap();
        assert_eq!(direct.username.as_deref(), Some(user.as_str()));
    }
}

#[test]
fn missing_attached_option_value_reports_the_token_once_in_input_order() {
    let parsed = super::parse_quick_connect_input_with_warnings("ssh host -oPort -v -oPort");
    assert_eq!(parsed.target.unwrap().hostname, "host");
    assert_eq!(parsed.warnings, ["-o", "-oPort", "-v"]);
    let parsed = super::parse_quick_connect_input_with_warnings("ssh lab -oMissing -o Port=2200");
    assert_eq!(parsed.target.unwrap().port, Some(2200));
    assert_eq!(parsed.warnings, ["-o", "-oMissing"]);
}

#[test]
fn remote_desktop_uri_must_fit_on_one_line_after_outer_trim() {
    for separator in ['\n', '\r', '\u{2028}', '\u{2029}'] {
        for scheme in ["rdp", "vnc"] {
            for input in [
                format!("{scheme}://{separator}desk"),
                format!("{scheme}://desk{separator}/"),
            ] {
                assert!(parse_quick_connect_input(&input).is_none(), "{input:?}");
                assert!(!super::is_switcher_quick_connect_input(&input));
            }
        }
    }
    let target = parse_quick_connect_input("\nrdp://\tdesk/\r\n").unwrap();
    assert_eq!(target.protocol, Some(QuickConnectProtocol::Rdp));
    assert_eq!(target.hostname, "desk");
}
