use super::*;
use crate::shell::ui_test_support::{wait, window};

use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::types::KnownHostRecord;

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires the disposable OpenSSH VM and its server key"]
fn real_ssh_editor_helpers_session_activation() {
    assert_eq!(
        std::env::var("NETCATTY_EDITOR_SETUP_DISPOSABLE").as_deref(),
        Ok("1")
    );
    let root = tempfile::tempdir().unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mock = root.path().join("cursor");
    let receipt = mock.with_extension("args");
    std::fs::write(
        &mock,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.tmp\" && mv \"$0.tmp\" \"$0.args\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&mock, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let fixture = std::path::PathBuf::from(std::env::var("NETCATTY_KEY_EXPORT_FIXTURE").unwrap());
    let port = std::env::var("NETCATTY_SU_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let password = std::env::var("NETCATTY_SU_TEST_PASSWORD").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.workspace_controller
                .sessions
                .host_key_store()
                .save(KnownHostRecord {
                    hostname: "127.0.0.1".into(),
                    port,
                    key_type: "ssh-ed25519".into(),
                    public_key_openssh: std::fs::read_to_string(fixture.join("server.pub"))
                        .unwrap()
                        .trim()
                        .into(),
                    fingerprint_sha256: std::env::var("NETCATTY_LAB_SERVER_FP").unwrap(),
                });
            s.vault_runtime
                .as_mut()
                .unwrap()
                .save_host_form_with_password(
                    Host {
                        id: "helper".into(),
                        label: "helper".into(),
                        hostname: "127.0.0.1".into(),
                        port: Some(port),
                        username: "testuser".into(),
                        auth_method: Some(HostAuthMethod::Password),
                        auth_policy_version: Some(1),
                        external_editor_shell_integration: Some(true),
                        ..Default::default()
                    },
                    Some(password),
                )
                .unwrap();
            s.groups = s.vault_runtime.as_ref().unwrap().to_ui_host_groups();
        })
    });
    ui.update(|w, cx| shell.update(cx, |s, cx| s.activate_vault_host("helper".into(), w, cx)));
    let (id, entity) = ui.update(|_, cx| {
        let s = shell.read(cx);
        let id = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        let entity = s.workspace_controller.sessions.get_session(&id).unwrap();
        (id, entity)
    });
    wait(&mut ui, "SSH helper activation", |ui| {
        ui.update(|_, cx| {
            let s = entity.read(cx);
            shell
                .read(cx)
                .editor_sessions
                .get(&id)
                .is_some_and(|p| p.active)
                && s.screen_snapshot_text(100)
                    .contains("NETCATTY_EXTERNAL_EDITOR=1")
                && s.ready_for_context_command()
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            // Settings are edited by a different window with its own runtime.
            SettingsRuntime::open_in_dir(root.path().to_owned())
                .unwrap()
                .update_settings(|cfg| {
                    cfg.extras.insert(
                        "externalEditor".into(),
                        serde_json::json!({"defaultEditor":"cursor","connectionMode":"direct","editors":{"cursor":{"executablePath":mock}}}),
                    );
                })
                .unwrap();
            s.sync_settings_from_disk(cx);
        })
    });
    wait(&mut ui, "additional editor", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .editor_sessions
                .get(&id)
                .is_some_and(|p| p.installed == ["zed", "cursor"])
        })
    });
    ui.update(|_, cx| {
        let s = entity.read(cx);
        let command = concat!(
            "test \"$NETCATTY_EXTERNAL_EDITOR\" = 1 && ",
            "test \"$(command -v cursor)\" = \"$HOME/.netcatty/bin/cursor\" && ",
            "touch '/tmp/editor test.txt' && ncedit '/tmp/editor test.txt'\r"
        );
        s.sink
            .send_bytes(bytes::Bytes::from_static(command.as_bytes()));
    });
    wait(&mut ui, "untrusted host must prompt", |ui| {
        ui.update(|_, cx| entity.read(cx).osc7337_confirm.is_some())
    });
    ui.update(|_, cx| {
        let s = entity.read(cx);
        let request = s.osc7337_confirm.as_ref().unwrap();
        assert_eq!(request.remote_path, "/tmp/editor test.txt");
        assert_eq!(request.origin.as_ref().unwrap().editor, "cursor");
        assert_eq!(
            s.screen_snapshot_text(100)
                .matches("NETCATTY_EXTERNAL_EDITOR=1")
                .count(),
            1
        );
    });
    assert!(!receipt.exists());
    crate::shell::ui_test_support::click(&mut ui, "osc7337-allow-once");
    wait(&mut ui, "mock editor receipt", |_| receipt.exists());
    assert_eq!(std::fs::read_to_string(&receipt).unwrap(),format!("--file-uri\nvscode-remote://ssh-remote+testuser@127.0.0.1:{port}/tmp/editor%20test.txt\n"));
    let cfg = SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .osc7337_config()
        .unwrap();
    assert!(cfg["trustedHosts"].as_object().unwrap().is_empty());

    // Revoke while this shell still has its PATH. No new wrappers or prompts.
    std::fs::remove_file(&receipt).unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|prefs| {
            let editor = prefs.extras.get_mut("externalEditor").unwrap();
            editor["terminalRequestsEnabled"] = false.into();
            editor["defaultEditor"] = "vscode".into();
        })
        .unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sync_settings_from_disk(cx);
            assert!(s.editor_sessions[&id].pending.is_none());
        });
        let command = "cursor '/tmp/editor test.txt' && test ! -e ~/.netcatty/bin/code && echo revoked-$((7*7))\r";
        entity.read(cx).sink.send_bytes(bytes::Bytes::from_static(command.as_bytes()));
    });
    wait(&mut ui, "revocation", |ui| {
        ui.update(|_, cx| {
            entity
                .read(cx)
                .screen_snapshot_text(100)
                .contains("revoked-49")
        })
    });
    ui.run_until_parked();
    ui.update(|_, cx| assert!(entity.read(cx).osc7337_confirm.is_none()));
    assert!(!receipt.exists());
}

#[::core::prelude::v1::test]
fn editor_setup_policy_and_activation() {
    use serde_json::json;
    assert_eq!(selected(None, None), None);
    assert_eq!(
        selected(Some(&json!({"autoShellIntegration":true})), None),
        Some("zed")
    );
    assert_eq!(selected(None, Some(true)), Some("zed"));
    let cfg = json!({"autoSetupShellIntegration":true,"defaultEditor":"vscode"});
    assert_eq!(selected(Some(&cfg), None), Some("vscode"));
    assert_eq!(selected(Some(&cfg), Some(false)), None);
    assert_eq!(
        selected(Some(&json!({"terminalRequestsEnabled":false})), Some(true)),
        None
    );
    assert_eq!(activation("__NETCATTY_EXT_EDITOR_SHELL__=other"), None);
    assert_eq!(
        activation("__NETCATTY_EXT_EDITOR_SHELL__=fish\n__NETCATTY_EXT_EDITOR_SHELL__=posix"),
        None
    );
    assert!(activation("__NETCATTY_EXT_EDITOR_SHELL__=fish")
        .unwrap()
        .starts_with(b" set -gx PATH "));
    assert!(activation("__NETCATTY_EXT_EDITOR_SHELL__=posix")
        .unwrap()
        .starts_with(b" export PATH="));
}
