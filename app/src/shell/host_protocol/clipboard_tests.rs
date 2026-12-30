use super::super::ui_test_support::offline_window;
use super::*;
use crate::chrome::clipboard::RejectWrites;
use crate::chrome::overlays::{ToastHub, ToastKind};
use serde_json::json;

fn fixture(id: &str, protocol: HostProtocol) -> Host {
    Host {
        id: id.into(),
        label: id.into(),
        hostname: format!("{id}.example"),
        protocol: Some(stored(protocol)),
        username: String::new(),
        ..Default::default()
    }
}

#[::core::prelude::v1::test]
fn credentials_use_the_primary_protocol_and_resolve_parent_and_identity_fields() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(json!([{
                "id":"fixture", "label":"Fixture", "username":"\u{feff} operator ",
                "password":"fixture-id", "authMethod":"password", "created":1
            }]))
            .unwrap();
            data.group_configs = serde_json::from_value(json!([
                {"path":"Lab", "username":" parent ", "password":" fixture-parent ", "port":2022},
                {"path":"Team", "identityId":"fixture"}
            ]))
            .unwrap();
            data.hosts = vec![
                Host {
                    group: Some("Lab/Nested".into()),
                    hostname: "[2001:db8::1]".into(),
                    ..fixture("parent", HostProtocol::Ssh)
                },
                Host {
                    group: Some("Team".into()),
                    telnet_enabled: Some(true),
                    telnet_port: Some(2323),
                    telnet_password: Some("unused".into()),
                    ..fixture("team", HostProtocol::Ssh)
                },
                Host {
                    identity_id: Some("fixture".into()),
                    port: Some(22),
                    telnet_port: Some(2323),
                    telnet_username: Some("  local  ".into()),
                    telnet_password: Some("fixture-tel".into()),
                    ..fixture("tel", HostProtocol::Telnet)
                },
                Host {
                    port: Some(23),
                    username: " generic ".into(),
                    password: Some("fixture-generic".into()),
                    ..fixture("fallback", HostProtocol::Telnet)
                },
                Host {
                    port: Some(3389),
                    password: Some("fixture-rdp".into()),
                    ..fixture("rdp", HostProtocol::Rdp)
                },
                Host {
                    port: Some(5901),
                    password: Some("fixture-vnc".into()),
                    ..fixture("vnc", HostProtocol::Vnc)
                },
            ];
            vault.replace_payload(data).unwrap();
            for (id, address, name, password) in [
                ("parent", "[2001:db8::1]:2022", "parent", " fixture-parent "),
                ("team", "team.example", "operator", "fixture-id"),
                ("tel", "tel.example:2323", "local", "fixture-tel"),
                ("fallback", "fallback.example", "generic", "fixture-generic"),
                ("rdp", "rdp.example", "", "fixture-rdp"),
                ("vnc", "vnc.example:5901", "", "fixture-vnc"),
            ] {
                assert_eq!(
                    s.clipboard_host_credentials(id).unwrap(),
                    Some(format!(
                        "host: {address}\nusername: {name}\npassword: {password}"
                    )),
                    "{id}"
                );
            }
        })
    });
}

#[::core::prelude::v1::test]
fn failed_writes_and_unavailable_credentials_preserve_the_mock_clipboard() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = vec![
                Host {
                    hostname: "\u{feff} example.test \u{feff}".into(),
                    password: Some("fixture-host".into()),
                    ..fixture("ok", HostProtocol::Ssh)
                },
                Host {
                    hostname: "\u{feff}  ".into(),
                    ..fixture("empty", HostProtocol::Ssh)
                },
                Host {
                    password: Some(format!("enc:v1:djEw{}", "A".repeat(40))),
                    ..fixture("locked", HostProtocol::Ssh)
                },
            ];
            vault.replace_payload(data).unwrap();
            vault
                .store_secret("host:password:empty", "unreferenced-fixture")
                .unwrap();
            let m = crate::chrome::i18n::Messages::current(cx);
            let notified = |kind, key| {
                ToastHub::global()
                    .snapshot()
                    .iter()
                    .any(|t| t.kind == kind && t.message == m.text(key))
            };
            s.handle_overlay_action(OverlayAction::HostCopyAddress("ok".into()), window, cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("example.test")
            );
            for id in ["empty", "locked"] {
                assert_eq!(s.clipboard_host_credentials(id).unwrap(), None);
                s.handle_overlay_action(OverlayAction::HostCopyCredentials(id.into()), window, cx);
                assert!(notified(
                    ToastKind::Warning,
                    "vault.hosts.copyCredentials.toast.noPassword"
                ));
            }
            s.handle_overlay_action(OverlayAction::HostCopyAddress("empty".into()), window, cx);
            assert!(notified(
                ToastKind::Error,
                "terminal.statusbar.copyHostname.error"
            ));
            cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
            cx.set_global(RejectWrites(true));
            s.handle_overlay_action(OverlayAction::HostCopyAddress("ok".into()), window, cx);
            s.handle_overlay_action(OverlayAction::HostCopyCredentials("ok".into()), window, cx);
            assert!(notified(
                ToastKind::Error,
                "vault.hosts.copyCredentials.toast.error"
            ));
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("unchanged")
            );
        })
    });
}
