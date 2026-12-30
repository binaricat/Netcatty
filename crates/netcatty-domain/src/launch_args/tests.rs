use super::*;

fn argv(args: &[&str]) -> Vec<String> {
    std::iter::once("Netcatty.exe")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}

fn check(args: &[&str], expected: &str, tab: Option<&str>) {
    let links = collect_launch_intents(&argv(args));
    assert_eq!(links.len(), 1);
    let intent = &links[0];
    // Never include user info in assertion output.
    assert!(intent.via_command_line && intent.raw_url == expected);
    assert!(intent.tab_name.as_deref() == tab);
}

#[test]
fn putty_prioritizes_bastion_login_and_uses_display_hints_only_for_tabs() {
    check(
        &["-ssh", "203.0.113.1", "me@198.51.100.20", "-P", "2200"],
        "ssh://me@198.51.100.20:2200",
        Some("203.0.113.1"),
    );
    check(
        &["-ssh", "me#203.0.113.1#ssh#22#ops@gate"],
        "ssh://me%23203.0.113.1%23ssh%2322%23ops@gate",
        Some("203.0.113.1"),
    );
    check(
        &["-ssh", "me@203.0.113.1@gate", "-newtab", " DB "],
        "ssh://me%40203.0.113.1@gate",
        Some("DB"),
    );
    check(
        &["-ssh", "me@203.0.113.1", "203.0.113.2", "203.0.113.3"],
        "ssh://me@203.0.113.1",
        None,
    );
    check(
        &["-ssh", "me@[2001:db8::1]@gate"],
        "ssh://me%40%5B2001%3Adb8%3A%3A1%5D@gate",
        Some("2001:db8::1"),
    );
    check(
        &["-ssh", "me@fe80::1%eth0@gate"],
        "ssh://me%40fe80%3A%3A1%25eth0@gate",
        Some("fe80::1%eth0"),
    );
    check(
        &["-ssh", "me@bad::value@gate"],
        "ssh://me%40bad%3A%3Avalue@gate",
        None,
    );
}

#[test]
fn putty_consumes_launcher_values_and_encodes_userinfo_for_domain_parser() {
    let args = argv(&[
        "-batch",
        "-ssh",
        "-l",
        "a@b",
        "-D",
        "8080",
        "-cmd",
        "ignored",
        "-pw",
        "@ /:?# +中",
        "host.example:2222",
    ]);
    let links = collect_launch_intents(&args);
    let target = crate::deep_link::parse_ssh_deep_link(&links[0].raw_url).unwrap();
    assert!(
        target.username.as_deref() == Some("a@b")
            && target.password.as_deref() == Some("@ /:?# +中")
    );
    assert_eq!(target.hostname, "host.example");
    assert_eq!(target.port, Some(2222));
    check(
        &["-telnet", "-m", "file.txt", "[2001:db8::1]", "2323"],
        "telnet://[2001:db8::1]:2323",
        None,
    );
    check(
        &["-p", "2200", "user@server.js:22"],
        "ssh://user@server.js:2200",
        None,
    );
    check(&["-pw", "/SSH2", "server"], "ssh://:%2FSSH2@server", None);
}

#[test]
fn crt_is_case_insensitive_and_consumes_ignored_operands() {
    check(
        &[
            "/T",
            "/N",
            "Login",
            "/sSh2",
            "/I",
            "id",
            "/auth",
            "publickey",
            "/p",
            "2200",
            "/L",
            "ops",
            "/password",
            "/L",
            "gate",
        ],
        "ssh://ops:%2FL@gate:2200",
        Some("Login"),
    );
    check(
        &["/TeLnEt", "/log", "audit", "ops@server:23"],
        "telnet://ops@server:23",
        None,
    );
    let args = ["/Applications/Electron", "/path/main.cjs", "/SSH1", "gate"].map(String::from);
    assert!(collect_launch_intents(&args)[0].raw_url == "ssh://gate");
}

#[test]
fn missing_ambiguous_and_unsupported_launches_fail_closed() {
    for args in [
        &["file.txt"][..],
        &["-ssh"],
        &["/SSH2", "a", "b"],
        &["/SSH2", "/unknown/path", "gate"],
        &["/SSH2", "-ssh", "gate"],
        &["/SSH2", "/P", "99999", "/PASSWORD", "-ssh", "gate"],
        &["-ssh", "-raw", "gate"],
        &["-ssh", "gate", "-pw"],
        &["-ssh", "gate", "-l", " "],
        &["/SSH2", "/L", "user", "/P", "0", "gate"],
        &["-ssh", "gate", "-P", "65536"],
        &["/SSH2", "/serial", "gate"],
        &["/L", "user", "gate"],
        &["-ssh", "[broken"],
    ] {
        assert!(collect_launch_intents(&argv(args)).is_empty());
    }
    for flag in ["-i", "-pwfile", "-loghost", "-hostkey", "-unknown"] {
        assert!(collect_launch_intents(&argv(&["-ssh", "server", flag, "value"])).is_empty());
    }
}

#[test]
fn credentials_never_become_scheme_urls_even_on_failure() {
    for flag in ["/PASSWORD", "/passphrase", "/l", "/N"] {
        let args = argv(&[
            "/SSH2",
            "/P",
            "bad",
            flag,
            "jms://hidden",
            "SSH://actual",
            "telnet://second",
        ]);
        let links = collect_launch_intents(&args);
        assert_eq!(links.len(), 2);
        assert!(links
            .iter()
            .all(|v| !v.via_command_line && v.tab_name.is_none()));
        assert!(links[0].raw_url == "SSH://actual" && links[1].raw_url == "telnet://second");
    }
    check(
        &["/SSH2", "/PASSWORD", "ssh://data", "host"],
        "ssh://:ssh%3A%2F%2Fdata@host",
        None,
    );
    check(
        &["-ssh", "-pw", "telnet://data", "host"],
        "ssh://:telnet%3A%2F%2Fdata@host",
        None,
    );
    let links = collect_launch_intents(&argv(&["-ssh", "host", "jms://marker"]));
    assert!(links.len() == 1 && !links[0].via_command_line && links[0].raw_url == "jms://marker");
}

#[test]
fn argv_redaction_skips_flag_shaped_operands_and_covers_encoded_links() {
    let mut args = argv(&[
        "/L",
        "/PASSWORD",
        "/PASSWORD",
        "/L",
        "/Passphrase",
        "value",
        "-pw",
        "/SSH2",
        "ssh://private",
        "jms://private",
        "host",
    ]);
    redact_launch_passwords(&mut args);
    assert!(args[2] == "/PASSWORD" && args[3] == "/PASSWORD" && args[11] == "host");
    for i in [4, 6, 8, 9, 10] {
        assert!(args[i] == "********");
    }
}
