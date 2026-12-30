use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;
use netcatty_domain::ssh_login::{LoginCredential, LoginPromptReason};

fn keys(vault: &mut VaultRuntime) {
    let mut p = vault.payload().clone();
    p.keys = serde_json::from_value(serde_json::json!([
        {"id":"signed","label":"Signed","type":"RSA","source":"imported","category":"key","privateKey":"synthetic-A","certificate":"synthetic-cert","passphrase":"remembered","savePassphrase":true,"created":1},
        {"id":"plain","label":"Plain","type":"ED25519","source":"imported","category":"key","privateKey":"synthetic-B","certificate":"   ","savePassphrase":false,"created":2},
        {"id":"reference","label":"Path","type":"ED25519","source":"reference","category":"key","privateKey":"","filePath":"/synthetic/key","created":3},
        {"id":"missing","label":"Broken copy","type":"RSA","source":"imported","category":"key","privateKey":"","filePath":"/synthetic/key","created":4}
    ])).unwrap();
    vault.replace_payload(p).unwrap();
    vault.store_secret("key:plain:passphrase", "stale").unwrap();
    vault
        .save_default_key_passphrase("/synthetic/key", "path-only")
        .unwrap();
}

#[::core::prelude::v1::test]
fn probe_login_switches_key_and_password_without_reusing_another_secret() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let (respond, answer) = async_channel::bounded(1);
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1000.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            keys(s.vault_runtime.as_mut().unwrap());
            let host = Host {
                id: "no-dial".into(),
                label: "Fixture".into(),
                hostname: "probe.invalid".into(),
                username: "fixture".into(),
                ..Default::default()
            };
            let source = Rc::new(ProbeSource {
                host: host.clone(),
                work_surface: false,
            });
            let mut probe = HostProbe::for_endpoint(
                &host,
                source,
                HostProtocol::Ssh,
                &host.hostname,
                22,
                std::time::Duration::from_secs(60),
            );
            probe.key_prompt = Some(TerminalPrompt::Password {
                reason: LoginPromptReason::Rejected,
                username: host.username.clone(),
                hostname: host.hostname.clone(),
                title: "Fixture".into(),
                prompt: "Fixture".into(),
                allow_remember: false,
                port: 22,
                respond,
            });
            s.host_probe = Some(probe);
            s.prepare_probe_login(w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let state = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let login = &shell.read(cx).host_probe.as_ref().unwrap().login;
            assert!(login.keys.iter().all(|k| k.passphrase.is_none()));
            (
                login.method,
                login.inputs()[1].read(cx).value().to_string(),
                login.revealed()[1],
            )
        })
    };
    click(&mut ui, "connection-password-input");
    ui.simulate_input("draft-password");
    click(&mut ui, "connection-auth-key-method");
    ui.simulate_resize(gpui_kit::size(px(960.), px(600.)));
    click(&mut ui, "connection-auth-key-menu");
    let card = ui.debug_bounds("terminal-connection-dialog").unwrap();
    let submit = ui.debug_bounds("connection-auth-continue").unwrap();
    assert!(card.top() >= px(0.) && card.bottom() <= px(600.), "{card:?}");
    assert!(submit.bottom() <= card.bottom(), "{submit:?}");
    click(&mut ui, "connection-auth-key-signed");
    ui.simulate_resize(gpui_kit::size(px(1300.), px(1000.)));
    assert_eq!(
        state(&mut ui),
        (TerminalAuthMethod::Certificate, "remembered".into(), false)
    );
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_probe_login(TerminalChromeAction::TogglePromptMask(1), w, cx);
            s.handle_probe_login(
                TerminalChromeAction::SelectAuthMethod(TerminalAuthMethod::Password),
                w,
                cx,
            );
        })
    });
    assert_eq!(
        state(&mut ui),
        (TerminalAuthMethod::Password, "draft-password".into(), false)
    );
    click(&mut ui, "connection-auth-key-method");
    assert_eq!(
        state(&mut ui),
        (TerminalAuthMethod::Certificate, "remembered".into(), true)
    );
    click(&mut ui, "connection-password-input");
    ui.simulate_input("typed-on-A");
    click(&mut ui, "connection-auth-key-menu");
    click(&mut ui, "connection-auth-key-plain");
    assert_eq!(
        state(&mut ui),
        (TerminalAuthMethod::Key, String::new(), false)
    );
    click(&mut ui, "connection-password-input");
    ui.simulate_keystrokes("enter");
    let login = answer.try_recv().unwrap().unwrap();
    assert!(!login.remember);
    let LoginCredential::Key(key) = login.credential else {
        panic!("expected a key")
    };
    assert_eq!(key.id, "plain");
    assert!(key.certificate.is_none() && key.passphrase.is_none());
    ui.read(|cx| {
        let s = shell.read(cx);
        let probe = s.host_probe.as_ref().unwrap();
        assert!(probe.login.inputs.is_empty() && probe.key_prompt.is_none());
        let v = s.vault_runtime.as_ref().unwrap();
        assert!(v.payload().hosts.is_empty());
        assert_eq!(
            v.load_secret("key:plain:passphrase").unwrap().as_deref(),
            Some("stale")
        );
    });
}

#[::core::prelude::v1::test]
fn probe_login_manual_override_and_reference_cache_are_scoped_to_the_key() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            keys(s.vault_runtime.as_mut().unwrap());
            let resolve = |id: &str, typed: &str| {
                let mut form = TerminalLoginSelection {
                    session_id: "fixture".into(),
                    hostname: "probe.invalid".into(),
                    port: 22,
                    previous_username: "fixture".into(),
                    username: "fixture".into(),
                    method: TerminalAuthMethod::Key,
                    key_id: Some(id.into()),
                    identity_id: None,
                    secret: typed.into(),
                    remember: false,
                };
                let (credential, _) = s.resolve_ssh_login_material(&mut form)?;
                let LoginCredential::Key(key) = credential else {
                    panic!("expected a key")
                };
                Ok::<_, String>((form.method, key.passphrase))
            };
            assert_eq!(
                resolve("signed", "").unwrap(),
                (TerminalAuthMethod::Certificate, Some("remembered".into()))
            );
            assert_eq!(
                resolve("plain", "one-use").unwrap().1.as_deref(),
                Some("one-use")
            );
            assert_eq!(resolve("plain", "").unwrap().1, None);
            assert_eq!(
                resolve("reference", "").unwrap().1.as_deref(),
                Some("path-only")
            );
            assert!(resolve("missing", "").is_err());
        })
    });
}
