use super::*;

#[test]
fn ssh_identity_tracks_route_and_credentials_but_not_session_or_label() {
    let mut cfg = SshConnectConfig::default();
    cfg.jump_chain.push(SshConnectConfig::default());
    let key = |c: &SshConnectConfig| opening_identity(&TerminalLaunchSpec::Ssh(c.clone())).unwrap();
    let original = key(&cfg);
    cfg.vault_label = Some("renamed".into());
    cfg.session_id = "second".into();
    cfg.jump_chain[0].session_id = "other".into();
    cfg.cols = 173;
    assert_eq!(original, key(&cfg));
    cfg.jump_chain[0].hostname = "different.invalid".into();
    let moved = key(&cfg);
    assert_ne!(original, moved);
    cfg.jump_chain[0].password = Some("synthetic-rotation".into());
    let rotated = key(&cfg);
    assert_ne!(moved, rotated);
    cfg.password = Some("synthetic-target".into());
    assert_ne!(rotated, key(&cfg));
}

#[test]
fn local_arguments_and_serial_and_telnet_login_changes_prevent_reuse() {
    let local = |args| {
        opening_identity(&TerminalLaunchSpec::Local(LocalPtyConfig {
            args,
            ..Default::default()
        }))
        .unwrap()
    };
    assert_ne!(
        local(vec!["a|b".into()]),
        local(vec!["a".into(), "b".into()])
    );
    let serial = |password| {
        opening_identity(&TerminalLaunchSpec::Serial(SerialConfig {
            auto_login_password: password,
            ..Default::default()
        }))
        .unwrap()
    };
    assert_ne!(serial(None), serial(Some("synthetic".into())));
    let telnet = |password| {
        opening_identity(&TerminalLaunchSpec::Telnet(TelnetConfig {
            password,
            ..Default::default()
        }))
        .unwrap()
    };
    assert_ne!(telnet(None), telnet(Some("synthetic".into())));
}
