use super::*;
use crate::shell::ui_test_support::{scroll_click, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::HostAlgorithmOverrides;
use netcatty_transport::ssh_algorithms::Category;
use serde_json::json;

#[::core::prelude::v1::test]
fn ssh_algorithms_clicked_in_host_and_group_survive_reopen_and_reach_ssh() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(temp.path());
    let upstream: HostAlgorithmOverrides = serde_json::from_value(json!({
        "cipher":["aes128-ctr"],"serverHostKey":["ssh-ed25519"],"compress":["none"]
    }))
    .unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.custom_groups
                .extend(["Lab".to_string(), "Lab/Routers".to_string()]);
            p.group_configs.push(
                serde_json::from_value(
                    json!({"path":"Lab","legacyAlgorithms":true,"algorithms":upstream}),
                )
                .unwrap(),
            );
            p.group_configs.push(
                serde_json::from_value(json!({"path":"Lab/Routers","protocol":"ssh"})).unwrap(),
            );
            p.hosts.push(Host {
                id: "algorithm-host".into(),
                label: "Router".into(),
                hostname: "localhost".into(),
                group: Some("Lab/Routers".into()),
                ..Default::default()
            });
            vault.replace_payload(p).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside("algorithm-host", w, cx);
        })
    });
    scroll_click(&mut ui, "ssh-algorithms-expand");
    assert!(ui.debug_bounds("ssh-algorithm-reset-compress").is_none());
    scroll_click(&mut ui, "ssh-algorithm-compress-zlib@openssh.com");
    scroll_click(&mut ui, "host-aside-skip-ecdsa");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            let host = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("algorithm-host")
                .unwrap();
            let stored = host.algorithms.as_ref().unwrap();
            assert_eq!(stored.server_host_key, upstream.server_host_key);
            assert_eq!(stored.cipher, upstream.cipher);
            assert_eq!(
                stored.compress,
                Some(vec!["none".into(), "zlib@openssh.com".into()])
            );
            assert!(stored.kex.is_none());
            assert_eq!(host.legacy_algorithms, None);
            assert_eq!(host.skip_ecdsa_host_key, Some(true));
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            let TerminalLaunchSpec::Ssh(dial) =
                s.terminal_launch_for_host("", &entry, None).unwrap()
            else {
                panic!("SSH expected")
            };
            assert!(dial.legacy_algorithms);
            assert!(dial.skip_ecdsa_host_key);
            assert_eq!(dial.algorithms.unwrap().compress, stored.compress);
            s.open_edit_host_aside("algorithm-host", w, cx);
        })
    });
    scroll_click(&mut ui, "ssh-algorithms-expand");
    scroll_click(&mut ui, "ssh-algorithm-reset-compress");
    assert!(ui.debug_bounds("ssh-algorithm-reset-compress").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host("algorithm-host")
                    .unwrap()
                    .algorithms,
                Some(upstream.clone())
            );
            s.open_group_form("Lab/Routers", w, cx);
        })
    });
    scroll_click(&mut ui, "ssh-algorithms-expand");
    scroll_click(&mut ui, "ssh-algorithm-hmac-hmac-sha2-256");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_group_form(cx).unwrap();
            let group = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .group_configs
                .iter()
                .find(|g| g.path == "Lab/Routers")
                .unwrap();
            let alg = group.algorithms.as_ref().unwrap();
            assert_eq!(alg.compress, upstream.compress);
            assert_eq!(alg.cipher, upstream.cipher);
            assert_eq!(
                alg.hmac
                    .as_ref()
                    .unwrap()
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                Category::Hmac
                    .defaults(true)
                    .filter(|n| *n != "hmac-sha2-256")
                    .collect::<Vec<_>>()
            );
            s.open_group_form("Lab/Routers", w, cx);
        })
    });
    scroll_click(&mut ui, "ssh-algorithms-expand");
    scroll_click(&mut ui, "ssh-algorithm-reset-hmac");
    scroll_click(&mut ui, "ssh-algorithms-expand");
    assert!(ui.debug_bounds("ssh-algorithm-compress-none").is_none());
    app.quit();
}
